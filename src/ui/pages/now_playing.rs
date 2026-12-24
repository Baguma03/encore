//! The Now playing page: the song with its cover, what comes next, and how the player goes on.

use egui::emath::GuiRounding;
use egui::{Align, Align2, Layout, Sense, Ui, UiBuilder, Vec2};

use super::{Choice, Env, Page};
use crate::config::Source;
use crate::player::{Command, Origin, PlayerState, SongInfo};
use crate::ui::kit::{
    body_font, card, card_with, control_font, empty_state, heading, lead_font, lead_line_font,
    muted, paint_large_cover, paint_thumb, setting_row, settings as rows, small_font, switch_row,
    Clamped, Icon, RowsAt, Setting, GAP_L, GAP_M, GAP_S, GAP_XL,
};
use crate::ui::panel_theme::PanelTheme;

/// Side of the cover as a share of the page's width, with the song beside it.
const COVER_SHARE: f32 = 0.64;
/// Least side of the cover, however low the page is.
const MIN_COVER: f32 = 176.0;
/// Side of the cover from which on the player's settings fit beside it, below the song.
const ROWS_BESIDE: f32 = 360.0;
/// The page is a poster, with the cover above the song, where that cover has at least this side and
/// the song beside it would leave at least this height empty.
const POSTER_COVER: f32 = 300.0;
const POSTER_EMPTY: f32 = 80.0;
/// Width of the page from which on the cards at the end of a poster are side by side.
const CARDS_IN_LINE: f32 = 560.0;
/// Side of the next song's cover.
const THUMB: f32 = 44.0;
/// Between the next song's title and its artist.
const LINE_GAP: f32 = 2.0;
/// Most rows of the title, and of the artist and of the album.
const TITLE_ROWS: usize = 3;
const LINE_ROWS: usize = 2;

/// Name of the player followed, from its label such as `MPRIS: spotify`.
fn player_name(source: &str) -> String {
    let Some(bus) = source.strip_prefix("MPRIS: ") else {
        return source.to_owned();
    };
    // What comes after a dot tells several windows of the same app apart.
    let mut name = bus.split('.').next().unwrap_or(bus).chars();
    let first = name.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + name.as_str()
}

/// What Encore waits for while there is no song, and what to do about it.
fn waiting(env: &Env<'_>) -> (String, String) {
    let config = env.config;
    if env.player.connected {
        let player = env.player.source.as_deref().map(player_name);
        let player = player.unwrap_or_else(|| "the player".to_owned());
        return (
            "Nothing is playing".to_owned(),
            format!("Start a song in {player} and it shows up here."),
        );
    }
    let app = config.mpris_player.as_deref();
    let some_app = "an app that has media controls, such as a browser or Spotify";
    match (config.source, app) {
        (Source::Mpd, _) => (
            "Waiting for MPD".to_owned(),
            "Encore connects as soon as MPD answers. The address it tries is under About."
                .to_owned(),
        ),
        (Source::Mpris, Some(app)) => (
            format!("Waiting for {app}"),
            "Play a song there and it shows up here.".to_owned(),
        ),
        (Source::Mpris, None) => (
            "Waiting for a player".to_owned(),
            format!("Play a song in {some_app}."),
        ),
        (Source::Auto, app) => (
            "Waiting for a player".to_owned(),
            format!("Start MPD, or play a song in {}.", app.unwrap_or(some_app)),
        ),
    }
}

/// The song that comes next, or that there is none, where the player tells.
enum Next<'a> {
    Song(&'a SongInfo),
    End,
}

fn next(player: &PlayerState) -> Option<Next<'_>> {
    let tells = player.current.as_ref().map(|song| &song.origin) == Some(&Origin::Mpd);
    let song = player.next.as_ref().map(Next::Song);
    song.or(tells.then_some(Next::End))
}

/// Draws the page in the width that `ui` has and a room `height` high, in `columns` one or two, and
/// returns what is chosen.
pub fn show(
    ui: &mut Ui,
    t: &PanelTheme,
    env: &Env<'_>,
    height: f32,
    columns: usize,
) -> Option<Choice> {
    let Some(song) = &env.player.current else {
        let (title, hint) = waiting(env);
        let about = (!env.player.connected).then_some("Open About");
        let clicked = empty_state(ui, t, height, Icon::Song, &title, &hint, about);
        return clicked.then_some(Choice::Page(Page::About));
    };
    ui.spacing_mut().item_spacing = Vec2::splat(t.px(GAP_M));
    let next = next(env.player);
    let next = next.as_ref();
    let plan = Beside::fitting(ui, t, next, height, columns);
    let poster_plan = Poster::fitting(ui, t, song, next, height);
    let command = match poster_plan.filter(|_| plan.empty >= t.px(POSTER_EMPTY)) {
        Some(plan) => poster(ui, t, env, next, plan),
        None => beside(ui, t, env, song, next, &plan, columns),
    };
    command.map(Choice::Playback)
}

/// The page with the song beside its cover.
struct Beside {
    /// Side of the cover.
    side: f32,
    /// The player's settings are beside the cover too.
    rows: bool,
    /// Height that the page leaves empty at its end.
    empty: f32,
}

impl Beside {
    /// How it fits a room `height` high. With one column, what comes `next` has room below the
    /// cover.
    fn fitting(
        ui: &Ui,
        t: &PanelTheme,
        next: Option<&Next<'_>>,
        height: f32,
        columns: usize,
    ) -> Self {
        let gap = t.px(GAP_M);
        let next = next.filter(|_| columns == 1);
        let room = height - next.map_or(0.0, |_| next_height(ui, t) + gap);
        let share = COVER_SHARE * ui.available_width();
        let side = share.min(room).max(t.px(MIN_COVER)).floor();
        let rows = columns > 1 || side >= t.px(ROWS_BESIDE);
        let below = if rows { 0.0 } else { player_height(t) + gap };
        Self {
            side,
            rows,
            empty: room - side - below,
        }
    }
}

/// Draws the page with the song beside its cover, as `plan` says.
fn beside(
    ui: &mut Ui,
    t: &PanelTheme,
    env: &Env<'_>,
    song: &SongInfo,
    next: Option<&Next<'_>>,
    plan: &Beside,
    columns: usize,
) -> Option<Command> {
    let gap = t.px(GAP_M);
    let rows_beside = plan.rows;
    let mut command = None;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = t.px(if rows_beside { GAP_XL } else { GAP_L });
        let (cover, _) = ui.allocate_exact_size(Vec2::splat(plan.side), Sense::hover());
        paint_large_cover(ui.painter(), t, cover, &env.art);
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            texts(ui, t, texts_of(ui, t, song, Align::Min));
            // What follows ends level with the cover.
            let next = next.filter(|_| columns > 1);
            let mut least = 0.0;
            if next.is_some() {
                least += next_height(ui, t) + gap;
            }
            if rows_beside {
                least += player_height(t);
            }
            let top = ui.next_widget_position().y;
            ui.add_space((cover.bottom() - least - top).max(gap));
            if let Some(next) = next {
                let height = next_height(ui, t);
                up_next(ui, t, env, next, height);
            }
            if rows_beside {
                command = player(ui, t, env.player);
            }
        });
    });
    if let Some(next) = next.filter(|_| columns == 1) {
        let height = next_height(ui, t);
        up_next(ui, t, env, next, height);
    }
    if !rows_beside {
        command = player(ui, t, env.player);
    }
    command
}

/// The page as a poster: the cover above the song, and the cards at its end.
struct Poster<'a> {
    /// Height of the page, and the side of the cover.
    height: f32,
    side: f32,
    texts: Vec<Clamped<'a>>,
    /// Height of the cards, and whether they are side by side.
    cards: f32,
    in_line: bool,
}

impl<'a> Poster<'a> {
    /// The poster of `song` on a page `height` high, where its cover gets large enough.
    fn fitting(
        ui: &Ui,
        t: &PanelTheme,
        song: &'a SongInfo,
        next: Option<&Next<'_>>,
        height: f32,
    ) -> Option<Self> {
        let width = ui.available_width();
        let gap = t.px(GAP_M);
        let in_line = width >= t.px(CARDS_IN_LINE);
        let player = player_height(t);
        let cards = match next.map(|_| next_height(ui, t)) {
            Some(next) if in_line => next.max(player),
            Some(next) => next + gap + player,
            None => player,
        };
        let texts = texts_of(ui, t, song, Align::Center);
        let room = height - texts_height(t, &texts) - cards - 2.0 * t.px(GAP_XL);
        let side = width.min(room).floor();
        (side >= t.px(POSTER_COVER)).then_some(Self {
            height,
            side,
            texts,
            cards,
            in_line,
        })
    }
}

/// Draws the page as the poster `plan`.
fn poster(
    ui: &mut Ui,
    t: &PanelTheme,
    env: &Env<'_>,
    next: Option<&Next<'_>>,
    plan: Poster<'_>,
) -> Option<Command> {
    let size = Vec2::new(ui.available_width(), plan.height);
    let (page, _) = ui.allocate_exact_size(size, Sense::hover());
    let cover = Align2::CENTER_TOP
        .align_size_within_rect(Vec2::splat(plan.side), page)
        .round_ui();
    paint_large_cover(ui.painter(), t, cover, &env.art);

    let below = page.with_min_y(cover.bottom() + t.px(GAP_XL));
    let layout = Layout::top_down(Align::Center);
    let mut middle = ui.new_child(UiBuilder::new().max_rect(below).layout(layout));
    texts(&mut middle, t, plan.texts);

    let cards = page.with_min_y((page.bottom() - plan.cards).round_ui());
    let mut ui = ui.new_child(UiBuilder::new().max_rect(cards));
    let Some(next) = next else {
        return player(&mut ui, t, env.player);
    };
    if plan.in_line {
        ui.columns_const(|[left, right]| {
            up_next(left, t, env, next, plan.cards);
            player(right, t, env.player)
        })
    } else {
        let height = next_height(&ui, t);
        up_next(&mut ui, t, env, next, height);
        player(&mut ui, t, env.player)
    }
}

/// The title of `song`, large, and who it is by and where it is from, as far as that is known, in
/// the width of `ui`.
fn texts_of<'a>(ui: &Ui, t: &PanelTheme, song: &'a SongInfo, align: Align) -> Vec<Clamped<'a>> {
    let width = ui.available_width();
    let lines = [
        (&song.title, lead_font(t), t.heading, TITLE_ROWS),
        (&song.artist, lead_line_font(t), t.text, LINE_ROWS),
        (&song.album, body_font(t), t.body, LINE_ROWS),
    ];
    let lines = lines.into_iter().enumerate();
    lines
        .filter(|(i, (text, ..))| *i == 0 || !text.is_empty())
        .map(|(_, (text, font, color, rows))| {
            Clamped::new(ui, text, font, color, rows, align, width)
        })
        .collect()
}

fn texts_height(t: &PanelTheme, texts: &[Clamped<'_>]) -> f32 {
    let gap = t.px(GAP_S);
    texts.iter().map(|text| text.height() + gap).sum::<f32>() - gap
}

fn texts(ui: &mut Ui, t: &PanelTheme, texts: Vec<Clamped<'_>>) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = t.px(GAP_S);
        for text in texts {
            text.show(ui);
        }
    });
}

/// Height that the card of [`up_next`] has besides the next song's row.
fn next_room(ui: &Ui, t: &PanelTheme) -> f32 {
    let heading = ui.fonts_mut(|fonts| fonts.row_height(&control_font(t)));
    RowsAt::Neither.room(t) + heading + t.px(GAP_M)
}

/// Least height of the card of [`up_next`].
fn next_height(ui: &Ui, t: &PanelTheme) -> f32 {
    next_room(ui, t) + t.px(THUMB)
}

/// What comes next, on a card `height` high, which the song's cover fills.
fn up_next(ui: &mut Ui, t: &PanelTheme, env: &Env<'_>, next: &Next<'_>, height: f32) {
    let side = (height - next_room(ui, t)).floor();
    card(ui, t, None, |ui| {
        heading(ui, t, "Up next");
        let size = Vec2::new(ui.available_width(), side);
        let (row, _) = ui.allocate_exact_size(size, Sense::hover());
        let Next::Song(song) = next else {
            // As near to the heading on a higher card as on others.
            let row = row.with_max_y(row.top() + t.px(THUMB));
            let middle = Layout::left_to_right(Align::Center);
            let mut ui = ui.new_child(UiBuilder::new().max_rect(row).layout(middle));
            ui.label(muted(t, "This is the last song in the queue", body_font(t)));
            return;
        };
        let (thumb, texts) = row.split_left_right_at_x(row.left() + side);
        let cover = env.next_cover.filter(|thumb| thumb.song_file == song.file);
        paint_thumb(ui.painter(), t, thumb, cover.map(|thumb| &thumb.texture));
        let texts = texts.with_min_x(texts.left() + t.px(GAP_M));
        let lines = [
            (&song.title, control_font(t), t.heading),
            (&song.artist, small_font(t), t.body),
        ];
        let lines = lines.into_iter().filter(|(text, ..)| !text.is_empty());
        let lines: Vec<_> = lines
            .map(|(text, font, color)| {
                Clamped::new(ui, text, font, color, 1, Align::Min, texts.width())
            })
            .collect();
        let gap = t.px(LINE_GAP);
        let height = lines.iter().map(|line| line.height() + gap).sum::<f32>() - gap;
        let top = (texts.center().y - height / 2.0).round_ui();
        let mut ui = ui.new_child(UiBuilder::new().max_rect(texts.with_min_y(top)));
        ui.spacing_mut().item_spacing.y = gap;
        for line in lines {
            line.show(&mut ui);
        }
    });
}

/// What the player does at the end of a song: the settings, whether each is on, and what turns it.
fn player_rows(player: &PlayerState) -> [(Setting<'static>, bool, Command); 2] {
    [
        (
            Setting::compact(Icon::Shuffle, "Shuffle"),
            player.random,
            Command::ToggleRandom,
        ),
        (
            Setting::compact(Icon::Repeat, "Repeat"),
            player.repeat,
            Command::ToggleRepeat,
        ),
    ]
}

const PLAYER: Setting<'static> = Setting::compact(Icon::Audio, "Player");

/// Height of the card of [`player`].
fn player_height(t: &PanelTheme) -> f32 {
    RowsAt::Both.room(t) + 3.0 * PLAYER.height(t)
}

/// The player followed, and its settings.
fn player(ui: &mut Ui, t: &PanelTheme, state: &PlayerState) -> Option<Command> {
    card_with(ui, t, RowsAt::Both, None, |ui| {
        rows(ui, |ui| {
            let name = state.source.as_deref().map(player_name).unwrap_or_default();
            let half = (ui.available_width() / 2.0).floor();
            setting_row(ui, t, &PLAYER, half, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let name = egui::RichText::new(name).font(body_font(t)).color(t.body);
                    ui.add(egui::Label::new(name).truncate());
                });
            });
            let mut command = None;
            for (setting, on, toggles) in player_rows(state) {
                if switch_row(ui, t, &setting, on).clicked() {
                    command = Some(toggles);
                }
            }
            command
        })
    })
}
