//! Lyrics for the layouts that follow the lyric alignment and flow: the active line at a fixed
//! height, with the lines around it moving in one of the [`LyricsFlow`]s.

use std::sync::Arc;
use std::time::Duration;

use egui::{Align, Color32, Galley, Id, Painter, Pos2, Rect};
use encore::lyrics::{Lyrics, LyricsState};

use super::lyrics_column::{self, INACTIVE_SCALE, LINE_EMPHASIS, SCROLL_RATE};
use super::widgets::{ease, lerp, paint_smeared_galley, smooth_value, GrowingLine};
use super::{display_bold, with_alpha, View};
use crate::config::{LyricsAlign, LyricsFlow};

/// Shown in place of an empty lyric line and before the first one.
const GAP_TEXT: &str = "• • •";
/// Seconds for the classic lyrics to scroll by one line.
const LYRICS_SCROLL: f64 = 0.6;
/// Seconds for the stacked lyrics to slide up by one line.
pub const STACK_SCROLL: f64 = 0.4;
/// Opacity of the active stacked line and of the three below it; the next step is gone.
const STACK_ALPHA: [f32; 5] = [1.0, 0.55, 0.35, 0.15, 0.0];
/// Vertical smear of moving stacked lines per line-per-second of scroll speed, relative to
/// the font size, and its ceiling.
const SMEAR: f32 = 0.08;
const MAX_SMEAR: f32 = 0.4;
/// Opacity of the line above and below the active one.
const PREVIOUS_ALPHA: f32 = 0.28;
const NEXT_ALPHA: f32 = 0.35;
/// Opacity of the line after the next one, barely visible below it.
const AFTER_NEXT_ALPHA: f32 = 0.04;
/// Size of the lines around the active one relative to it, as in the Classic layout.
pub const SIDE_SCALE: f32 = 0.9;

/// Lyric entries for the three-line view and the index of the active one. Synced lyrics start
/// with a gap marker shown before the first line; plain lyrics advance with `progress`.
pub fn lyric_entries(lyrics: &Lyrics, elapsed: Duration, progress: f32) -> (Vec<String>, usize) {
    match lyrics {
        Lyrics::Synced(lines) => {
            let entries = std::iter::once(GAP_TEXT.to_owned())
                .chain(lines.iter().map(|l| match l.text.trim() {
                    "" => GAP_TEXT.to_owned(),
                    t => t.to_owned(),
                }))
                .collect();
            let active = lyrics.current_line(elapsed).map_or(0, |i| i + 1);
            (entries, active)
        }
        Lyrics::Plain(lines) => {
            let entries: Vec<String> = lines
                .iter()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect();
            let last = entries.len().saturating_sub(1);
            let active = ((progress.clamp(0.0, 1.0) * entries.len() as f32) as usize).min(last);
            (entries, active)
        }
    }
}

/// Opacity of an entry `distance` lines below the scroll position (negative above it): full
/// on the active line, dimmed on its neighbours, barely visible on the line after the next one
/// and gone beyond it and two lines above.
pub fn trio_alpha(distance: f32) -> f32 {
    if distance < 0.0 {
        let d = -distance;
        return if d <= 1.0 {
            lerp(1.0, PREVIOUS_ALPHA, d)
        } else {
            lerp(PREVIOUS_ALPHA, 0.0, (d - 1.0).min(1.0))
        };
    }
    const BELOW: [f32; 4] = [1.0, NEXT_ALPHA, AFTER_NEXT_ALPHA, 0.0];
    let i = distance.floor() as usize;
    match (BELOW.get(i), BELOW.get(i + 1)) {
        (Some(&a), Some(&b)) => lerp(a, b, distance.fract()),
        _ => 0.0,
    }
}

/// Size of an entry `distance` lines from the scroll position, relative to the active line.
pub fn trio_scale(distance: f32) -> f32 {
    lerp(1.0, SIDE_SCALE, distance.abs().min(1.0))
}

/// An eased scroll from one entry to another, started at `since` seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroll {
    pub from: f32,
    pub to: f32,
    pub since: f64,
}

impl Scroll {
    /// Scroll position at time `now`, for a scroll lasting `secs`.
    pub fn at(self, now: f64, secs: f64) -> f32 {
        let t = ((now - self.since) / secs) as f32;
        lerp(self.from, self.to, ease(t))
    }

    /// Scroll speed at time `now` in lines per second, for a scroll lasting `secs`.
    pub fn speed(self, now: f64, secs: f64) -> f32 {
        const DT: f64 = 0.01;
        (self.at(now, secs) - self.at(now - DT, secs)) / DT as f32
    }

    /// Retargets a scroll lasting `secs` to `to` at `now`, continuing from where it is. Jumps
    /// of more than a couple of lines, as after a seek, only animate the last line.
    pub fn retarget(self, to: f32, now: f64, secs: f64) -> Self {
        if to == self.to {
            return self;
        }
        let here = self.at(now, secs);
        let from = if (to - here).abs() > 2.0 {
            to - (to - here).signum()
        } else {
            here
        };
        Self {
            from,
            to,
            since: now,
        }
    }
}

/// Text alignment within the lyrics' extent.
fn lyrics_halign(align: LyricsAlign) -> Align {
    match align {
        LyricsAlign::Left | LyricsAlign::RightColumnLeftText => Align::Min,
        LyricsAlign::Center => Align::Center,
        LyricsAlign::Right => Align::Max,
    }
}

/// Opacity of a stacked entry `distance` lines below the scroll position (negative above it):
/// full on the active line, fading over the three below it, and gone once it has moved a line
/// up.
pub fn stack_alpha(distance: f32) -> f32 {
    if distance <= -1.0 {
        0.0
    } else if distance < 0.0 {
        (1.0 + distance).powi(2)
    } else {
        let i = distance.floor() as usize;
        match (STACK_ALPHA.get(i), STACK_ALPHA.get(i + 1)) {
            (Some(&a), Some(&b)) => lerp(a, b, distance.fract()),
            _ => 0.0,
        }
    }
}

/// The eased scroll stored under `id`, retargeted to `target` at `now`; requests a repaint
/// while it moves.
fn scroll_to(ctx: &egui::Context, id: Id, target: f32, now: f64, secs: f64) -> Scroll {
    let scroll = ctx.data(|d| d.get_temp::<Scroll>(id)).map_or(
        Scroll {
            from: target,
            to: target,
            since: now,
        },
        |s| s.retarget(target, now, secs),
    );
    ctx.data_mut(|d| d.insert_temp(id, scroll));
    if scroll.at(now, secs) != target {
        ctx.request_repaint();
    }
    scroll
}

/// X position of galleys aligned by `halign` in `rect`.
fn aligned_x(rect: Rect, halign: Align) -> f32 {
    match halign {
        Align::Min => rect.left(),
        Align::Center => rect.center().x,
        Align::Max => rect.right(),
    }
}

/// The lyrics in `color` within `area`, aligned as the view asks with the active line's top at
/// height `slot`: the classic four lines, or synced lyrics in the stacked or scrolling flow.
/// `base` is the active line's font size. Lines wrap at the column's width scaled by their
/// size, as in the Vibrant layout, and dissolve towards the area's top and bottom edges.
pub fn paint_lyrics(
    ui: &egui::Ui,
    painter: &Painter,
    area: Rect,
    slot: f32,
    base: f32,
    view: &View,
    color: Color32,
) {
    let (Some(song), LyricsState::Found(lyrics)) = (&view.player.current, &view.lyrics) else {
        return;
    };
    if !view.lyrics_enabled {
        return;
    }
    let (entries, active) = lyric_entries(lyrics, view.player.elapsed(), view.player.progress());
    if entries.is_empty() {
        return;
    }
    let synced = matches!(lyrics.as_ref(), Lyrics::Synced(_));
    let id = Id::unique("flowing-lyrics").with(&song.file);
    let halign = lyrics_halign(view.lyrics_align);
    let lines = Lines {
        entries: &entries,
        active,
        slot,
        base,
        halign,
        color,
        exact: view.capture,
    };
    match view.lyrics_flow {
        LyricsFlow::Stacked if synced => {
            paint_stacked(ui, painter, area, &lines, id.with("stacked"))
        }
        LyricsFlow::Scrolling if synced => {
            paint_scrolling(ui, painter, area, &lines, id.with("scrolling"));
        }
        _ => paint_classic(ui, painter, area, &lines, synced, id),
    }
}

/// Lyric entries to draw and how.
struct Lines<'a> {
    entries: &'a [String],
    active: usize,
    /// Height of the active line's top.
    slot: f32,
    /// Font size of the active line.
    base: f32,
    halign: Align,
    color: Color32,
    /// Whether the sizes of growing lines are laid out exactly; see [`GrowingLine`].
    exact: bool,
}

impl Lines<'_> {
    /// Lays out `text` aligned on x = 0 at `scale`, which goes from `small` to 1. It wraps at
    /// `width` times its scale.
    fn lay_out(
        &self,
        painter: &Painter,
        text: &str,
        width: f32,
        small: f32,
        scale: f32,
    ) -> Arc<Galley> {
        let line = GrowingLine {
            text,
            font: display_bold(self.base),
            small,
            width,
            halign: self.halign,
            exact: self.exact,
        };
        line.layout(painter, scale)
    }
}

/// Four lines with the active one's top at the slot: the previous one dimmed above it, the next
/// one below and the one after that barely visible under it, scrolling up as the song moves on.
/// Lines dissolve where they cross the edges of `rect`. `synced` lyrics start with a gap
/// marker; the scroll is kept under `id`.
fn paint_classic(
    ui: &egui::Ui,
    painter: &Painter,
    rect: Rect,
    lines: &Lines,
    synced: bool,
    id: Id,
) {
    let Lines {
        entries,
        active,
        slot,
        base,
        halign,
        color,
        ..
    } = *lines;
    let now = ui.ctx().input(|i| i.time);
    let position =
        scroll_to(ui.ctx(), id, active as f32, now, LYRICS_SCROLL).at(now, LYRICS_SCROLL);
    let x = aligned_x(rect, halign);

    // Entries around the position, stacked from the top with their sizes for this frame.
    let first = (position.floor() as isize - 2).max(0) as usize;
    let last = (position.ceil() as usize + 3).min(entries.len() - 1);
    let gap = base * 0.75;
    let mut y = 0.0;
    let mut laid_out = Vec::with_capacity(last + 1 - first);
    for (i, text) in entries.iter().enumerate().take(last + 1).skip(first) {
        let distance = i as f32 - position;
        let scale = trio_scale(distance);
        let galley = lines.lay_out(painter, text, rect.width(), SIDE_SCALE, scale);
        let height = galley.size().y;
        laid_out.push((distance, y, galley));
        y += height + gap;
    }
    let top_of = |i: usize| laid_out.get(i.checked_sub(first)?).map(|(_, top, _)| *top);
    let below = position.floor().max(0.0) as usize;
    let here = match (top_of(below), top_of(below + 1)) {
        (Some(a), Some(b)) => lerp(a, b, position - below as f32),
        (Some(a), None) => a,
        _ => 0.0,
    };

    for (i, (distance, top, galley)) in laid_out.into_iter().enumerate() {
        let mut a = trio_alpha(distance);
        // The marker before the first line only shows while it is the active entry.
        if synced && first + i == 0 && distance < 0.0 {
            a *= (1.0 + distance).max(0.0);
        }
        if a <= 0.0 {
            continue;
        }
        let pos = Pos2::new(x, slot + top - here);
        paint_edge_faded(painter, pos, &galley, with_alpha(color, a), 0.0, rect, base);
    }
}

/// Synced lyrics with the active line's top at the slot, brightest, and the three after it
/// fading out below. On a new line the stack slides up, the outgoing line fading as it leaves
/// and the lines smearing while they move. Lines dissolve where they cross the edges of `rect`.
fn paint_stacked(ui: &egui::Ui, painter: &Painter, rect: Rect, lines: &Lines, id: Id) {
    let Lines {
        entries,
        active,
        slot,
        base,
        halign,
        color,
        ..
    } = *lines;
    let now = ui.ctx().input(|i| i.time);
    let scroll = scroll_to(ui.ctx(), id, active as f32, now, STACK_SCROLL);
    let position = scroll.at(now, STACK_SCROLL);
    let smear = (scroll.speed(now, STACK_SCROLL).abs() * SMEAR).min(MAX_SMEAR) * base;
    let x = aligned_x(rect, halign);

    let first = (position.floor() as isize - 1).max(0) as usize;
    let last = (position.floor().max(0.0) as usize + STACK_ALPHA.len()).min(entries.len() - 1);
    let gap = base * 0.5;
    let mut y = 0.0;
    let mut laid_out = Vec::with_capacity(last + 1 - first);
    for (i, text) in entries.iter().enumerate().take(last + 1).skip(first) {
        let distance = i as f32 - position;
        let scale = trio_scale(distance);
        let galley = lines.lay_out(painter, text, rect.width(), SIDE_SCALE, scale);
        let height = galley.size().y;
        laid_out.push((distance, y, galley));
        y += height + gap;
    }
    let top_of = |i: usize| laid_out.get(i.checked_sub(first)?).map(|(_, top, _)| *top);
    let below = position.floor().max(0.0) as usize;
    let here = match (top_of(below), top_of(below + 1)) {
        (Some(a), Some(b)) => lerp(a, b, position - below as f32),
        (Some(a), None) => a,
        _ => 0.0,
    };

    // Lines leave upwards past the slot and dissolve where they cross the area's edges.
    let clip = Rect::from_x_y_ranges(
        painter.clip_rect().x_range(),
        (slot - base * 3.0).max(rect.top())..=rect.bottom(),
    );
    let painter = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
    for (distance, top, galley) in laid_out {
        let a = stack_alpha(distance);
        if a > 0.0 {
            let pos = Pos2::new(x, slot + top - here);
            paint_edge_faded(
                &painter,
                pos,
                &galley,
                with_alpha(color, a),
                smear,
                rect,
                base,
            );
        }
    }
}

/// Synced lyrics as in Apple Music: the whole list scrolls so the active line's top sits at
/// the slot, the active line larger and brightest, the others smaller and dimmer the further
/// they are from it. Each line grows into or out of the active style as it changes. Lines
/// dissolve where they cross the edges of `rect`; state is kept under `id`.
fn paint_scrolling(ui: &egui::Ui, painter: &Painter, rect: Rect, lines: &Lines, id: Id) {
    let Lines {
        entries,
        active,
        slot,
        base,
        halign,
        color,
        ..
    } = *lines;
    let ctx = ui.ctx();
    let x = aligned_x(rect, halign);
    let gap = base * 0.6;
    let mut y = 0.0;
    let mut active_top = 0.0;
    let mut laid_out = Vec::with_capacity(entries.len());
    for (i, text) in entries.iter().enumerate() {
        let target = if i == active { 1.0 } else { 0.0 };
        let emphasis = ease(ctx.animate_value_with_time(id.with(i), target, LINE_EMPHASIS));
        let scale = lerp(INACTIVE_SCALE, 1.0, emphasis);
        let galley = lines.lay_out(painter, text, rect.width(), INACTIVE_SCALE, scale);
        if i == active {
            active_top = y;
        }
        let height = galley.size().y;
        laid_out.push((y, emphasis, galley));
        y += height + gap;
    }
    let offset = smooth_value(ctx, id.with("scroll"), active_top, SCROLL_RATE);

    for (i, (top, emphasis, galley)) in laid_out.into_iter().enumerate() {
        let pos = Pos2::new(x, slot + top - offset);
        if pos.y > rect.bottom() || pos.y + galley.size().y < rect.top() {
            continue;
        }
        let distance = i as isize - active as isize;
        // The Classic layout's steps, which keep upcoming lines brighter than past ones.
        let a = lerp(lyrics_column::line_alpha(distance), 1.0, emphasis);
        paint_edge_faded(painter, pos, &galley, with_alpha(color, a), 0.0, rect, base);
    }
}

/// Paints `galley` at `pos` in `color`, smeared vertically by `smear`, with the glyphs fading to
/// transparent over `length` towards the top and bottom of `area`, so rows crossing an edge
/// dissolve rather than end in a hard cut. Nothing is drawn beyond the edges. The fades are
/// thin pixel-aligned strips, each a clipped copy of the galley at its own opacity.
fn paint_edge_faded(
    painter: &Painter,
    pos: Pos2,
    galley: &Arc<Galley>,
    color: Color32,
    smear: f32,
    area: Rect,
    length: f32,
) {
    let (top, bottom) = (pos.y - smear / 2.0, pos.y + galley.size().y + smear / 2.0);
    let length = length.min(area.height() / 2.0).max(0.0);
    let ppp = painter.pixels_per_point();
    let snap = |y: f32| (y * ppp).round() / ppp;
    let x_range = painter.clip_rect().x_range();
    let paint_band = |from: f32, to: f32, a: f32| {
        let (from, to) = (snap(from), snap(to));
        if to <= from || to <= top || from >= bottom || a <= 0.0 {
            return;
        }
        let clip = Rect::from_x_y_ranges(x_range, from..=to).intersect(painter.clip_rect());
        let band = painter.with_clip_rect(clip);
        paint_smeared_galley(&band, pos, galley, with_alpha(color, a), smear);
    };

    let (inner_top, inner_bottom) = (area.top() + length, area.bottom() - length);
    paint_band(inner_top, inner_bottom, 1.0);
    // Two physical pixels per strip.
    let strips = ((length * ppp / 2.0).ceil() as usize).max(1);
    let step = length / strips as f32;
    for k in 0..strips {
        let t = (k as f32 + 0.5) / strips as f32;
        let a = t * t * (3.0 - 2.0 * t);
        let offset = k as f32 * step;
        paint_band(area.top() + offset, area.top() + offset + step, a);
        paint_band(inner_bottom + offset, inner_bottom + offset + step, 1.0 - a);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::widgets::tests::sizes_between;
    use encore::lyrics::LyricLine;

    fn synced(spec: &[(u64, &str)]) -> Lyrics {
        Lyrics::Synced(
            spec.iter()
                .map(|&(secs, text)| LyricLine {
                    time: Duration::from_secs(secs),
                    text: text.to_owned(),
                })
                .collect(),
        )
    }

    #[test]
    fn synced_entries_start_with_a_gap_marker() {
        let lyrics = synced(&[(10, "One"), (20, "  "), (30, "Three")]);
        let (entries, active) = lyric_entries(&lyrics, Duration::from_secs(5), 0.0);
        assert_eq!(entries, [GAP_TEXT, "One", GAP_TEXT, "Three"]);
        assert_eq!(active, 0);
        let at = |s| lyric_entries(&lyrics, Duration::from_secs(s), 0.0).1;
        assert_eq!(at(10), 1);
        assert_eq!(at(25), 2);
        assert_eq!(at(99), 3);
    }

    #[test]
    fn plain_entries_follow_progress() {
        let lyrics = Lyrics::Plain(vec!["a".into(), "".into(), "b".into(), "c".into()]);
        let at = |p| lyric_entries(&lyrics, Duration::ZERO, p);
        assert_eq!(at(0.0).0, ["a", "b", "c"]);
        assert_eq!(at(0.0).1, 0);
        assert_eq!(at(0.5).1, 1);
        assert_eq!(at(1.0).1, 2);
        assert_eq!(
            lyric_entries(&Lyrics::Plain(vec![]), Duration::ZERO, 0.5).1,
            0
        );
    }

    #[test]
    fn four_lines_are_visible() {
        assert_eq!(trio_alpha(0.0), 1.0);
        assert!((trio_alpha(-1.0) - PREVIOUS_ALPHA).abs() < 1e-6);
        assert!((trio_alpha(1.0) - NEXT_ALPHA).abs() < 1e-6);
        assert!(trio_alpha(1.0) > trio_alpha(-1.0));
        assert!((trio_alpha(2.0) - AFTER_NEXT_ALPHA).abs() < 1e-6);
        assert!(trio_alpha(2.0) < trio_alpha(-1.0));
        assert_eq!(trio_alpha(3.0), 0.0);
        assert_eq!(trio_alpha(-2.0), 0.0);
        assert_eq!(trio_alpha(-2.5), 0.0);
        assert!(trio_alpha(1.5) > AFTER_NEXT_ALPHA && trio_alpha(1.5) < NEXT_ALPHA);
        assert!(trio_alpha(2.5) > 0.0 && trio_alpha(2.5) < AFTER_NEXT_ALPHA);
        assert_eq!(trio_scale(0.0), 1.0);
        assert_eq!(trio_scale(-3.0), SIDE_SCALE);
        assert!(trio_scale(0.5) > SIDE_SCALE && trio_scale(0.5) < 1.0);
    }

    #[test]
    fn scroll_eases_to_the_target() {
        let s = Scroll {
            from: 2.0,
            to: 2.0,
            since: 0.0,
        }
        .retarget(3.0, 10.0, LYRICS_SCROLL);
        let at = |t| s.at(t, LYRICS_SCROLL);
        assert_eq!(at(10.0), 2.0);
        assert!((at(10.0 + LYRICS_SCROLL / 2.0) - 2.5).abs() < 1e-4);
        assert_eq!(at(10.0 + LYRICS_SCROLL), 3.0);
        assert_eq!(at(100.0), 3.0);
        // Moving fastest midway, still once settled.
        assert!(s.speed(10.0 + LYRICS_SCROLL / 2.0, LYRICS_SCROLL) > 1.0);
        assert_eq!(s.speed(100.0, LYRICS_SCROLL), 0.0);
        // Retargeting midway continues from the current position.
        let mid = s.retarget(4.0, 10.0 + LYRICS_SCROLL / 2.0, LYRICS_SCROLL);
        assert!((mid.from - 2.5).abs() < 1e-4);
        // Long jumps only animate the last line.
        let jump = s.retarget(20.0, 50.0, LYRICS_SCROLL);
        assert_eq!(jump.from, 19.0);
        let back = s.retarget(0.0, 50.0, LYRICS_SCROLL);
        assert_eq!(back.from, 1.0);
        assert_eq!(s.retarget(3.0, 50.0, LYRICS_SCROLL), s);
    }

    #[test]
    fn stacked_lines_fade_downwards_and_leave_upwards() {
        assert_eq!(stack_alpha(0.0), 1.0);
        assert!((stack_alpha(1.0) - 0.55).abs() < 1e-6);
        assert!((stack_alpha(2.0) - 0.35).abs() < 1e-6);
        assert!((stack_alpha(3.0) - 0.15).abs() < 1e-6);
        assert_eq!(stack_alpha(4.0), 0.0);
        assert_eq!(stack_alpha(9.0), 0.0);
        // The outgoing line is gone by the time it has moved up a line.
        assert!(stack_alpha(-0.5) > 0.0 && stack_alpha(-0.5) < 0.5);
        assert_eq!(stack_alpha(-1.0), 0.0);
        assert!(stack_alpha(1.5) < stack_alpha(1.0) && stack_alpha(1.5) > stack_alpha(2.0));
    }

    #[test]
    fn exports_lay_out_every_size_of_a_growing_line() {
        const BASE: f32 = 40.0;
        let area = Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(1280.0, 720.0));
        for flow in [
            LyricsFlow::Stacked,
            LyricsFlow::Scrolling,
            LyricsFlow::Classic,
        ] {
            let count = |capture| {
                sizes_between(capture, flow, BASE, |ui, view| {
                    paint_lyrics(ui, ui.painter(), area, 200.0, BASE, view, Color32::WHITE);
                })
            };
            let [exact, scaled] = count(true);
            assert!(exact > 0 && scaled == 0, "{flow:?}: {exact}, {scaled}");
            let [exact, scaled] = count(false);
            assert!(exact == 0 && scaled > 0, "{flow:?}: {exact}, {scaled}");
        }
    }

    #[test]
    fn text_alignment_follows_the_setting() {
        assert_eq!(lyrics_halign(LyricsAlign::Left), Align::Min);
        assert_eq!(lyrics_halign(LyricsAlign::Center), Align::Center);
        assert_eq!(lyrics_halign(LyricsAlign::RightColumnLeftText), Align::Min);
        assert_eq!(lyrics_halign(LyricsAlign::Right), Align::Max);
    }
}
