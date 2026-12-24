//! The Now playing page: the song with its cover, what comes next, and how the player goes on.

use egui::{Align2, Pos2, Rect, Sense, Ui, Vec2};

use super::{Choice, Env, Page};
use crate::config::Source;
use crate::player::{Command, Origin, PlayerState, SongInfo};
use crate::ui::kit::{
    body_font, card, card_inset, clamped, control_font, empty_state, heading, lead_font,
    lead_line_font, muted, paint_large_cover, paint_thumb, setting_row, settings as rows,
    small_font, switch_row, Icon, Setting, GAP_L, GAP_M, GAP_S, GAP_XL,
};
use crate::ui::panel_theme::PanelTheme;

/// Side of the cover as a share of the page's width.
const COVER_SHARE: f32 = 0.58;
/// Least side of the cover, however low the page is.
const MIN_COVER: f32 = 176.0;
/// Side of the cover from which on the player's settings fit beside it, below the song.
const ROWS_BESIDE: f32 = 360.0;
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
    let next_height = next.as_ref().map(|_| next_height(ui, t));
    let gap = t.px(GAP_M);
    let share = COVER_SHARE * ui.available_width();
    let below = if columns == 1 {
        next_height.map_or(0.0, |next| next + gap)
    } else {
        0.0
    };
    let side = share.min(height - below).max(t.px(MIN_COVER)).floor();
    let rows_beside = columns > 1 || side >= t.px(ROWS_BESIDE);
    let mut choice = None;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = t.px(if rows_beside { GAP_XL } else { GAP_L });
        let (cover, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
        paint_large_cover(ui.painter(), t, cover, &env.art);
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            title(ui, t, song);
            // What follows ends level with the cover.
            let next = next.as_ref().zip(next_height).filter(|_| columns > 1);
            let mut least = 0.0;
            if let Some((_, height)) = next {
                least += height + gap;
            }
            if rows_beside {
                least += player_height(t);
            }
            let top = ui.next_widget_position().y;
            ui.add_space((cover.bottom() - least - top).max(t.px(GAP_M)));
            if let Some((next, _)) = next {
                up_next(ui, t, env, next);
            }
            if rows_beside {
                choice = player(ui, t, env.player);
            }
        });
    });
    if let Some(next) = next.filter(|_| columns == 1) {
        up_next(ui, t, env, &next);
    }
    if !rows_beside {
        choice = player(ui, t, env.player);
    }
    choice.map(Choice::Playback)
}

/// The title of `song`, large, and who it is by and where it is from, as far as that is known.
fn title(ui: &mut Ui, t: &PanelTheme, song: &SongInfo) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = t.px(GAP_S);
        clamped(ui, &song.title, lead_font(t), t.heading, TITLE_ROWS);
        if !song.artist.is_empty() {
            clamped(ui, &song.artist, lead_line_font(t), t.text, LINE_ROWS);
        }
        if !song.album.is_empty() {
            clamped(ui, &song.album, body_font(t), t.body, LINE_ROWS);
        }
    });
}

/// Height of the card of [`up_next`].
fn next_height(ui: &Ui, t: &PanelTheme) -> f32 {
    let heading = ui.fonts_mut(|fonts| fonts.row_height(&control_font(t)));
    2.0 * card_inset(t) + heading + t.px(GAP_M) + t.px(THUMB)
}

fn up_next(ui: &mut Ui, t: &PanelTheme, env: &Env<'_>, next: &Next<'_>) {
    card(ui, t, None, |ui| {
        heading(ui, t, "Up next");
        let size = Vec2::new(ui.available_width(), t.px(THUMB));
        let (row, _) = ui.allocate_exact_size(size, Sense::hover());
        let Next::Song(song) = next else {
            let middle = egui::Layout::left_to_right(egui::Align::Center);
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(middle));
            ui.label(muted(t, "This is the last song in the queue", body_font(t)));
            return;
        };
        let thumb = Align2::LEFT_CENTER.align_size_within_rect(Vec2::splat(t.px(THUMB)), row);
        let cover = env.next_cover.filter(|thumb| thumb.song_file == song.file);
        paint_thumb(ui.painter(), t, thumb, cover.map(|thumb| &thumb.texture));
        let texts = Rect::from_min_max(Pos2::new(thumb.right() + t.px(GAP_M), row.top()), row.max);
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(texts)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        ui.spacing_mut().item_spacing.y = t.px(LINE_GAP);
        clamped(&mut ui, &song.title, control_font(t), t.heading, 1);
        clamped(&mut ui, &song.artist, small_font(t), t.body, 1);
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
    2.0 * card_inset(t) + 3.0 * PLAYER.height(t)
}

/// The player followed, and its settings.
fn player(ui: &mut Ui, t: &PanelTheme, state: &PlayerState) -> Option<Command> {
    card(ui, t, None, |ui| {
        rows(ui, |ui| {
            let name = state.source.as_deref().map(player_name).unwrap_or_default();
            let half = (ui.available_width() / 2.0).floor();
            setting_row(ui, t, &PLAYER, half, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
