//! The controls of the app window: a floating bar with the transport, the song in a tile of its own
//! and three more buttons, the same on every page.

use std::sync::Arc;
use std::time::Duration;

use egui::emath::GuiRounding;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align2, Color32, Context, Event, FontId, Frame, Galley, Id, LayerId, MouseWheelUnit, Order,
    Popup, PopupCloseBehavior, Pos2, Rect, RectAlign, Response, Sense, SetOpenCommand, Ui, Vec2,
};

use crate::art::ArtTextures;
use crate::player::{Command, PlayState, PlayerState};
use crate::ui::kit::{
    bar_button, control_font, level_slider, paint_cover, paint_tile, paint_tile_line, raised,
    shadow, small_font, BarButton, Icon, TimeText, EASE, GAP_M, GAP_S, GAP_XL,
};
use crate::ui::panel_theme::PanelTheme;
use crate::ui::widgets::seek_input;
use crate::ui::{clamp_seek, fmt_time};

/// The most width of the bar, with room for all of it.
pub const WIDTH: f32 = 680.0;
/// From an end of the bar to the middle of its first button, from there to that of the next, and
/// from the last one to the tile.
const END: f32 = 46.0;
const STEP: f32 = 56.0;
const BESIDE: f32 = 32.0;
/// Side of what takes the clicks on a button.
const BUTTON: f32 = 44.0;
/// Sides of the icons' boxes: of play and pause, of previous and next, and of the others.
const PLAY_ICON: f32 = 24.0;
const SKIP_ICON: f32 = 21.0;
const MODE_ICON: f32 = 22.0;

/// Room above and below the song's tile.
const TILE_INSET: f32 = 7.0;
/// From the tile's left and top edge to the cover, the cover's side, and from the times to the
/// tile's right edge.
const COVER_LEFT: f32 = 8.0;
const COVER_TOP: f32 = 5.0;
const COVER: f32 = 36.0;
const TIMES_RIGHT: f32 = 14.0;
/// The least width of the title and artist, without which they go.
const TITLE: f32 = 64.0;
/// Between the title and the artist.
const LINE_GAP: f32 = 1.0;
/// How far the elapsed time goes up and the length is below the middle, under the pointer.
const TIMES_APART: f32 = 8.5;
/// Height of the lower part of the tile, which seeks.
const SEEK: f32 = 18.0;
/// The room that a time has in a song of unknown length.
const TIME: &str = "00:00";
const NO_TIME: &str = "-:--";
const NOTHING: &str = "Nothing is playing";
const NO_VOLUME: &str = "This player has no volume to set";

/// Size of the panel with the volume's slider, and height of the number at its top.
const SLIDER: Vec2 = Vec2::new(44.0, 164.0);
const SLIDER_NUMBER: f32 = 20.0;
/// How much a line of the wheel changes the volume, in percent, and the points that a touchpad
/// counts as a line.
const WHEEL_STEP: f32 = 5.0;
const WHEEL_LINE: f32 = 40.0;

/// What the bar shows besides the player's state.
#[derive(Clone, Copy, Default)]
pub struct Playing<'a> {
    /// Where the song is.
    pub position: Duration,
    /// The volume in percent, or `None` for a player that has none to set.
    pub volume: Option<u8>,
    /// The art shown for the song.
    pub cover: Option<&'a ArtTextures>,
}

/// What the bar asks of the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Playback(Command),
    /// Set the volume to this many percent.
    Volume(u8),
}

/// Where the parts of the bar are.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Places {
    previous: Rect,
    play: Rect,
    next: Rect,
    tile: Option<Tile>,
    /// Shuffle and repeat.
    modes: Option<[Rect; 2]>,
    volume: Option<Rect>,
}

/// Where the parts of the song's tile are.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tile {
    rect: Rect,
    cover: Rect,
    title: Option<Rect>,
    /// The elapsed time, and under the pointer the length below it.
    times: Rect,
    /// What takes clicks and drags on the line at its foot.
    seek: Rect,
}

impl Places {
    /// The parts that fit a bar over `rect` with times as wide as `times`. The transport is at the
    /// left and as many buttons are at the right, with the tile in the middle. In less width the
    /// tile gets narrower, down to the cover and the times; then the volume goes, and then shuffle
    /// and repeat do. Where not even the tile fits, the transport is alone in the middle.
    fn of(rect: Rect, t: &PanelTheme, times: f32) -> Self {
        let middle = rect.center();
        let button = |x: f32| {
            Rect::from_center_size(Pos2::new(x, middle.y), Vec2::splat(t.px(BUTTON))).round_ui()
        };
        let step = |i: usize| t.px(END) + i as f32 * t.px(STEP);
        let side = |buttons: usize| match buttons {
            0 => t.px(GAP_XL),
            n => step(n - 1) + t.px(BESIDE),
        };
        let left = |i: usize| button(rect.left() + step(i));
        let right = |i: usize| button(rect.right() - step(i));
        let fits = |buttons: usize| {
            let tile = rect
                .shrink2(Vec2::new(0.0, t.px(TILE_INSET)))
                .with_min_x(rect.left() + side(3))
                .with_max_x(rect.right() - side(buttons));
            Some((buttons, Tile::of(tile, t, times)?))
        };
        let Some((buttons, tile)) = [3, 2, 0].into_iter().find_map(fits) else {
            let near = t.px(STEP);
            return Self {
                previous: button(middle.x - near),
                play: button(middle.x),
                next: button(middle.x + near),
                tile: None,
                modes: None,
                volume: None,
            };
        };
        Self {
            previous: left(0),
            play: left(1),
            next: left(2),
            tile: Some(tile),
            modes: (buttons > 0).then(|| [right(buttons - 1), right(buttons - 2)]),
            volume: (buttons == 3).then(|| right(0)),
        }
    }
}

impl Tile {
    /// The parts of a tile over `rect`, or `None` where it has no room for the cover and the times.
    fn of(rect: Rect, t: &PanelTheme, times: f32) -> Option<Self> {
        let corner = rect.min + Vec2::new(t.px(COVER_LEFT), t.px(COVER_TOP));
        let cover = Rect::from_min_size(corner, Vec2::splat(t.px(COVER)));
        let line = cover.with_max_x(rect.right() - t.px(TIMES_RIGHT));
        let times = line.with_min_x(line.right() - times);
        let gap = t.px(GAP_M);
        let title = line
            .with_min_x(cover.right() + gap)
            .with_max_x(times.left() - gap);
        (cover.right() + gap <= times.left()).then(|| Self {
            rect,
            cover,
            title: (title.width() >= t.px(TITLE)).then_some(title),
            times,
            seek: rect.with_min_y(rect.bottom() - t.px(SEEK)),
        })
    }
}

/// Draws the bar over the whole of `ui` and returns what it asks of the player.
pub fn show(
    ui: &mut Ui,
    t: &PanelTheme,
    player: &PlayerState,
    playing: &Playing<'_>,
) -> Option<Ask> {
    let live = player.current.is_some();
    let places = Places::of(ui.max_rect(), t, times_width(ui, t, player, playing));

    let play = match player.state {
        PlayState::Playing => (Icon::Pause, "Pause (Space)"),
        _ => (Icon::Play, "Play (Space)"),
    };
    let shuffle = if player.random {
        "Turn shuffle off"
    } else {
        "Turn shuffle on"
    };
    let repeat = if player.repeat {
        "Turn repeat off"
    } else {
        "Turn repeat on"
    };
    let previous = (Icon::Previous, "Previous song (<)");
    let next = (Icon::Next, "Next song (>)");
    let mut buttons = vec![
        (
            places.previous,
            previous,
            SKIP_ICON,
            false,
            Command::Previous,
        ),
        (places.play, play, PLAY_ICON, false, Command::TogglePause),
        (places.next, next, SKIP_ICON, false, Command::Next),
    ];
    if let Some([first, second]) = places.modes {
        let (random, again) = (player.random, player.repeat);
        let shuffle = (Icon::Shuffle, shuffle);
        let repeat = (Icon::Repeat, repeat);
        buttons.extend([
            (first, shuffle, MODE_ICON, random, Command::ToggleRandom),
            (second, repeat, MODE_ICON, again, Command::ToggleRepeat),
        ]);
    }

    let mut ask = None;
    for (i, (place, (icon, tip), side, on, does)) in buttons.into_iter().enumerate() {
        let button = BarButton {
            icon,
            side,
            on: on && live,
            enabled: live,
        };
        let button = bar_button(ui, t, place, ui.scope_id().with(i), &button);
        let tip = if live { tip } else { NOTHING };
        if tooltip(ui, button, tip).clicked() {
            ask = Some(Ask::Playback(does));
        }
    }
    if let Some(tile) = &places.tile {
        let to = song_tile(ui, t, tile, player, playing);
        ask = to.map(|to| Ask::Playback(Command::SeekTo(to))).or(ask);
    }
    if let Some(place) = places.volume {
        let to = volume_button(ui, t, place, playing.volume, live);
        ask = to.map(Ask::Volume).or(ask);
    }
    ask
}

/// Gives a part of the bar a tooltip, clear of the bar so that it hides neither the line nor the
/// other buttons.
fn tooltip(ui: &Ui, mut part: Response, text: &str) -> Response {
    // It goes beside this one.
    let bar = ui.max_rect().y_range();
    part.interact_rect = Rect::from_x_y_ranges(part.rect.x_range(), bar);
    part.on_hover_text(text)
}

/// The length of the current song, if it has one to seek in.
fn length(player: &PlayerState) -> Option<Duration> {
    let duration = player.current.as_ref()?.duration;
    duration.filter(|d| !d.is_zero())
}

/// Room for the times, which stays the same while the song plays.
fn times_width(ui: &Ui, t: &PanelTheme, player: &PlayerState, playing: &Playing<'_>) -> f32 {
    let total = length(player).map_or_else(|| TIME.to_owned(), fmt_time);
    let width = |text: &str| TimeText::new(ui.painter(), t, text, t.body).width();
    width(&total).max(width(&fmt_time(playing.position)))
}

/// Draws the song's `tile` and returns where the line at its foot seeks to.
fn song_tile(
    ui: &Ui,
    t: &PanelTheme,
    tile: &Tile,
    player: &PlayerState,
    playing: &Playing<'_>,
) -> Option<Duration> {
    let song = player.current.as_ref();
    let length = length(player);
    let id = ui.scope_id().with("tile");
    let over = ui.interact(tile.rect, id, Sense::hover());
    paint_tile(ui.painter(), t, tile.rect);
    let cover = playing.cover.filter(|_| song.is_some());
    paint_cover(ui.painter(), t, tile.cover, cover);
    if let Some(place) = tile.title {
        match song {
            Some(song) => titles(ui, t, place, &song.title, &song.artist),
            None => {
                let text = line(ui, NOTHING, small_font(t), t.muted, place.width());
                let at = Align2::LEFT_CENTER.align_size_within_rect(text.size(), place);
                ui.painter().galley(at.min, text, t.muted);
            }
        }
    }

    let progress = length.map_or(0.0, |d| {
        (playing.position.as_secs_f32() / d.as_secs_f32()).clamp(0.0, 1.0)
    });
    let seek = ui.scope_id().with("seek");
    let bar = seek_input(ui, seek, tile.seek, Vec2::ZERO, progress, length.is_some());
    let held = bar.scrubbing || bar.seek.is_some();
    let lit = song.is_some() && (over.contains_pointer() || held);
    let lit = ui.ctx().animate_bool_with_time(id.with("lit"), lit, EASE);
    // It stays where it is let go: the progress follows only once the seek is sent.
    let shown = bar.seek.unwrap_or(bar.shown);
    if length.is_some() {
        paint_tile_line(ui.painter(), t, tile.rect, shown, lit);
    }

    let target = |fraction: f32| length.map(|d| clamp_seek(d.mul_f32(fraction), length));
    let (elapsed, color) = match target(shown).filter(|_| held) {
        Some(to) => (fmt_time(to), t.accent),
        None if song.is_some() => (fmt_time(playing.position), t.body),
        None => (NO_TIME.to_owned(), t.muted),
    };
    let apart = Vec2::new(0.0, t.px(TIMES_APART) * lit);
    let time = |text: &str, color| TimeText::new(ui.painter(), t, text, color);
    time(&elapsed, color).paint(ui.painter(), tile.times.translate(-apart));
    if lit > 0.0 {
        let total = length.map_or_else(|| NO_TIME.to_owned(), fmt_time);
        let total = time(&total, t.muted.gamma_multiply(lit));
        total.paint(ui.painter(), tile.times.translate(apart));
    }
    bar.seek.and_then(target)
}

/// The id of the slider's popup.
pub fn slider_id() -> Id {
    Id::unique("volume-slider")
}

/// Whether the volume's slider is open.
pub fn slider_open(ctx: &Context) -> bool {
    Popup::is_id_open(ctx, slider_id())
}

/// Closes the volume's slider and returns whether it was open.
pub fn close_slider(ctx: &Context) -> bool {
    let open = slider_open(ctx);
    Popup::close_id(ctx, slider_id());
    open
}

/// Draws the button over `place` that opens the volume's slider, with the slider while it is open,
/// and returns the volume in percent that is chosen.
fn volume_button(
    ui: &Ui,
    t: &PanelTheme,
    place: Rect,
    volume: Option<u8>,
    live: bool,
) -> Option<u8> {
    let percent = volume.filter(|_| live);
    let button = BarButton {
        icon: if percent == Some(0) {
            Icon::Muted
        } else {
            Icon::Volume
        },
        side: MODE_ICON,
        on: false,
        enabled: percent.is_some(),
    };
    let button = bar_button(ui, t, place, ui.scope_id().with("volume"), &button);
    let Some(percent) = percent else {
        tooltip(ui, button, if live { NO_VOLUME } else { NOTHING });
        return None;
    };
    let mut to = button.hovered().then(|| wheeled(ui, percent)).flatten();

    let id = slider_id();
    let toggle = button.clicked().then_some(SetOpenCommand::Toggle);
    // It stays above the window when that is clicked.
    ui.ctx()
        .set_sublayer(ui.layer_id(), LayerId::new(Order::Foreground, id));
    let above = place.with_min_y(ui.max_rect().top());
    let slider = Popup::new(id, ui.ctx().clone(), above, ui.layer_id())
        .open_memory(toggle)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .align(RectAlign::TOP)
        .align_alternatives(&[])
        .gap(t.px(GAP_S))
        .frame(Frame::NONE)
        .show(|ui| slider(ui, t, percent));
    to = slider.and_then(|slider| slider.inner).or(to);
    tooltip(ui, button, &format!("Volume {percent}%"));
    to.filter(|to| *to != percent)
}

/// Draws the panel with the volume's slider at `percent` and returns the volume that is chosen.
fn slider(ui: &mut Ui, t: &PanelTheme, percent: u8) -> Option<u8> {
    let size = Vec2::new(t.px(SLIDER.x), t.px(SLIDER.y));
    let (rect, panel) = ui.allocate_exact_size(size, Sense::CLICK | Sense::DRAG);
    let radius = rect.width() / 2.0;
    let painter = ui.painter();
    painter.add(shadow(t, 8.0, 32.0, 110).as_shape(rect, radius));
    painter.extend(raised(t, rect, radius, t.card));

    let inner = rect.shrink2(Vec2::new(0.0, t.px(GAP_M)));
    let number = inner.with_max_y(inner.top() + t.px(SLIDER_NUMBER));
    let place = inner.with_min_y(number.bottom() + t.px(GAP_S));
    let level = f32::from(percent) / 100.0;
    let set = level_slider(ui, t, place, panel.id.with("level"), level);
    let set = set.map(|level| (level * 100.0).round() as u8);
    let shown = set.unwrap_or(percent).to_string();
    let text = TimeText::new(painter, t, &shown, t.text);
    let across = Vec2::new((number.width() - text.width()) / 2.0, 0.0);
    text.paint(painter, number.shrink2(across));
    let wheeled = ui.rect_contains_pointer(rect);
    set.or_else(|| wheeled.then(|| self::wheeled(ui, percent)).flatten())
}

/// The volume that the wheel goes to from `percent` in this frame, if it is turned.
fn wheeled(ui: &Ui, percent: u8) -> Option<u8> {
    let lines = |event: &Event| match event {
        Event::MouseWheel { unit, delta, .. } => Some(match unit {
            MouseWheelUnit::Point => delta.y / WHEEL_LINE,
            MouseWheelUnit::Line | MouseWheelUnit::Page => delta.y,
        }),
        _ => None,
    };
    let turned: f32 = ui.input(|i| i.events.iter().filter_map(lines).sum());
    if turned == 0.0 {
        return None;
    }
    // A touchpad turns it by less than a percent at a time.
    let id = slider_id().with("wheel");
    let rest = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    let step = rest + turned * WHEEL_STEP;
    ui.data_mut(|d| d.insert_temp(id, step.fract()));
    let to = f32::from(percent) + step.trunc();
    Some(to.clamp(0.0, 100.0) as u8)
}

/// `text` on one line, cut off with an ellipsis at `width`.
fn line(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}

/// The title over the artist, both in full in a tooltip when one is cut off.
fn titles(ui: &Ui, t: &PanelTheme, place: Rect, title: &str, artist: &str) {
    let width = place.width();
    let mut lines = vec![line(ui, title, control_font(t), t.heading, width)];
    if !artist.is_empty() {
        lines.push(line(ui, artist, small_font(t), t.body, width));
    }
    let gap = t.px(LINE_GAP);
    let height = lines.iter().map(|l| l.size().y + gap).sum::<f32>() - gap;
    let cut = lines.iter().any(|l| l.elided);
    let mut top = (place.center().y - height / 2.0).round_ui();
    for text in lines {
        let below = text.size().y + gap;
        let at = Pos2::new(place.left(), top);
        ui.painter().galley(at, text, Color32::PLACEHOLDER);
        top += below;
    }
    if cut {
        let id = ui.scope_id().with("titles");
        let whole = format!("{title}\n{artist}");
        tooltip(ui, ui.interact(place, id, Sense::hover()), whole.trim_end());
    }
}

#[cfg(test)]
mod tests {
    use egui::epaint::ClippedShape;
    use egui::{
        Area, Context, CursorIcon, Event, Key, Modifiers, PointerButton, RawInput, Shape,
        TextureId, UiBuilder,
    };
    use image::RgbImage;

    use super::*;
    use crate::art::{cover_images, upload};
    use crate::player::{Origin, SongInfo};
    use crate::ui::kit::BAR_HEIGHT;

    fn s(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    fn scaled(scale: f32) -> PanelTheme {
        PanelTheme {
            scale,
            ..PanelTheme::default()
        }
    }

    fn strip(width: f32, t: &PanelTheme) -> Rect {
        let size = Vec2::new(t.px(width), t.px(BAR_HEIGHT));
        Rect::from_min_size(Pos2::new(100.0, 200.0), size)
    }

    /// Every part that is there, from left to right.
    fn parts(p: &Places) -> Vec<Rect> {
        let song = p.tile.iter().flat_map(|tile| {
            let title = tile.title.into_iter();
            [tile.cover].into_iter().chain(title).chain([tile.times])
        });
        let modes = p.modes.into_iter().flatten();
        let transport = [p.previous, p.play, p.next].into_iter();
        let all = transport.chain(song).chain(modes).chain(p.volume);
        all.collect()
    }

    /// The widths that the bar is tried in.
    fn widths() -> impl Iterator<Item = f32> {
        (200..=680).map(|width| width as f32)
    }

    const SCALES: [f32; 3] = [1.0, 4.0 / 3.0, 2.0];

    #[test]
    fn it_is_symmetrical_about_its_middle_at_every_width() {
        for scale in SCALES {
            let t = scaled(scale);
            for width in widths() {
                let rect = strip(width, &t);
                let p = Places::of(rect, &t, 31.0 * scale);
                let from_left = |x: f32| x - rect.left();
                let from_right = |x: f32| rect.right() - x;
                let same =
                    |a: f32, b: f32| assert!((a - b).abs() < 0.07, "{scale} {width} {a} {b}");
                let buttons = [p.previous, p.play, p.next].map(|b| b.center().x);
                same(buttons[1] - buttons[0], buttons[2] - buttons[1]);
                let Some(tile) = p.tile else {
                    same(from_left(buttons[0]), from_right(buttons[2]));
                    same(buttons[1], rect.center().x);
                    continue;
                };
                same(tile.rect.center().y, rect.center().y);
                let others: Vec<f32> = p
                    .modes
                    .into_iter()
                    .flatten()
                    .chain(p.volume)
                    .collect::<Vec<_>>()
                    .iter()
                    .map(|b| b.center().x)
                    .collect();
                match others[..] {
                    // Each button has its like on the other side.
                    [shuffle, repeat, volume] => {
                        same(tile.rect.center().x, rect.center().x);
                        for (a, b) in buttons.into_iter().zip([volume, repeat, shuffle]) {
                            same(from_left(a), from_right(b));
                        }
                    }
                    // The ends are alike, and so is the room beside the tile.
                    [shuffle, repeat] => {
                        same(from_left(buttons[0]), from_right(repeat));
                        same(tile.rect.left() - buttons[2], shuffle - tile.rect.right());
                    }
                    [] => same(from_left(p.previous.left()), from_right(tile.rect.right())),
                    _ => panic!("{others:?}"),
                }
            }
        }
    }

    #[test]
    fn parts_go_in_order_as_the_bar_gets_narrower() {
        for scale in SCALES {
            let t = scaled(scale);
            // Whether the title, the volume, shuffle and repeat, and the tile are there.
            for (width, there) in [
                (680.0, [true, true, true, true]),
                (570.0, [true, true, true, true]),
                (550.0, [false, true, true, true]),
                (490.0, [false, true, true, true]),
                (470.0, [false, false, true, true]),
                (430.0, [false, false, true, true]),
                (410.0, [true, false, false, true]),
                (320.0, [false, false, false, true]),
                (300.0, [false, false, false, false]),
                (200.0, [false, false, false, false]),
            ] {
                let p = Places::of(strip(width, &t), &t, 31.0 * scale);
                let title = p.tile.is_some_and(|tile| tile.title.is_some());
                let shown = [
                    title,
                    p.volume.is_some(),
                    p.modes.is_some(),
                    p.tile.is_some(),
                ];
                assert_eq!(shown, there, "{scale} {width}");
            }
            let tile = Places::of(strip(WIDTH, &t), &t, 31.0 * scale).tile;
            let tile = tile.expect("tile").rect.size() / scale;
            assert!((tile - Vec2::new(300.0, 50.0)).length() < 0.1, "{tile}");
        }
    }

    #[test]
    fn parts_stay_inside_and_apart_at_every_width() {
        for scale in SCALES {
            let t = scaled(scale);
            for width in widths() {
                let rect = strip(width, &t);
                for time in [31.0, 60.0] {
                    let p = Places::of(rect, &t, time * scale);
                    let parts = parts(&p);
                    for part in &parts {
                        assert!(rect.contains_rect(*part), "{scale} {width} {part:?}");
                        assert!(part.is_positive(), "{scale} {width} {part:?}");
                    }
                    for pair in parts.windows(2) {
                        let gap = pair[1].left() - pair[0].right();
                        assert!(gap >= t.px(7.9), "{scale} {width} {pair:?}");
                    }
                    if let Some(tile) = p.tile {
                        assert!(tile.seek.height() >= t.px(16.0));
                        assert!(tile.rect.contains_rect(tile.seek));
                    }
                }
            }
        }
    }

    /// From an end of the slider to where its handle stops.
    const HANDLE_ROOM: f32 = 7.0;

    /// The bar in an egui context without a screen.
    struct Bench {
        ctx: Context,
        /// Measures texts without a frame of the bar.
        ruler: Context,
        t: PanelTheme,
        width: f32,
        time: f64,
        player: PlayerState,
        position: Duration,
        volume: Option<u8>,
        cover: Option<ArtTextures>,
    }

    #[derive(Default)]
    struct Drawn {
        ask: Option<Ask>,
        texts: Vec<(String, Rect)>,
        /// The middle and the radius of every disc.
        discs: Vec<(Pos2, f32)>,
        /// The part that shows of each box filled with the accent.
        accent: Vec<Rect>,
        /// The bounds of the lines and shapes that icons are made of.
        icons: Vec<Rect>,
        /// The middle of the last colon of each time.
        colons: Vec<(String, f32)>,
        pictures: Vec<TextureId>,
        cursor: CursorIcon,
    }

    impl Drawn {
        fn find(&self, text: &str) -> Option<Rect> {
            let found = self.texts.iter().find(|(t, _)| t == text);
            found.map(|(_, rect)| *rect)
        }

        fn colon(&self, time: &str) -> f32 {
            let found = self.colons.iter().find(|(t, _)| t == time);
            found.expect(time).1
        }
    }

    impl Bench {
        fn new(width: f32) -> Self {
            let [ctx, ruler] = [(); 2].map(|()| {
                let ctx = Context::default();
                crate::ui::install_fonts(&ctx);
                ctx
            });
            let song = SongInfo {
                id: 1,
                file: "a.flac".into(),
                title: "Lanterns".into(),
                artist: "Marlow Fern".into(),
                album: String::new(),
                duration: Some(s(200)),
                origin: Origin::Mpd,
            };
            let mut bench = Self {
                ctx,
                ruler,
                t: PanelTheme::default(),
                width,
                time: 0.0,
                player: PlayerState::snapshot(song, s(50), PlayState::Playing),
                position: s(50),
                volume: Some(40),
                cover: None,
            };
            // The first frame only measures it.
            bench.frame(vec![]);
            bench
        }

        fn rect(&self) -> Rect {
            strip(self.width, &self.t)
        }

        fn places(&self) -> Places {
            let mut times = 0.0;
            let playing = Playing {
                position: self.position,
                ..Default::default()
            };
            let mut output = self.ruler.run_ui(RawInput::default(), |ui| {
                times = times_width(ui, &self.t, &self.player, &playing);
            });
            output.textures_delta.clear();
            Places::of(self.rect(), &self.t, times)
        }

        fn tile(&self) -> Tile {
            self.places().tile.expect("tile")
        }

        /// Where the line at the tile's foot is so far along.
        fn on_line(&self, fraction: f32) -> Pos2 {
            let line = self.tile().rect;
            Pos2::new(line.left() + fraction * line.width(), line.bottom() - 4.0)
        }

        /// The part of the slider's panel that sets the volume, from its bottom to its top.
        fn slider(&self) -> [Pos2; 2] {
            let x = self.places().volume.expect("volume").center().x;
            let bottom = self.rect().top() - 8.0;
            [
                bottom - 12.0 - HANDLE_ROOM,
                bottom - 164.0 + 12.0 + 28.0 + HANDLE_ROOM,
            ]
            .map(|y| Pos2::new(x, y))
        }

        fn open_slider(&mut self) {
            let at = self.places().volume.expect("volume").center();
            assert_eq!(self.click(at), []);
            for _ in 0..3 {
                self.frame(vec![]);
            }
            assert!(slider_open(&self.ctx));
        }

        fn frame(&mut self, events: Vec<Event>) -> Drawn {
            self.time += 0.1;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(4000.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let mut drawn = Drawn::default();
            let mut output = self.ctx.run_ui(input, |ui| {
                // In a layer like that of the window.
                let area = Area::new(Id::unique("strip"))
                    .order(Order::Foreground)
                    .fixed_pos(self.rect().min)
                    .default_size(self.rect().size())
                    .fade_in(false);
                area.show(ui.ctx(), |ui| {
                    ui.allocate_exact_size(self.rect().size(), Sense::hover());
                    let place = UiBuilder::new().id_salt("bar").max_rect(self.rect());
                    let ui = &mut ui.new_child(place);
                    let playing = Playing {
                        position: self.position,
                        volume: self.volume,
                        cover: self.cover.as_ref(),
                    };
                    let ask = show(ui, &self.t, &self.player, &playing);
                    drawn.ask = drawn.ask.or(ask);
                });
            });
            output.textures_delta.clear();
            drawn.cursor = output.platform_output.cursor_icon;
            for ClippedShape {
                shape, clip_rect, ..
            } in &output.shapes
            {
                match shape {
                    Shape::Text(text) => {
                        let said = text.galley.text().to_owned();
                        let mut glyphs = text.galley.rows.iter().flat_map(|row| &row.glyphs);
                        if let Some(colon) = glyphs.rfind(|glyph| glyph.chr == ':') {
                            let middle = colon.pos.x + colon.advance_width / 2.0;
                            drawn.colons.push((said.clone(), text.pos.x + middle));
                        }
                        let rect = Rect::from_min_size(text.pos, text.galley.size());
                        drawn.texts.push((said, rect));
                    }
                    Shape::Rect(r) => {
                        drawn.pictures.push(r.fill_texture_id());
                        if r.fill == self.t.accent {
                            drawn.accent.push(r.rect.intersect(*clip_rect));
                        }
                    }
                    Shape::Circle(c) => drawn.discs.push((c.center, c.radius)),
                    Shape::Mesh(_) | Shape::Path(_) => {
                        drawn.icons.push(shape.visual_bounding_rect());
                    }
                    _ => {}
                }
            }
            drawn
        }

        /// Clicks at `pos` and returns what the frames ask for.
        fn click(&mut self, pos: Pos2) -> Vec<Ask> {
            let frames = [
                vec![Event::PointerMoved(pos)],
                vec![button(pos, true)],
                vec![button(pos, false)],
                vec![],
            ];
            let asked = frames.map(|events| self.frame(events).ask);
            asked.into_iter().flatten().collect()
        }

        /// Turns the wheel at `pos` and returns what that asks for.
        fn scroll(&mut self, pos: Pos2, unit: MouseWheelUnit, y: f32) -> Option<Ask> {
            let wheel = Event::MouseWheel {
                source: egui::MouseWheelSource::Wheel,
                unit,
                delta: Vec2::new(0.0, y),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![wheel]).ask
        }
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// The buttons that send a command, with what each asks for.
    fn buttons(p: Places) -> Vec<(Rect, Ask)> {
        let modes = [Command::ToggleRandom, Command::ToggleRepeat];
        let modes = p.modes.into_iter().flatten().zip(modes);
        let transport = [
            (p.previous, Command::Previous),
            (p.play, Command::TogglePause),
            (p.next, Command::Next),
        ];
        let all = transport.into_iter().chain(modes);
        all.map(|(place, command)| (place, Ask::Playback(command)))
            .collect()
    }

    #[test]
    fn each_button_sends_its_command() {
        for (width, count) in [(680.0, 5), (516.0, 5), (450.0, 5), (400.0, 3), (250.0, 3)] {
            for state in [PlayState::Playing, PlayState::Paused] {
                let mut b = Bench::new(width);
                b.player.state = state;
                let buttons = buttons(b.places());
                assert_eq!(buttons.len(), count, "{width}");
                for (place, ask) in buttons {
                    assert_eq!(b.click(place.center()), [ask], "{width}");
                }
            }
        }
    }

    #[test]
    fn shuffle_and_repeat_show_what_the_player_does() {
        let mut b = Bench::new(WIDTH);
        let [shuffle, repeat] = b.places().modes.expect("modes");
        // Whether there is a dot below a button, and what its tooltip says it does.
        let mut look = |place: Rect, random: bool, repeat: bool| {
            b.player.random = random;
            b.player.repeat = repeat;
            b.frame(vec![Event::PointerMoved(Pos2::ZERO)]);
            for _ in 0..5 {
                b.frame(vec![]);
            }
            let rest = b.frame(vec![]);
            let below =
                |(at, _): &(Pos2, f32)| at.x == place.center().x && at.y > place.center().y + 10.0;
            let dot = rest.discs.iter().any(below);
            let mut tips = vec![];
            for i in 0..20 {
                let over = place.center() + Vec2::new(i.min(1) as f32, 0.0);
                let events = vec![Event::PointerMoved(over)];
                tips = b.frame(if i < 2 { events } else { vec![] }).texts;
            }
            let tip = tips.into_iter().map(|(text, _)| text);
            let tip = tip.filter(|text| text.starts_with("Turn"));
            (dot, tip.collect::<Vec<_>>())
        };
        for other in [false, true] {
            for (place, name) in [(shuffle, "shuffle"), (repeat, "repeat")] {
                for on in [false, true] {
                    let (dot, tip) = match name {
                        "shuffle" => look(place, on, other),
                        _ => look(place, other, on),
                    };
                    assert_eq!(dot, on, "{name}");
                    let turns = if on { "off" } else { "on" };
                    assert_eq!(tip, [format!("Turn {name} {turns}")]);
                }
            }
        }
    }

    #[test]
    fn a_clicked_button_does_not_take_the_keyboard() {
        let mut b = Bench::new(WIDTH);
        let mut all: Vec<Pos2> = buttons(b.places())
            .iter()
            .map(|(p, _)| p.center())
            .collect();
        all.push(b.on_line(0.5));
        for at in all {
            assert_eq!(b.click(at).len(), 1);
            assert_eq!(b.ctx.memory(|m| m.focused()), None);
            for key in [Key::Space, Key::Enter] {
                let press = |pressed| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                };
                for pressed in [true, false] {
                    assert_eq!(b.frame(vec![press(pressed)]).ask, None, "{key:?}");
                }
            }
        }
    }

    #[test]
    fn dragging_the_line_seeks_once_when_it_is_let_go() {
        let mut b = Bench::new(WIDTH);
        let times = b.tile().times;
        b.frame(vec![Event::PointerMoved(b.on_line(0.25))]);
        assert_eq!(b.frame(vec![button(b.on_line(0.25), true)]).ask, None);
        for (fraction, target) in [(0.401, "1:20"), (0.501, "1:40"), (0.7501, "2:30")] {
            let drawn = b.frame(vec![Event::PointerMoved(b.on_line(fraction))]);
            assert_eq!(drawn.ask, None);
            // The target takes the place of the elapsed time.
            let shown = drawn.find(target).expect(target);
            assert!(times.x_range().contains(shown.center().x), "{shown:?}");
            assert_eq!(drawn.find("0:50"), None);
        }
        // It stays with the line wherever the pointer goes.
        let far = Pos2::new(b.on_line(0.7501).x, 10.0);
        assert!(b
            .frame(vec![Event::PointerMoved(far)])
            .find("2:30")
            .is_some());
        let end = b.frame(vec![button(far, false)]);
        let Some(Ask::Playback(Command::SeekTo(to))) = end.ask else {
            panic!("{:?}", end.ask);
        };
        // Nor does the old time flash up before the seek is sent.
        assert!(end.find("2:30").is_some() && end.find("0:50").is_none());
        assert!(to.abs_diff(s(150)) < Duration::from_millis(200), "{to:?}");
        for _ in 0..5 {
            let after = b.frame(vec![]);
            assert_eq!(after.ask, None);
            assert!(after.find("0:50").is_some());
        }
        // A click seeks as well, and the end stays short of the end of the song.
        let clicked = b.click(b.on_line(1.0) - Vec2::X * 0.1);
        assert_eq!(clicked, [Ask::Playback(Command::SeekTo(s(199)))]);
    }

    #[test]
    fn only_the_lower_part_of_the_tile_seeks() {
        for scale in SCALES {
            let mut b = Bench::new(WIDTH);
            b.t = scaled(scale);
            let tile = b.tile().rect;
            let at = |up: f32| Pos2::new(tile.center().x, tile.bottom() - up * scale);
            for (up, seeks) in [(1.0, 1), (15.5, 1), (19.0, 0), (30.0, 0), (48.0, 0)] {
                let pos = at(up);
                assert_eq!(b.click(pos).len(), seeks, "{scale} {up}");
                // A drag from there, and to there, is the same.
                b.frame(vec![Event::PointerMoved(pos)]);
                let to = pos + Vec2::new(60.0, 0.0);
                let mut asked = vec![];
                for event in [
                    button(pos, true),
                    Event::PointerMoved(to),
                    button(to, false),
                ] {
                    asked.push(b.frame(vec![event]).ask);
                }
                assert_eq!(asked.iter().flatten().count(), seeks, "{scale} {up}");
                assert_eq!(asked[2].is_some(), seeks == 1, "{scale} {up}");
            }
        }
    }

    #[test]
    fn the_line_shows_how_far_the_song_is_and_grows_under_the_pointer() {
        let mut b = Bench::new(WIDTH);
        let tile = b.tile().rect;
        let quarter = tile.left() + tile.width() / 4.0;
        let on_line = |drawn: &Drawn| drawn.accent.iter().copied().find(|r| r.width() > 20.0);
        // The handle is the one disc on the line.
        let handle = |drawn: &Drawn| {
            let discs = drawn.discs.iter();
            let on_line = discs
                .filter(|(at, r)| tile.contains(*at) && *r > 5.0)
                .count();
            on_line > 0
        };
        for _ in 0..5 {
            b.frame(vec![]);
        }
        let rest = b.frame(vec![]);
        let line = on_line(&rest).expect("line");
        assert!(
            (line.right() - quarter).abs() < 0.1 && line.height() == 3.0,
            "{line:?}"
        );
        assert_eq!((line.left(), line.bottom()), (tile.left(), tile.bottom()));
        assert!(
            !handle(&rest) && rest.find("3:20").is_none(),
            "{:?} {:?}",
            rest.discs,
            rest.texts
        );
        let time = rest.find("0:50").expect("elapsed");
        // Anywhere on the tile.
        for at in [
            tile.left_top() + Vec2::splat(12.0),
            tile.center(),
            b.on_line(0.9),
        ] {
            b.frame(vec![Event::PointerMoved(at)]);
            for _ in 0..5 {
                b.frame(vec![]);
            }
            let lit = b.frame(vec![]);
            assert_eq!(on_line(&lit).expect("line").height(), 7.0);
            assert!(handle(&lit));
            let [elapsed, length] = ["0:50", "3:20"].map(|time| lit.find(time).expect(time));
            assert!(length.top() > elapsed.center().y + 5.0);
            assert!(elapsed.top() < time.top() && length.top() > time.top());
            assert!(tile.contains_rect(elapsed) && tile.contains_rect(length));
            // Beside the tile it goes back.
            b.frame(vec![Event::PointerMoved(Pos2::ZERO)]);
            for _ in 0..5 {
                b.frame(vec![]);
            }
            assert_eq!(on_line(&b.frame(vec![])), Some(line));
        }
    }

    #[test]
    fn a_song_of_unknown_length_has_no_line_to_drag() {
        for length in [None, Some(Duration::ZERO)] {
            let mut b = Bench::new(WIDTH);
            b.player.current.as_mut().expect("song").duration = length;
            assert_eq!(b.click(b.on_line(0.5)), []);
            for _ in 0..3 {
                b.frame(vec![]);
            }
            // Nor does it look like one.
            let drawn = b.frame(vec![]);
            assert_eq!(drawn.cursor, CursorIcon::Default);
            assert!(drawn.find("0:50").is_some() && drawn.find(NO_TIME).is_some());
        }
        let mut b = Bench::new(WIDTH);
        assert_ne!(b.click(b.on_line(0.5)), []);
        assert_eq!(b.frame(vec![]).cursor, CursorIcon::PointingHand);
    }

    #[test]
    fn nothing_playing_disables_it() {
        let mut b = Bench::new(WIDTH);
        let places = b.places();
        b.player = PlayerState::default();
        b.position = Duration::ZERO;
        let drawn = b.frame(vec![]);
        assert!(drawn.find(NOTHING).is_some(), "{:?}", drawn.texts);
        assert_eq!(drawn.find("0:00"), None);
        for (place, ask) in buttons(places) {
            assert_eq!(b.click(place.center()), [], "{ask:?}");
        }
        assert_eq!(b.click(b.on_line(0.5)), []);
        let volume = places.volume.expect("volume").center();
        assert_eq!(b.click(volume), []);
        assert!(!slider_open(&b.ctx));
        assert_eq!(b.scroll(volume, MouseWheelUnit::Line, 1.0), None);
        // Where the title has no room, a tooltip says why.
        b.width = 516.0;
        let play = b.places().play.center();
        assert_eq!(b.frame(vec![Event::PointerMoved(play)]).find(NOTHING), None);
        let why = (0..20).any(|_| b.frame(vec![]).find(NOTHING).is_some());
        assert!(why);
    }

    #[test]
    fn the_wheel_over_the_button_changes_the_volume() {
        let mut b = Bench::new(WIDTH);
        let at = b.places().volume.expect("volume").center();
        let line = MouseWheelUnit::Line;
        for (volume, lines, to) in [
            (40, 1.0, Some(45)),
            (40, -2.0, Some(30)),
            (0, 1.0, Some(5)),
            (3, -1.0, Some(0)),
            (98, 1.0, Some(100)),
            // It is there already.
            (0, -1.0, None),
            (100, 1.0, None),
        ] {
            b.volume = Some(volume);
            let to = to.map(Ask::Volume);
            assert_eq!(b.scroll(at, line, lines), to, "{volume} {lines}");
            assert_eq!(b.frame(vec![]).ask, None);
        }
        // The small steps of a touchpad add up.
        b.volume = Some(40);
        let steps = [2.0; 8].map(|y| b.scroll(at, MouseWheelUnit::Point, y));
        assert_eq!(steps.iter().flatten().count(), 2, "{steps:?}");
        assert!(steps.iter().flatten().all(|ask| *ask == Ask::Volume(41)));
        // Elsewhere on the bar it does nothing.
        assert_eq!(b.scroll(b.places().play.center(), line, 1.0), None);
        b.volume = None;
        assert_eq!(b.scroll(at, line, 1.0), None);
    }

    #[test]
    fn a_player_without_a_volume_has_the_button_disabled() {
        for (volume, says) in [
            (None, NO_VOLUME),
            (Some(0), "Volume 0%"),
            (Some(40), "Volume 40%"),
            (Some(100), "Volume 100%"),
        ] {
            let mut b = Bench::new(WIDTH);
            b.volume = volume;
            let at = b.places().volume.expect("volume").center();
            b.frame(vec![Event::PointerMoved(at)]);
            let told = (0..20).any(|_| b.frame(vec![]).find(says).is_some());
            assert!(told, "{says}");
            assert_eq!(b.click(at), []);
            assert_eq!(slider_open(&b.ctx), volume.is_some(), "{volume:?}");
            b.click(at);
            assert!(!slider_open(&b.ctx));
        }
    }

    #[test]
    fn tooltips_are_clear_of_the_bar() {
        let title = "Lanterns Over Water, or What the Harbour Kept";
        let mut b = Bench::new(WIDTH);
        b.player.current.as_mut().expect("song").title = title.into();
        let p = b.places();
        let on_title = b.tile().title.expect("title").center();
        for (at, says) in [
            (p.play.center(), "Pause (Space)"),
            (p.volume.expect("volume").center(), "Volume 40%"),
            (on_title, "Marlow Fern"),
        ] {
            b.frame(vec![Event::PointerMoved(at)]);
            for _ in 0..20 {
                b.frame(vec![]);
            }
            let drawn = b.frame(vec![]);
            // The title and the artist are in one text there.
            let tip = drawn
                .texts
                .iter()
                .find(|(text, rect)| text.contains(says) && !b.rect().contains(rect.center()));
            let (_, tip) = tip.unwrap_or_else(|| panic!("{says} {:?}", drawn.texts));
            assert!(!tip.intersects(b.rect()), "{says} {tip:?}");
        }
    }

    #[test]
    fn a_muted_player_has_an_icon_of_its_own() {
        let mut b = Bench::new(WIDTH);
        let place = b.places().volume.expect("volume");
        let mut icon = |volume| {
            b.volume = volume;
            let drawn = b.frame(vec![]);
            let icon = drawn.icons.into_iter().filter(|r| place.contains_rect(*r));
            icon.collect::<Vec<_>>()
        };
        let [none, muted, low, full] = [None, Some(0), Some(1), Some(100)].map(&mut icon);
        assert!(!muted.is_empty());
        assert_ne!(muted, low);
        assert_eq!(low, full);
        assert_eq!(low, none);
    }

    #[test]
    fn the_slider_sets_the_volume_from_its_bottom_to_its_top() {
        let mut b = Bench::new(WIDTH);
        b.open_slider();
        let [bottom, top] = b.slider();
        for (at, percent) in [(0.0, 0), (0.25, 25), (0.5, 50), (1.0, 100)] {
            let at = bottom + (top - bottom) * at;
            let asked = b.click(at);
            assert!(!asked.is_empty(), "{percent}");
            for ask in asked {
                assert_eq!(ask, Ask::Volume(percent));
            }
            assert!(slider_open(&b.ctx));
        }
        assert!(b.scroll(bottom, MouseWheelUnit::Line, 1.0) == Some(Ask::Volume(45)));
    }

    #[test]
    fn a_drag_shows_its_own_volume_while_the_player_is_slow() {
        let mut b = Bench::new(WIDTH);
        b.open_slider();
        let [bottom, top] = b.slider();
        let at = |percent: f32| bottom + (top - bottom) * percent / 100.0;
        assert!(b.frame(vec![]).find("40").is_some());
        b.frame(vec![Event::PointerMoved(at(40.0))]);
        assert_eq!(b.frame(vec![button(at(40.0), true)]).ask, None);
        for (percent, reported) in [(55, 40), (70, 41), (80, 55)] {
            b.volume = Some(reported);
            let drawn = b.frame(vec![Event::PointerMoved(at(percent as f32))]);
            assert_eq!(drawn.ask, Some(Ask::Volume(percent)));
            assert!(drawn.find(&percent.to_string()).is_some());
            assert_eq!(drawn.find(&reported.to_string()), None);
        }
        // Past the end it is full, and stays with the pointer beside the slider.
        let past = at(100.0) + Vec2::new(-300.0, -90.0);
        let drawn = b.frame(vec![Event::PointerMoved(past)]);
        assert_eq!(drawn.ask, Some(Ask::Volume(100)));
        let end = b.frame(vec![button(past, false)]);
        assert_eq!(end.ask, Some(Ask::Volume(100)));
        assert!(end.find("100").is_some());
        // From then on it shows what it is told.
        b.volume = Some(99);
        let after = b.frame(vec![]);
        assert_eq!(after.ask, None);
        assert!(after.find("99").is_some());
        assert!(slider_open(&b.ctx));
    }

    #[test]
    fn times_keep_their_place_as_they_change() {
        for over in [false, true] {
            let mut b = Bench::new(WIDTH);
            b.player.current.as_mut().expect("song").duration = Some(s(6_100));
            let tile = b.tile();
            let on = if over { tile.rect.center() } else { Pos2::ZERO };
            b.frame(vec![Event::PointerMoved(on)]);
            for _ in 0..5 {
                b.frame(vec![]);
            }
            let mut at = vec![];
            for secs in [0, 9, 11, 59, 60, 111, 599, 600, 3_599, 3_600, 6_005] {
                b.position = s(secs);
                assert_eq!(b.tile(), tile);
                let drawn = b.frame(vec![]);
                let time = fmt_time(s(secs));
                let top = drawn.find(&time).expect("time").top();
                // The seconds are as far from the end whatever they are.
                at.push([drawn.colon(&time), top]);
                if over {
                    assert!((drawn.colon("101:40") - at[0][0]).abs() < 0.1);
                }
            }
            for [x, y] in &at {
                assert!((x - at[0][0]).abs() < 0.1 && *y == at[0][1], "{at:?}");
            }
        }
    }

    #[test]
    fn nothing_moves_with_the_song() {
        for width in [516.0, 600.0, WIDTH] {
            let mut b = Bench::new(width);
            let mut at = vec![];
            for (title, length) in [
                ("Io", Some(s(9))),
                (
                    "Lanterns Over Water, or What the Harbour Kept",
                    Some(s(6_100)),
                ),
                ("", None),
            ] {
                let song = b.player.current.as_mut().expect("song");
                (song.title, song.duration) = (title.into(), length);
                let p = b.places();
                let tile = p.tile.expect("tile");
                at.push((p.play, tile.rect, tile.cover, p.modes, p.volume));
            }
            at.dedup();
            assert_eq!(at.len(), 1, "{width} {at:?}");
        }
    }

    #[test]
    fn a_long_title_is_cut_off_and_in_full_in_a_tooltip() {
        let long = "Lanterns Over Water, or What the Harbour Kept".to_owned();
        for title in ["Lanterns", &long] {
            let mut b = Bench::new(WIDTH);
            b.player.current.as_mut().expect("song").title = title.to_owned();
            let place = b.tile().title.expect("title");
            let drawn = b.frame(vec![Event::PointerMoved(place.center())]);
            let whole = drawn
                .texts
                .iter()
                .filter(|(_, rect)| place.contains(rect.left_center()));
            let whole: Vec<_> = whole.collect();
            assert_eq!(whole.len(), 2, "{whole:?}");
            for (text, rect) in whole {
                assert!(rect.right() <= place.right() + 0.5, "{text:?} {rect:?}");
            }
            let tip = format!("{title}\nMarlow Fern");
            let shown = (0..20).any(|_| b.frame(vec![]).find(&tip).is_some());
            assert_eq!(shown, title == long, "{title}");
        }
    }

    #[test]
    fn the_cover_is_its_small_copy() {
        let mut b = Bench::new(WIDTH);
        let cover = |side| {
            cover_images(
                RgbImage::from_pixel(side, side, [200, 30, 40].into()).into(),
                None,
            )
        };
        let images = cover(1024);
        assert_eq!(images.small.size, [96, 96]);
        assert_eq!(images.cover.size, [1024, 1024]);
        let art = upload(&b.ctx, "a.flac", images);
        let (small, large) = (art.small.id(), art.cover.id());
        b.cover = Some(art);
        let pictures = b.frame(vec![]).pictures;
        assert!(pictures.contains(&small) && !pictures.contains(&large));
        // Neither the grey pixel of a song without a cover nor the cover of the song before.
        let missing = upload(&b.ctx, "b.flac", cover(1));
        let small = missing.small.id();
        b.cover = Some(missing);
        assert!(!b.frame(vec![]).pictures.contains(&small));
        let last = upload(&b.ctx, "c.flac", cover(64));
        let small = last.small.id();
        b.cover = Some(last);
        assert!(b.frame(vec![]).pictures.contains(&small));
        b.player = PlayerState::default();
        assert!(!b.frame(vec![]).pictures.contains(&small));
    }
}
