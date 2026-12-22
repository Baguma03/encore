//! Layout modelled on the Spotify desktop client's fullscreen mode, with controls styled after
//! Quickshell's media widget: a rounded-square play/pause button level with the bottom of the
//! album art, and a full-width wavy seek bar, optionally between previous and next buttons.

use egui::{Align2, Color32, CursorIcon, Galley, Id, Painter, Pos2, Rect, Sense, Vec2};

use super::backdrop;
use super::classic;
use super::flowing_lyrics::paint_lyrics;
use super::icons::{paint_icon, Icon};
use super::scheme::{mix, Scheme};
use super::up_next::{self, UpNext};
use super::vibrant;
use super::wavy::{self, BarColors, Wavy};
use super::widgets::{ease, lerp, seek_input};
use super::{cover_rect, display_bold, display_light, fit_text, with_alpha, View, FULL_UV};
use crate::art::ArtTextures;
use crate::config::LyricsAlign;
use crate::export::Aspect;
use crate::layout::LayoutSpec;
use crate::player::{Command, PlayState};

pub static LAYOUT: LayoutSpec = LayoutSpec {
    id: "encore-classic",
    name: "Encore Classic",
    draw,
    aspects: &[Aspect::Landscape],
    artist_bg: true,
    artist_image: true,
    aligns_lyrics: true,
    lyrics_align: LyricsAlign::Right,
    flows_lyrics: true,
    writes_lyrics: false,
    shows_notes: false,
    animated_backdrop: false,
};

const BACKGROUND_IMAGE_TINT: Color32 = Color32::from_rgb(75, 75, 75);
const BACKGROUND: Color32 = Color32::from_rgb(50, 50, 50);

/// Height of the active lyric line's top above the album art, relative to the art's height.
const ACTIVE_LINE_RISE: f32 = 0.6;
/// Space between the lyrics and the title, relative to the gap between the art and the title.
const LYRICS_BOTTOM_GAP: f32 = 1.5;
/// Corner radius of the album art relative to its size.
const ART_RADIUS: f32 = 0.035;

/// Seconds for the seek bar's wave to flatten when paused or rise again.
const WAVE_FADE: f32 = 0.35;
/// Seconds for the play button to change colour between playing and paused.
const BUTTON_MORPH: f32 = 0.2;
/// Share of an icon's em box left of the skip icons' visible outline.
const ICON_SIDE_BEARING: f32 = 0.19;
/// Height of the seek bar's handle relative to its line width.
const HANDLE_HEIGHT: f32 = 3.6;

/// Positions of the bottom block, shared by drawing and hit-testing.
struct Block {
    art: Rect,
    /// Top-left corner of the title.
    title: Pos2,
    /// Font size of the title; the artist is half of it.
    title_size: f32,
    /// Icon size of the previous and next buttons, which are as tall as the controls row.
    icon: f32,
    /// Whether the previous and next buttons show.
    skip_buttons: bool,
    previous: Rect,
    next: Rect,
    /// The seek bar's row, between the previous and next buttons when they show and from
    /// margin to margin otherwise.
    bar: Rect,
    play: Rect,
    /// Thickness of the seek bar's wave and track.
    line: f32,
}

impl Block {
    fn new(screen: Rect, skip_buttons: bool) -> Self {
        let (w, h) = (screen.width(), screen.height());
        let unit = w.min(h);
        let art_size = unit / 3.0 * 1.12;
        let (left, right) = (screen.left() + w / 16.0, screen.right() - w / 16.0);
        let art = Rect::from_min_size(
            Pos2::new(left, screen.top() + h / 6.0 * 5.0 - art_size),
            Vec2::splat(art_size),
        );
        let title = Pos2::new(art.right() + art_size * 0.1, art.top() + art_size * 0.4);

        let play_size = unit * 0.105;
        let play = Rect::from_min_max(
            Pos2::new(right - play_size, art.bottom() - play_size),
            Pos2::new(right, art.bottom()),
        );

        // The controls row runs along the bottom between the side margins, the icons' visible
        // outlines reaching the margins.
        let icon = unit * 0.055;
        let row_y = screen.top() + h * 0.903;
        let row = Rect::from_x_y_ranges(left..=right, row_y - icon / 2.0..=row_y + icon / 2.0);
        let previous = Rect::from_min_size(
            Pos2::new(left - icon * ICON_SIDE_BEARING, row.top()),
            Vec2::splat(icon),
        );
        let next = Rect::from_min_size(
            Pos2::new(right + icon * ICON_SIDE_BEARING - icon, row.top()),
            Vec2::splat(icon),
        );
        let gap = unit * 0.008;
        let bar = if skip_buttons {
            Rect::from_x_y_ranges(
                previous.right() + gap..=(next.left() - gap).max(previous.right() + gap),
                row.y_range(),
            )
        } else {
            row
        };
        Self {
            art,
            title,
            title_size: unit / 9.0 * 0.9,
            icon,
            skip_buttons,
            previous,
            next,
            bar,
            play,
            line: (unit * 0.0065).max(2.0),
        }
    }

    fn wavy(&self, wave: f32, time: f64, pressed: bool) -> Wavy {
        Wavy {
            line: self.line,
            handle_height: HANDLE_HEIGHT,
            wave,
            time,
            pressed,
        }
    }
}

/// Draws the layout and returns the command a click asked for, if any. Clicks away from the
/// controls toggle play/pause.
pub fn draw(ui: &mut egui::Ui, view: &View) -> Option<Command> {
    let screen = ui.max_rect();
    let painter = ui.painter_at(screen);
    let block = Block::new(screen, view.skip_buttons);
    let background = (!view.capture)
        .then(|| ui.interact(screen, Id::unique("encore-classic-layout"), Sense::click()));
    let command = paint(ui, &painter, screen, &block, view);
    command.or_else(|| {
        background
            .filter(|r| r.clicked())
            .map(|_| Command::TogglePause)
    })
}

fn paint(
    ui: &egui::Ui,
    painter: &Painter,
    screen: Rect,
    block: &Block,
    view: &View,
) -> Option<Command> {
    let (w, h) = (screen.width(), screen.height());
    let origin = screen.min;
    let player = view.player;
    let scheme = view.scheme();
    let id = Id::unique("encore-classic-controls");

    painter.rect_filled(screen, 0.0, BACKGROUND);

    // Artist image, or the blurred album art when there is none or it is turned off.
    if backdrop::uses_artist_image(view) {
        let pan = view.motion.then(|| ui.input(|i| i.time));
        backdrop::paint_artist_image(painter, screen, &view.art, BACKGROUND_IMAGE_TINT, pan);
    } else {
        paint_art_backdrop(ui, painter, screen, view);
    }
    backdrop::paint_export_grain(painter, screen, view);

    // Album art
    let art_rect = block.art;
    classic::paint_art(painter, art_rect, view, ART_RADIUS);

    // Title and artist beside the art, clear of the play button.
    let (title, artist) = match &player.current {
        Some(song) => (song.title.as_str(), song.artist.as_str()),
        None => ("Nothing playing", ""),
    };
    let gap = w.min(h) * 0.03;
    let full = block.play.right() - block.title.x;
    let beside_button = block.play.left() - gap - block.title.x;
    let sizes = view.sizes;
    let fit = |text, size, width, color| fit_text(painter, text, display_bold, size, width, color);
    let artist_text = fit(
        artist,
        block.title_size / 2.0 * sizes.artist,
        beside_button,
        scheme.subtext,
    );
    let artist_gap = art_rect.height() * 0.05;
    // The title's top, raised when a font with tall lines would push the artist below the art.
    let title_top = |title: &Galley| {
        let height = title.size().y + artist_gap + artist_text.size().y;
        block.title.y.min(art_rect.bottom() - height)
    };
    let title_size = block.title_size * sizes.title;
    let mut title_text = fit(title, title_size, full, scheme.text);
    if title_top(&title_text) + title_text.size().y > block.play.top() - gap {
        title_text = fit(title, title_size, beside_button, scheme.text);
    }
    let title_pos = Pos2::new(block.title.x, title_top(&title_text));
    let artist_pos = title_pos + Vec2::new(0.0, title_text.size().y + artist_gap);
    painter.galley(title_pos, title_text, scheme.text);
    painter.galley(artist_pos, artist_text, scheme.subtext);

    let command = paint_controls(ui, painter, block, view, &scheme, id);

    // Date and time above the album art.
    let show_clock = view.show_clock && !view.capture;
    let clock_t = ease(
        ui.ctx()
            .animate_bool_with_time(id.with("clock"), show_clock, 0.4),
    );
    if clock_t > 0.0 {
        paint_clock(painter, art_rect, w.min(h), view, &scheme, clock_t);
    }

    // Up next card in the top-right corner.
    let up_next = UpNext::new(ui, screen, view);
    let colors = up_next::Colors {
        title: scheme.text,
        artist: scheme.subtext,
        track: with_alpha(scheme.text, 0.2),
        // A light shade of the art's primary colour.
        fill: mix(scheme.primary, scheme.text, 0.5),
        halo: 0.0,
    };
    up_next.paint(painter, view, &colors);

    // Lyrics in a column as wide as the Vibrant layout's, placed by the view's alignment between
    // the title's left edge and the play button's right edge. The active line's top stays at
    // `slot`, 60% of the art's height above the art; lines end one and a half art-to-title gaps
    // above the title, measured from where a larger title rose to. While the Up next card shows,
    // the area's top moves below it when the column reaches under the card.
    let x_range = lyrics_x_range(block, w, view.lyrics_align);
    let under_card = x_range.max > up_next.rect().left() - w * 0.02;
    let top = origin.y + h * 0.06;
    let enlarged = sizes.title > 1.0 || sizes.artist > 1.0;
    let title_y = if enlarged { title_pos.y } else { block.title.y };
    let bottom = title_y - LYRICS_BOTTOM_GAP * (block.title.x - art_rect.right());
    if bottom > top && x_range.span() > 0.0 {
        // The Vibrant layout's lyric size at the same window size.
        let base = (h / 22.0).min(x_range.span() / 14.0) * sizes.lyrics;
        let slot = (art_rect.top() - ACTIVE_LINE_RISE * art_rect.height()).clamp(top, bottom);
        let clear = if under_card {
            up_next.clear_below(top, h * 0.04)
        } else {
            top
        };
        // A card reaching further down than the active line's place pushes the line below it.
        let slot = slot.max(clear.min(bottom));
        let area = Rect::from_x_y_ranges(x_range, clear.min(slot)..=bottom);
        paint_lyrics(ui, painter, area, slot, base, view, scheme.text);
    }
    command
}

/// The date above the time, centred over the art with the time's bottom just above it, at
/// `alpha`. `unit` is the shorter side of the screen.
fn paint_clock(painter: &Painter, art: Rect, unit: f32, view: &View, scheme: &Scheme, alpha: f32) {
    let size = view.sizes.clock;
    // Centred on the art near the window's edge, a large clock shrinks to stay on screen.
    let time = fit_text(
        painter,
        &view.now.format("%H:%M").to_string(),
        display_bold,
        unit / 10.0 * size,
        (art.center().x - painter.clip_rect().left()) * 2.0,
        with_alpha(scheme.text, 0.85 * alpha),
    );
    let time_pos = Pos2::new(
        art.center().x - time.size().x / 2.0,
        art.top() - unit * 0.03 - time.size().y,
    );
    painter.text(
        Pos2::new(art.center().x, time_pos.y + unit * 0.005 * size),
        Align2::CENTER_BOTTOM,
        view.now.format("%a %-d %b").to_string(),
        display_light(unit * 0.028 * size),
        with_alpha(scheme.subtext, 0.6 * alpha),
    );
    painter.galley(time_pos, time, scheme.text);
}

/// The previous and next buttons either side of the wavy seek bar, and the play/pause
/// button. Returns the command a click asked for; decoration only when capturing.
fn paint_controls(
    ui: &egui::Ui,
    painter: &Painter,
    block: &Block,
    view: &View,
    scheme: &Scheme,
    id: Id,
) -> Option<Command> {
    let player = view.player;
    let playing = player.state == PlayState::Playing;
    let ctx = ui.ctx();
    let duration = player
        .current
        .as_ref()
        .and_then(|s| s.duration)
        .unwrap_or_default();
    let mut command = None;

    // Seek bar
    let wave = ease(ctx.animate_bool_with_time(id.with("wave"), playing, WAVE_FADE));
    let mut style = block.wavy(wave, ui.input(|i| i.time), false);
    let range = style.range(block.bar);
    let progress = player.progress();
    let shown = if view.capture {
        progress
    } else {
        let pad = Vec2::new(0.0, block.icon * 0.2);
        let bar = seek_input(
            ui,
            id.with("seek"),
            range,
            pad,
            progress,
            !duration.is_zero(),
        );
        style.pressed = bar.scrubbing;
        if let Some(fraction) = bar.seek {
            command = Some(Command::SeekTo(duration.mul_f32(fraction)));
        }
        bar.shown
    };
    let colors = BarColors {
        highlight: scheme.primary,
        track: scheme.secondary_container,
        handle: scheme.primary,
        dot: scheme.on_secondary_container,
    };
    wavy::paint(painter, block.bar, shown, &style, &colors);

    // Previous and next
    let skip_buttons = [
        (
            Icon::Previous,
            block.previous,
            Command::Previous,
            "previous",
        ),
        (Icon::Next, block.next, Command::Next, "next"),
    ];
    for (icon, rect, cmd, key) in skip_buttons.into_iter().filter(|_| block.skip_buttons) {
        let hover = hover_button(ui, view, rect, id.with(key), cmd, &mut command);
        if hover > 0.0 {
            painter.circle_filled(
                rect.center(),
                rect.width() * 0.6,
                with_alpha(scheme.secondary_container, hover * 0.8),
            );
        }
        paint_icon(
            painter,
            icon,
            rect.center(),
            block.icon,
            scheme.on_secondary_container,
        );
    }

    // Play/pause: the primary colour while playing, the secondary container while paused.
    let morph = ctx.animate_bool_with_time(id.with("play-morph"), playing, BUTTON_MORPH);
    let hover = hover_button(
        ui,
        view,
        block.play,
        id.with("play"),
        Command::TogglePause,
        &mut command,
    );
    let fill = scheme
        .secondary_container
        .lerp_to_gamma(scheme.primary, morph)
        .lerp_to_gamma(Color32::WHITE, 0.1 * hover);
    let icon_color = scheme
        .on_secondary_container
        .lerp_to_gamma(scheme.on_primary, morph);
    painter.rect_filled(block.play, block.play.width() * 0.36, fill);
    let icon = if playing { Icon::Pause } else { Icon::Play };
    paint_icon(
        painter,
        icon,
        block.play.center(),
        block.play.width() * 0.5,
        icon_color,
    );
    command
}

/// A clickable area that sets `command` to `cmd` when clicked. Returns its eased hover amount;
/// 0 when capturing.
fn hover_button(
    ui: &egui::Ui,
    view: &View,
    rect: Rect,
    id: Id,
    cmd: Command,
    command: &mut Option<Command>,
) -> f32 {
    if view.capture {
        return 0.0;
    }
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if response.clicked() {
        *command = Some(cmd);
    }
    ui.ctx()
        .animate_bool_with_time(id.with("hover"), response.hovered(), 0.15)
}

/// Blurred album art, moving when motion is on, darkened to the artist image's level.
fn paint_art_backdrop(ui: &egui::Ui, painter: &Painter, screen: Rect, view: &View) {
    let brightness = view.art.current.map_or(0.5, |a| a.brightness);
    if view.motion {
        let time = ui.input(|i| i.time);
        backdrop::paint_motion(painter, screen, &view.art, time, 1.0);
        let wash = (classic::motion_darkening(brightness) + 0.15).min(0.75);
        painter.rect_filled(screen, 0.0, with_alpha(Color32::BLACK, wash));
    } else {
        let draw = |art: &ArtTextures, a: f32| {
            let tex = &art.backdrop;
            let rect = cover_rect(tex.size_vec2(), screen);
            painter.image(tex.id(), rect, FULL_UV, with_alpha(Color32::WHITE, a));
        };
        if let Some(prev) = view.art.previous.filter(|_| view.art.fade < 1.0) {
            draw(prev, 1.0);
        }
        if let Some(cur) = view.art.current {
            draw(cur, view.art.fade);
        }
        let wash = lerp(0.2, 0.45, brightness);
        painter.rect_filled(screen, 0.0, with_alpha(Color32::BLACK, wash));
    }
}

/// Horizontal extent of the lyrics on a screen `width` wide: a column as wide as the Vibrant
/// layout's lyrics, no wider than the span from the title's left edge to the play button's
/// right edge, starting at the span's left edge, ending at its right edge (for both right-hand
/// alignments) or centred in it.
fn lyrics_x_range(block: &Block, width: f32, align: LyricsAlign) -> egui::Rangef {
    let (left, right) = (block.title.x, block.play.right().max(block.title.x));
    let column = vibrant::lyrics_width(width).min(right - left);
    match align {
        LyricsAlign::Left => egui::Rangef::new(left, left + column),
        LyricsAlign::Right | LyricsAlign::RightColumnLeftText => {
            egui::Rangef::new(right - column, right)
        }
        LyricsAlign::Center => {
            let center = (left + right) / 2.0;
            egui::Rangef::new(center - column / 2.0, center + column / 2.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn controls_line_up_with_the_art() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let b = Block::new(screen, true);
        // A little larger than a third of the shorter side.
        assert!(b.art.width() > 1080.0 / 3.0 * 1.1 && b.art.width() < 1080.0 / 3.0 * 1.15);
        assert_eq!(b.play.bottom(), b.art.bottom());
        assert!(b.title.x > b.art.right() && b.title.y > b.art.top());
        // The controls row runs below the art across the screen, its ends at the margins.
        assert!(b.bar.top() > b.art.bottom());
        assert!(b.previous.right() < b.bar.left());
        assert!(b.bar.right() < b.next.left());
        assert!(b.next.right() > b.play.right());
        assert!(b.previous.left() < b.art.left());
        assert!(b.bar.width() > 1920.0 * 0.8);

        // Without the skip buttons the bar runs from margin to margin.
        let full = Block::new(screen, false);
        assert_eq!(full.bar.left(), 1920.0 / 16.0);
        assert_eq!(full.bar.right(), 1920.0 - 1920.0 / 16.0);
        assert_eq!(full.bar.left(), full.art.left());
        assert_eq!(full.bar.right(), full.play.right());
        assert_eq!(full.bar.y_range(), b.bar.y_range());
    }

    #[test]
    fn lyrics_column_sits_between_the_title_and_the_play_button() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let b = Block::new(screen, true);
        let column = vibrant::lyrics_width(1920.0);
        let range = |align| lyrics_x_range(&b, 1920.0, align);
        let left = range(LyricsAlign::Left);
        assert_eq!(left.min, b.title.x);
        assert!((left.span() - column).abs() < 1e-3);
        let right = range(LyricsAlign::Right);
        assert_eq!(right.max, b.play.right());
        assert!((right.span() - column).abs() < 1e-3);
        let center = range(LyricsAlign::Center);
        assert!((center.center() - (b.title.x + b.play.right()) / 2.0).abs() < 1e-3);
        assert!((center.span() - column).abs() < 1e-3);
        assert_eq!(range(LyricsAlign::RightColumnLeftText), right);

        // A narrow screen clamps the column to the span.
        let narrow = Block::new(
            Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 1080.0)),
            true,
        );
        let range = lyrics_x_range(&narrow, 900.0, LyricsAlign::Left);
        assert!(range.max <= narrow.play.right() + 1e-3);
    }
}
