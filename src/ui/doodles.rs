//! Small drawings that move, as if drawn by hand frame by frame, for the parts of the Handwritten
//! page that would be empty. Each is a function that paints itself for its own time and an entry
//! in [`DOODLES`]. The same time gives the same shapes, so they follow the playback position like
//! the writing.

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use egui::emath::Rot2;
use egui::{Color32, Id, Mesh, Painter, Pos2, Rect, Shape, TextureHandle, Vec2};

use super::classic::square_uv;
use super::handwritten::{add_grid, keep_writing, mark_colour, noise, page_colour, ramp, INK};
use super::scheme::mix;
use super::widgets::lerp;
use super::{with_alpha, View};
use crate::player::SongInfo;

/// Shorter side of the window whose points are the units drawings are made in.
const CANVAS: f32 = 1080.0;
/// Smallest and largest scale of a drawing in such a window.
const MIN_SCALE: f32 = 0.35;
const MAX_SCALE: f32 = 1.25;

/// Seconds into the song when the first drawing appears, how long before the first line is
/// written the one there is gone, how long it takes to fade out, and the shortest time a drawing
/// is worth showing for.
const APPEARS: f64 = 0.4;
const CLEAR: f64 = 0.3;
const FADE_OUT: f64 = 0.9;
const MIN_STAY: f64 = 5.0;
/// Seconds between the drawing before the first line and those in place of notes, how long each
/// of these has with its fades, the shortest time that is left to the last one, and how long
/// they take to fade out.
const PAUSE: f64 = 2.0;
const TURN: f64 = 40.0;
const MIN_LAST: f64 = 15.0;
const TURN_FADE_OUT: f64 = 1.2;
/// Seconds in which a drawing in place of notes has mostly drawn itself. After them it asks for
/// no frames until it fades out.
const DRAWS_ITSELF: f64 = 1.0;
/// Opacity of the drawings in place of notes, each as a whole.
const QUIET: f32 = 0.55;
/// Seconds to appear without motion, and the moment a drawing stands still at.
const STILL_FADE: f64 = 0.6;
const STILL: (f32, f32) = (6.0, 0.5);
/// Seconds by the clock for a drawing to come and go where the position is not the reason.
const COMES: f32 = 0.6;
const GOES: f32 = 0.35;
/// By how many seconds the start and the end of a stay may differ, each less than this, for it to
/// count as the same one.
const SAME_STAY: f64 = 1.0;

/// How often a second the lines tremble, and how far a point moves.
const TREMBLES: f32 = 6.0;
const TREMBLE: f32 = 1.5;
/// Opacity of a filled shape relative to its outline.
const FILL_ALPHA: f32 = 0.9;
/// How far a line reaches at most towards the inside of a bend, relative to its radius.
const INSIDE: f32 = 0.6;
/// The same towards another part of the line, relative to half the way there.
const BETWEEN: f32 = 0.95;
/// How far a point trembles at most in a tight bend, relative to its radius.
const STEADY: f32 = 0.2;
/// The same relative to the square of the distance to the next point, which keeps the waves of the
/// line wider than the line.
const RAGGED: f32 = 0.03;
/// Opacity below which nothing would be seen.
const FAINTEST: f32 = 0.01;
/// Parts of a curve from one point of a path to the next, at least, and how long one is and how
/// far it turns at most.
const CURVE_STEPS: usize = 6;
const STEP_LENGTH: f32 = 6.0;
const STEP_TURN: f32 = 0.27;
/// Parts of a line's round end.
const CAP_STEPS: u32 = 8;
/// How far from a sharp corner of a closed curve its rounding begins.
const CORNER: f32 = 10.0;

/// A drawing. Lengths are in points of a window with a shorter side of [`CANVAS`].
struct Doodle {
    /// Holds everything the drawing paints, however long it stays.
    bounds: Rect,
    /// Paints it for the seconds since it appeared, which pace what turns and trembles, and the
    /// share of its stay that has passed, which paces what travels across it.
    paint: fn(&Pen, f32, f32, &Colours),
}

static DOODLES: &[Doodle] = &[
    Doodle {
        bounds: Rect::from_min_max(Pos2::new(200.0, 245.0), Pos2::new(860.0, 840.0)),
        paint: record_player,
    },
    Doodle {
        bounds: Rect::from_min_max(Pos2::new(75.0, 230.0), Pos2::new(945.0, 850.0)),
        paint: album_balloon,
    },
    Doodle {
        bounds: Rect::from_min_max(Pos2::new(51.0, 220.0), Pos2::new(935.0, 890.0)),
        paint: sky_whale,
    },
];

/// What drawings are made of: the colours of the writing, the highlighter and the page, and the
/// song's cover once it has loaded.
struct Colours<'a> {
    ink: Color32,
    mark: Color32,
    page: Color32,
    cover: Option<&'a TextureHandle>,
}

/// How many drawings there are.
#[cfg(test)]
pub(super) fn count() -> usize {
    DOODLES.len()
}

/// The number of the drawing that belongs to a song.
pub(super) fn of_song(song: &SongInfo) -> usize {
    choose(song, DOODLES.len())
}

/// One of `count` for a song, always the same one.
fn choose(song: &SongInfo, count: usize) -> usize {
    (song_key(song) % count as u64) as usize
}

fn song_key(song: &SongInfo) -> u64 {
    let mut hasher = DefaultHasher::new();
    (&song.file, &song.artist, &song.title).hash(&mut hasher);
    hasher.finish()
}

/// What a drawing stands in for, which decides its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Place {
    /// The lyrics before their first line, on the left.
    Lyrics,
    /// Notes that Genius does not have, on the right.
    Notes,
}

/// When a drawing is on the page, in seconds into the song.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stay {
    pub place: Place,
    /// Its number in the list.
    doodle: usize,
    from: f64,
    until: f64,
}

impl Stay {
    /// The stay of a drawing before the first line, which is written from `first` on. None when
    /// that leaves too little time.
    pub fn before(first: f64, doodle: usize) -> Option<Self> {
        let until = first - CLEAR;
        (until - APPEARS >= MIN_STAY).then_some(Self {
            place: Place::Lyrics,
            doodle,
            from: APPEARS,
            until,
        })
    }

    fn contains(self, now: f64) -> bool {
        (self.from..self.until).contains(&now)
    }

    /// Whether this is the same drawing in the same place at about the same time.
    fn is_like(self, other: Self) -> bool {
        // Infinite ends are equal and have no difference.
        let near = |a: f64, b: f64| a == b || (a - b).abs() < SAME_STAY;
        (self.place, self.doodle) == (other.place, other.doodle)
            && near(self.from, other.from)
            && near(self.until, other.until)
    }

    fn fade_out(self) -> f64 {
        match self.place {
            Place::Lyrics => FADE_OUT,
            Place::Notes => TURN_FADE_OUT,
        }
    }

    /// The seconds and the share of the stay that have passed at `now`, and the drawing's opacity.
    /// It draws itself as it appears; without `motion` it fades in as it stands.
    fn at(self, now: f64, motion: bool) -> Option<((f32, f32), f32)> {
        if !self.contains(now) {
            return None;
        }
        let left = 1.0 - ramp(now, self.until - self.fade_out(), self.fade_out());
        if !motion {
            return Some((STILL, left * ramp(now, self.from, STILL_FADE)));
        }
        let seconds = now - self.from;
        let share = seconds / (self.until - self.from);
        Some(((seconds as f32, share as f32), left))
    }

    /// Whether the next frame is due at once at `now`. The app draws often enough while playing
    /// for a drawing beside the lyrics, but for its start and its end, and for one that stands
    /// still without `motion`, but for its fades.
    fn is_urgent(self, now: f64, motion: bool) -> bool {
        let appears = if motion { DRAWS_ITSELF } else { STILL_FADE };
        (motion && self.place == Place::Lyrics)
            || now < self.from + appears
            || now >= self.until - self.fade_out()
    }
}

/// The drawings in place of notes, which take turns in the order of the list.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Turns {
    /// The number of the first drawing.
    doodle: usize,
    from: f64,
    /// Infinite in a song of unknown duration.
    until: f64,
    /// The number of the last turn, counted from 0. It is the one that may be longer or shorter.
    last: f64,
}

impl Turns {
    /// The turns from `from` on in a song of this `duration`. Without `motion` the first one
    /// takes all the time.
    fn new(doodle: usize, from: f64, duration: Option<f64>, motion: bool) -> Option<Self> {
        let until = duration.filter(|d| *d > 0.0).unwrap_or(f64::INFINITY);
        let turns = (until - from) / TURN;
        let last = if !motion {
            0.0
        } else if turns.fract() * TURN < MIN_LAST {
            (turns.floor() - 1.0).max(0.0)
        } else {
            turns.floor()
        };
        (until - from >= MIN_STAY).then_some(Self {
            doodle,
            from,
            until,
            last,
        })
    }

    /// The turn at `now`.
    fn at(self, now: f64) -> Option<Stay> {
        let turn = ((now - self.from) / TURN).floor().clamp(0.0, self.last);
        let from = self.from + turn * TURN;
        let stay = Stay {
            place: Place::Notes,
            doodle: (self.doodle + turn as usize) % DOODLES.len(),
            from,
            until: if turn == self.last {
                self.until
            } else {
                from + TURN
            },
        };
        stay.contains(now).then_some(stay)
    }
}

/// All drawings a song has on the page: the one before its first line, and those in place of
/// notes, which begin after it. So there are never two at once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Plan {
    before: Option<Stay>,
    turns: Option<Turns>,
}

impl Plan {
    /// The drawings of `song` when its first line is written from `first` on, if it has synced
    /// lyrics on the page. `in_place_of_notes` is set where there are none and could be.
    pub fn new(song: &SongInfo, first: Option<f64>, in_place_of_notes: bool, motion: bool) -> Self {
        let own = of_song(song);
        let before = first.and_then(|first| Stay::before(first, own));
        let turns = in_place_of_notes.then(|| {
            let from = before.map_or(APPEARS, |stay| stay.until + PAUSE);
            let duration = song.duration.map(|d| d.as_secs_f64());
            Turns::new((own + 1) % DOODLES.len(), from, duration, motion)
        });
        Self {
            before,
            turns: turns.flatten(),
        }
    }

    /// The drawing on the page at `now`.
    fn at(self, now: f64) -> Option<Stay> {
        let before = self.before.filter(|stay| stay.contains(now));
        before.or_else(|| self.turns?.at(now))
    }

    /// Whether one of its drawings is like `stay`. [`SAME_STAY`] seconds after the start of `stay`
    /// such a one has begun, and has not ended either, as every stay is longer than that.
    fn has(self, stay: Stay) -> bool {
        let same = self.at(stay.from + SAME_STAY);
        same.is_some_and(|same| same.is_like(stay))
    }
}

/// The drawings of the song on the page, and how far they have faded in by the clock.
#[derive(Clone, Copy)]
struct Showing {
    song: u64,
    plan: Plan,
    /// From 0 to 1.
    level: f32,
    /// Whether it was coming or staying in the last frame, rather than going, and the time then.
    stays: bool,
    time: f64,
}

/// The stay to show at `now` seconds into the song, and its opacity, when `wanted` are the
/// drawings that belong on the page. `id` stands for the page. When those change so that another
/// one is due, or none, the one on the page fades out by the clock before another one fades in,
/// wherever that is. One whose times move a little stays as it is and takes over the new ones. A
/// song's drawing never fades into another song.
pub(super) fn showing(
    ctx: &egui::Context,
    id: Id,
    song: &SongInfo,
    wanted: Plan,
    now: f64,
) -> Option<(Stay, f32)> {
    let (time, song) = (ctx.input(|i| i.time), song_key(song));
    let before = ctx.data(|d| d.get_temp::<Showing>(id));
    let mut showing = before.filter(|s| s.song == song).unwrap_or(Showing {
        song,
        plan: wanted,
        level: 1.0,
        stays: true,
        time,
    });
    let (old, new) = (showing.plan.at(now), wanted.at(now));
    // Around the start or the end of a stay that has moved, only one of the two may show it.
    let stays =
        old.is_none_or(|old| wanted.has(old)) && new.is_none_or(|new| showing.plan.has(new));
    // The frame before a change may be long ago.
    if stays == showing.stays {
        let step = (time - showing.time).max(0.0) as f32;
        showing.level += if stays { step / COMES } else { -step / GOES };
        showing.level = showing.level.clamp(0.0, 1.0);
    }
    showing.stays = stays;
    showing.time = time;
    if stays {
        // Other times to come make no difference to the one on the page.
        showing.plan = wanted;
    } else if showing.level == 0.0 || old.is_none() {
        showing.plan = wanted;
        showing.stays = true;
        // One that is still to appear does so by itself.
        showing.level = if new.is_some() { 0.0 } else { 1.0 };
    }
    ctx.data_mut(|d| d.insert_temp(id, showing));
    let stay = showing.plan.at(now)?;
    if showing.level < 1.0 || !showing.stays {
        ctx.request_repaint();
    }
    Some((stay, smooth(showing.level)))
}

/// Name of the slot with the [`Shapes`] of the last drawing.
const KEPT_SHAPES: &str = "handwritten-drawing-shapes";

/// Paints the drawing of a stay for the playback position in the middle of `area`, at opacity
/// `alpha`. `unit` is the window's shorter side. It is left out where there is no room for it.
pub(super) fn paint(painter: &Painter, area: Rect, unit: f32, view: &View, stay: Stay, alpha: f32) {
    // Only the shapes this drawing uses go back, so those of another one are dropped.
    let slot = Id::unique(KEPT_SHAPES);
    let taken = painter.ctx().data_mut(|d| d.remove_temp(slot));
    let shapes = Shapes::after(taken.unwrap_or_default());
    let doodle = &DOODLES[stay.doodle];
    let now = view.player.elapsed().as_secs_f64();
    let Some(((seconds, share), shown)) = stay.at(now, view.motion) else {
        return;
    };
    let Some(scale) = fit(doodle.bounds.size(), area.size(), unit) else {
        return;
    };
    if stay.is_urgent(now, view.motion) {
        keep_writing(painter, view);
    }
    let page = page_colour(view);
    let pen = Pen {
        painter,
        shapes: &shapes,
        origin: area.center() - doodle.bounds.center().to_vec2() * scale,
        turn: Rot2::IDENTITY,
        scale,
        alpha: alpha * shown,
        page,
        strength: match stay.place {
            Place::Lyrics => 1.0,
            Place::Notes => QUIET,
        },
        frame: (seconds * TREMBLES).floor() as u32,
    };
    let colours = Colours {
        ink: INK,
        mark: mark_colour(view),
        page,
        cover: cover(view),
    };
    (doodle.paint)(&pen, seconds, share, &colours);
    let used = shapes.used.into_inner();
    if !used.is_empty() {
        painter.ctx().data_mut(|d| d.insert_temp(slot, used));
    }
}

/// The cover of the song on the page. Until it has loaded, the current art is that of the song
/// before.
fn cover<'a>(view: &View<'a>) -> Option<&'a TextureHandle> {
    let song = view.player.current.as_ref()?;
    let art = view.art.current.filter(|art| art.song_file == song.file)?;
    Some(&art.cover)
}

/// The scale at which a drawing of this `size` fits into `area`, if it is large enough there.
fn fit(size: Vec2, area: Vec2, unit: f32) -> Option<f32> {
    let window = unit / CANVAS;
    let scale = (area / size).min_elem().min(window * MAX_SCALE);
    (scale >= window * MIN_SCALE).then_some(scale)
}

/// Eases from 0 to 1.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A curve through points, or rather close by them: it touches the middle between each two.
struct Path {
    points: Vec<Vec2>,
    closed: bool,
}

impl Path {
    fn curve(points: Vec<Vec2>) -> Self {
        Self {
            points,
            closed: false,
        }
    }

    /// Straight lines from corner to corner, which come out a little rounded.
    fn straight(corners: &[Vec2]) -> Self {
        const PARTS: usize = 6;
        let mut points = Vec::with_capacity(corners.len() * PARTS);
        for pair in corners.windows(2) {
            let part = |k| pair[0] + (pair[1] - pair[0]) * (k as f32 / PARTS as f32);
            points.extend((0..PARTS).map(part));
        }
        points.extend(corners.last());
        Self::curve(points)
    }

    /// Straight lines from corner to corner and back to the first.
    fn polygon(corners: &[Vec2]) -> Self {
        let around: Vec<_> = corners.iter().chain(&corners[..1]).copied().collect();
        let mut path = Self::straight(&around);
        path.points.pop();
        path.closed = true;
        path
    }

    /// A closed curve through points with a corner at the first of them.
    fn cornered(mut points: Vec<Vec2>) -> Self {
        let (corner, next, last) = (points[0], points[1], points[points.len() - 1]);
        let beside = |to: Vec2| corner + (to - corner).normalized() * CORNER;
        points.insert(1, beside(next));
        points.push(beside(last));
        Self {
            points,
            closed: true,
        }
    }

    /// Part of a circle, by the angles in radians from its rightmost point down.
    fn arc(centre: Vec2, radius: f32, from: f32, to: f32) -> Self {
        let parts = arc_parts(radius);
        let point = |i| {
            let angle = lerp(from, to, i as f32 / parts as f32);
            centre + Vec2::angled(angle) * radius
        };
        Self::curve((0..=parts).map(point).collect())
    }

    /// An ellipse with these radii.
    fn ellipse(centre: Vec2, radii: Vec2) -> Self {
        let parts = arc_parts(radii.max_elem());
        let point = |i| centre + Vec2::angled(TAU * i as f32 / parts as f32) * radii;
        Self {
            points: (0..parts).map(point).collect(),
            closed: true,
        }
    }

    fn circle(centre: Vec2, radius: f32) -> Self {
        Self::ellipse(centre, Vec2::splat(radius))
    }

    /// Follows the curve, trembling as `seed` and the `frame` have it. The points move across the
    /// curve only, so that it never runs back over itself. A closed one ends where it starts.
    fn trace(&self, seed: u32, frame: u32) -> Vec<Spot> {
        let (points, n) = (&self.points, self.points.len());
        if n < 2 {
            return Vec::new();
        }
        let seed = seed
            .wrapping_mul(0x9E37_79B9)
            .wrapping_add(frame.wrapping_mul(0x6C8E_9CF5));
        // How far the point may move: less next to a near one, where the line would be ragged,
        // and in a bend so tight that the curve would cross itself.
        let tremble = |i: usize| {
            let [before, at, after] = [i + n - 1, i, i + 1].map(|i| points[i % n]);
            if !self.closed && (i == 0 || i == n - 1) {
                let next = if i == 0 { after } else { before };
                return TREMBLE.min((next - at).length_sq() * RAGGED);
            }
            // The curve turns from one direction to the other and is tightest where it is slowest.
            let (from, to) = (at - before, after - at);
            let turn = to - from;
            let slowest = (-from.dot(turn) / turn.length_sq().max(f32::EPSILON)).clamp(0.0, 1.0);
            let bend = (from.x * to.y - from.y * to.x).abs().max(f32::EPSILON);
            let radius = (from + turn * slowest).length().powi(3) / bend;
            let near = from.length_sq().min(to.length_sq());
            TREMBLE.min(radius * STEADY).min(near * RAGGED)
        };
        // Each point with its distance from the still curve.
        let point = |i: usize| {
            let i = i % n;
            (points[i], tremble(i) * noise(seed, i as i32))
        };
        let between = |i: usize| {
            let (a, b) = (point(i), point(i + 1));
            ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
        };
        let mut pieces = Vec::with_capacity(n);
        if self.closed {
            pieces.extend((0..n).map(|i| [between(i + n - 1), point(i), between(i)]));
        } else {
            let mut from = point(0);
            for i in 1..n - 1 {
                pieces.push([from, point(i), between(i)]);
                from = between(i);
            }
            let to = point(n - 1);
            let middle = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
            pieces.push([from, middle, to]);
        }

        let mut spots: Vec<Spot> = Vec::with_capacity(pieces.len() * CURVE_STEPS + 1);
        let last = pieces.len() - 1;
        for (i, [a, c, b]) in pieces.into_iter().enumerate() {
            let (from, to) = (c.0 - a.0, b.0 - c.0);
            let turn = (from.x * to.y - from.y * to.x).atan2(from.dot(to));
            let length = from.length() + to.length();
            let steps = (length / STEP_LENGTH).max(turn.abs() / STEP_TURN).ceil() as usize;
            let steps = steps.max(CURVE_STEPS);
            for k in 0..steps + usize::from(i == last) {
                let t = k as f32 / steps as f32;
                let (u, v, w) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
                let along = (from * (1.0 - t) + to * t).normalized();
                if along == Vec2::ZERO {
                    continue;
                }
                let aside = a.1 * u + c.1 * v + b.1 * w;
                let at = a.0 * u + c.0 * v + b.0 * w + along.rot90() * aside;
                let way = spots.last().map_or(0.0, |s| s.way + (at - s.at).length());
                spots.push(Spot { at, along, way });
            }
        }
        spots
    }

    /// The first `drawn` of a line along the path, `width` wide with round ends and edges `soft`
    /// to each side. No part of it lies over another.
    fn stroked(&self, seed: u32, frame: u32, width: f32, drawn: f32, soft: f32) -> Geometry {
        let mut spots = self.trace(seed, frame);
        let whole = spots.last().map_or(0.0, |s| s.way);
        cut(&mut spots, whole * drawn);
        if spots.len() < 2 {
            return Geometry::default();
        }
        let half = width / 2.0;
        let (inner, outer) = ((half - soft).max(0.0), half.max(soft) + soft);
        let mut corners = Vec::with_capacity(4 * (spots.len() + CAP_STEPS as usize + 1));
        for (spot, [left, right]) in spots.iter().zip(room_beside(&spots, outer)) {
            let beside = |aside: f32| spot.at + spot.along.rot90() * aside;
            corners.extend([
                (beside(-outer.min(left)), false),
                (beside(-inner.min(left)), true),
                (beside(inner.min(right)), true),
                (beside(outer.min(right)), false),
            ]);
        }
        let mut triangles = Mesh::default();
        add_grid(&mut triangles, 0, spots.len() as u32 - 1, 3);

        // The ends of a line that closes grow flat as they meet.
        let reach = match self.closed {
            true => whole * (1.0 - drawn.min(1.0)) / 2.0,
            false => f32::INFINITY,
        };
        if reach > 0.0 {
            let (first, last) = (spots[0], spots[spots.len() - 1]);
            for (at, out) in [(first.at, -first.along), (last.at, last.along)] {
                let base = corners.len() as u32;
                corners.extend(cap(at, out, [inner, outer], reach));
                add_grid(&mut triangles, base, CAP_STEPS, 1);
                for i in 1..CAP_STEPS {
                    triangles.add_triangle(base, base + 2 * i, base + 2 * i + 2);
                }
            }
        }
        Geometry {
            corners,
            indices: triangles.indices,
        }
    }

    /// What fills the path, which must not cross itself, with an edge `soft` to each side. `place`
    /// gives the places on the page. The second value tells whether the triangles depend on them,
    /// as they do where some of the outline is not visible from its middle.
    fn filled(
        &self,
        seed: u32,
        frame: u32,
        soft: f32,
        place: impl Fn(Vec2) -> Pos2,
    ) -> (Geometry, bool) {
        let mut spots = self.trace(seed, frame);
        if self.closed {
            // The start again.
            spots.pop();
        } else if let [first, .., last] = &mut spots[..] {
            // Corners with the straight line that closes it.
            let back = (first.at - last.at).normalized();
            first.along = (first.along + back).normalized();
            last.along = (last.along + back).normalized();
        }
        if spots.len() < 3 {
            return (Geometry::default(), false);
        }
        let count = spots.len();
        let middle = spots.iter().fold(Vec2::ZERO, |sum, s| sum + s.at) / count as f32;
        // Positive when the curve runs around with its left side out.
        let around = |i: usize| {
            let (a, b) = (spots[i].at - middle, spots[(i + 1) % count].at - middle);
            a.x * b.y - a.y * b.x
        };
        let out = (0..count).map(around).sum::<f32>().signum();
        let mut corners = Vec::with_capacity(2 * count + 3);
        for spot in spots.iter().chain(&spots[..1]) {
            let aside = spot.along.rot90() * out * soft;
            corners.extend([(spot.at - aside, true), (spot.at + aside, false)]);
        }
        let mut triangles = Mesh::default();
        add_grid(&mut triangles, 0, count as u32, 1);
        // Whether all of the outline is visible from the middle.
        let is_seen = (0..count).all(|i| around(i) * out > 0.0);
        if is_seen {
            let centre = corners.len() as u32;
            corners.push((middle, true));
            for i in 0..count as u32 {
                triangles.add_triangle(centre, 2 * i, 2 * i + 2);
            }
        } else {
            let inked = corners.iter().step_by(2).take(count);
            let outline: Vec<_> = inked.map(|(at, _)| place(*at)).collect();
            for corners in triangulate(&outline) {
                let [a, b, c] = corners.map(|i| 2 * i as u32);
                triangles.add_triangle(a, b, c);
            }
        }
        let geometry = Geometry {
            corners,
            indices: triangles.indices,
        };
        (geometry, !is_seen)
    }
}

/// The corners of the round end of a line that ends at `at` in the direction `out`, reaching no
/// further than `reach`.
fn cap(
    at: Vec2,
    out: Vec2,
    [inner, outer]: [f32; 2],
    reach: f32,
) -> impl Iterator<Item = (Vec2, bool)> {
    (0..=CAP_STEPS).flat_map(move |i| {
        let round = Vec2::angled(PI * i as f32 / CAP_STEPS as f32);
        [(inner, true), (outer, false)].map(|(radius, is_inked)| {
            let aside = out.rot90() * round.x * radius;
            let ahead = out * round.y * radius.min(reach);
            (at + aside + ahead, is_inked)
        })
    })
}

/// Parts a circle or a piece of one is drawn in.
fn arc_parts(radius: f32) -> usize {
    ((radius / 6.0).ceil() as usize).max(10)
}

/// A place on a curve.
#[derive(Clone, Copy, Debug)]
struct Spot {
    at: Vec2,
    /// The direction there.
    along: Vec2,
    /// Its distance from the start.
    way: f32,
}

/// The first part of a curve, `end` long.
fn cut(spots: &mut Vec<Spot>, end: f32) {
    let next = spots.partition_point(|s| s.way < end);
    if next == 0 || next >= spots.len() {
        return;
    }
    let (a, b) = (spots[next - 1], spots[next]);
    let t = (end - a.way) / (b.way - a.way).max(f32::EPSILON);
    spots.truncate(next);
    spots.push(Spot {
        at: a.at + (b.at - a.at) * t,
        along: (a.along + (b.along - a.along) * t).normalized(),
        way: end,
    });
}

/// How a line is drawn.
#[derive(Clone, Copy)]
struct Line {
    width: f32,
    colour: Color32,
    alpha: f32,
    /// Share of it drawn so far.
    drawn: f32,
    /// Decides how it trembles.
    seed: u32,
}

impl Line {
    fn new(width: f32, colour: Color32, seed: u32) -> Self {
        Self {
            width,
            colour,
            alpha: 1.0,
            drawn: 1.0,
            seed,
        }
    }
}

/// The triangles of a line or a filling in units of the drawing, without a place or a colour.
#[derive(Default)]
struct Geometry {
    /// Each with whether it is inked or clear.
    corners: Vec<(Vec2, bool)>,
    indices: Vec<u32>,
}

/// Geometry by a hash of everything it depends on.
type Kept = HashMap<u64, Arc<Geometry>>;

/// The geometry of a drawing. Between two trembles most of it stays the same from one frame to
/// the next, wherever the pen has moved.
#[derive(Default)]
struct Shapes {
    /// What the last frame has left and this one has not used so far.
    before: RefCell<Kept>,
    /// What this frame has used.
    used: RefCell<Kept>,
}

impl Shapes {
    /// Those of a frame after one that used `before`.
    fn after(before: Kept) -> Self {
        Self {
            before: RefCell::new(before),
            used: RefCell::default(),
        }
    }

    fn find(&self, key: u64) -> Option<Arc<Geometry>> {
        if let Some(geometry) = self.used.borrow().get(&key) {
            return Some(Arc::clone(geometry));
        }
        let geometry = self.before.borrow_mut().remove(&key)?;
        Some(self.keep(key, geometry))
    }

    fn keep(&self, key: u64, geometry: Arc<Geometry>) -> Arc<Geometry> {
        let mut used = self.used.borrow_mut();
        used.insert(key, Arc::clone(&geometry));
        geometry
    }
}

/// What a [`Geometry`] is of.
#[derive(Hash)]
enum Part {
    Line,
    Filling,
}

/// Draws at a place, size, lean and opacity. Every shape is a mesh of its own, with edges one
/// pixel soft.
#[derive(Clone, Copy)]
struct Pen<'a> {
    painter: &'a Painter,
    shapes: &'a Shapes,
    origin: Pos2,
    turn: Rot2,
    /// Points a unit of the drawing takes.
    scale: f32,
    alpha: f32,
    /// The page's colour and the share of its own that every shape keeps. The rest is the page's,
    /// so that a drawing is as faint as a whole and no shape shows through another.
    page: Color32,
    strength: f32,
    /// Changes whenever the lines tremble.
    frame: u32,
}

impl Pen<'_> {
    /// A pen for a part of the drawing with its own origin, leaning `angle` radians clockwise.
    fn at(self, origin: Vec2, angle: f32, scale: f32) -> Self {
        Self {
            origin: self.place(origin),
            turn: self.turn * Rot2::from_angle(angle),
            scale: self.scale * scale,
            ..self
        }
    }

    fn faded(self, alpha: f32) -> Self {
        Self {
            alpha: self.alpha * alpha,
            ..self
        }
    }

    /// `colour` as this pen paints it at opacity `alpha`.
    fn tone(&self, colour: Color32, alpha: f32) -> Color32 {
        with_alpha(mix(colour, self.page, self.strength), alpha)
    }

    fn place(&self, at: Vec2) -> Pos2 {
        self.origin + self.turn * (at * self.scale)
    }

    /// Half a pixel in units of the drawing.
    fn half_pixel(&self) -> f32 {
        0.5 / (self.painter.pixels_per_point() * self.scale)
    }

    /// A hash of what every geometry of this `part` along `path` depends on.
    fn key(&self, part: Part, path: &Path, seed: u32) -> DefaultHasher {
        let mut key = DefaultHasher::new();
        (part, path.closed, path.points.len()).hash(&mut key);
        for at in &path.points {
            hash_bits(&mut key, [at.x, at.y]);
        }
        (seed, self.frame).hash(&mut key);
        hash_bits(&mut key, [self.half_pixel()]);
        key
    }

    /// The mesh of a geometry at the pen's place. None where there is nothing to paint.
    fn mesh(&self, geometry: &Geometry, colour: Color32) -> Option<Mesh> {
        if geometry.corners.is_empty() {
            return None;
        }
        let mut mesh = Mesh {
            indices: geometry.indices.clone(),
            ..Mesh::default()
        };
        mesh.reserve_vertices(geometry.corners.len());
        for (at, is_inked) in &geometry.corners {
            let colour = if *is_inked {
                colour
            } else {
                Color32::TRANSPARENT
            };
            mesh.colored_vertex(self.place(*at), colour);
        }
        Some(mesh)
    }

    /// Draws a line along `path` with round ends. No part of it lies over another, so it has one
    /// opacity all along.
    fn line(&self, path: &Path, line: Line) {
        let soft = self.half_pixel();
        // Lines thinner than a pixel are fainter instead.
        let ink = self.alpha * line.alpha * (line.width / 2.0 / soft).min(1.0);
        if line.drawn <= 0.0 || ink < FAINTEST {
            return;
        }
        let mut key = self.key(Part::Line, path, line.seed);
        hash_bits(&mut key, [line.width, line.drawn]);
        let key = key.finish();
        let geometry = self.shapes.find(key).unwrap_or_else(|| {
            let geometry = path.stroked(line.seed, self.frame, line.width, line.drawn, soft);
            self.shapes.keep(key, Arc::new(geometry))
        });
        if let Some(mesh) = self.mesh(&geometry, self.tone(line.colour, ink)) {
            self.painter.add(mesh);
        }
    }

    /// Fills `path`, which must not cross itself, up to the middle of the line drawn along it
    /// with the same `seed`. One that is open is filled up to the straight line between its ends.
    fn fill(&self, path: &Path, colour: Color32, seed: u32) {
        let colour = self.tone(colour, self.alpha * FILL_ALPHA);
        if let Some(mesh) = self.filling(path, colour, seed) {
            self.painter.add(mesh);
        }
    }

    /// Fills a circle with the middle of `picture`, which stays upright however the pen leans.
    fn picture(&self, centre: Vec2, radius: f32, picture: &TextureHandle, seed: u32) {
        let circle = Path::circle(centre, radius);
        if self.strength < 1.0 {
            let page = with_alpha(self.page, self.alpha);
            self.painter
                .extend(self.filling(&circle, page, seed).map(Shape::from));
        }
        let colour = with_alpha(Color32::WHITE, self.alpha * self.strength);
        let Some(mut mesh) = self.filling(&circle, colour, seed) else {
            return;
        };
        mesh.texture_id = picture.id();
        let crop = square_uv(picture.size_vec2());
        // The outline trembles a little past the radius.
        let across = 2.0 * (radius + TREMBLE) * self.scale;
        let around = Rect::from_center_size(self.place(centre), Vec2::splat(across));
        for vertex in &mut mesh.vertices {
            let at = (vertex.pos - around.min) / around.size();
            vertex.uv = crop.clamp(crop.min + at * crop.size());
        }
        self.painter.add(mesh);
    }

    /// The mesh that fills `path` with `colour`.
    fn filling(&self, path: &Path, colour: Color32, seed: u32) -> Option<Mesh> {
        if self.alpha < FAINTEST {
            return None;
        }
        // Whether the triangles depend on the pen's place is known only once they are made, so
        // both keys are tried.
        let key = self.key(Part::Filling, path, seed);
        let mut key_here = key.clone();
        // Its cosine and its sine, which is all a turn consists of.
        let (origin, turn) = (self.origin, self.turn * Vec2::X);
        let place = [origin.x, origin.y, turn.x, turn.y, self.scale];
        hash_bits(&mut key_here, place);
        let (key, key_here) = (key.finish(), key_here.finish());
        let kept = self.shapes.find(key);
        let kept = kept.or_else(|| self.shapes.find(key_here));
        let geometry = kept.unwrap_or_else(|| {
            let soft = self.half_pixel();
            let (geometry, is_of_here) = path.filled(seed, self.frame, soft, |at| self.place(at));
            let key = if is_of_here { key_here } else { key };
            self.shapes.keep(key, Arc::new(geometry))
        });
        self.mesh(&geometry, colour)
    }

    /// Draws the line around a closed `path` over a filling of the same colour.
    fn solid(&self, path: &Path, line: Line) {
        self.fill(path, line.colour, line.seed);
        self.line(path, line);
    }

    /// Draws a music note around the origin: an eighth, or two under a beam when `pair` is set.
    fn note(&self, pair: bool, colour: Color32, seed: u32) {
        let head = |x: f32, y: f32| {
            let head = Path::ellipse(Vec2::ZERO, Vec2::new(17.0, 12.24));
            let pen = self.at(Vec2::new(x, y), -0.35, 1.0);
            pen.solid(&head, Line::new(4.3, colour, seed));
        };
        let line = Line::new(6.0, colour, seed);
        let straight = |corners: &[[f32; 2]]| {
            let corners: Vec<_> = corners.iter().map(|c| Vec2::from(*c)).collect();
            self.line(&Path::straight(&corners), line);
        };
        if pair {
            head(-26.0, 34.0);
            head(34.0, 24.0);
            straight(&[[-10.0, 30.0], [-8.0, -42.0], [50.0, -52.0], [50.0, 20.0]]);
            straight(&[[-8.0, -28.0], [50.0, -38.0]]);
        } else {
            head(0.0, 34.0);
            straight(&[[16.0, 30.0], [17.0, -46.0]]);
            let flag = [[17.0, -46.0], [24.0, -30.0], [42.0, -20.0], [40.0, 2.0]];
            self.line(&Path::curve(flag.map(Vec2::from).into()), line);
        }
    }
}

fn hash_bits<const N: usize>(hasher: &mut impl Hasher, values: [f32; N]) {
    values.map(f32::to_bits).hash(hasher);
}

/// Triangles between the corners of an outline that does not cross itself, which together fill it.
/// Cuts off one corner after another that has no part of the outline within it.
fn triangulate(outline: &[Pos2]) -> Vec<[usize; 3]> {
    // Positive when the way from a over b to c turns clockwise.
    let turn = |[a, b, c]: [usize; 3]| {
        let (ab, ac) = (outline[b] - outline[a], outline[c] - outline[a]);
        ab.x * ac.y - ab.y * ac.x
    };
    let around: f32 = (2..outline.len()).map(|i| turn([0, i - 1, i])).sum();
    let mut left: Vec<usize> = (0..outline.len()).collect();
    let mut triangles = Vec::with_capacity(outline.len());
    while left.len() >= 3 {
        let count = left.len();
        let corner = |i: usize| {
            [
                left[(i + count - 1) % count],
                left[i],
                left[(i + 1) % count],
            ]
        };
        let is_free = |i: &usize| {
            let [a, b, c] = corner(*i);
            let within = |p: usize| {
                let sides = [[a, b, p], [b, c, p], [c, a, p]];
                sides.iter().all(|side| turn(*side) * around >= 0.0)
            };
            let mut others = left.iter().filter(|p| ![a, b, c].contains(*p));
            turn([a, b, c]) * around >= 0.0 && !others.any(|p| within(*p))
        };
        let Some(free) = (0..count).find(is_free) else {
            break;
        };
        triangles.push(corner(free));
        left.remove(free);
    }
    triangles
}

/// How far a line may reach to the left and right of each spot of a curve, at most `reach`,
/// without lying over itself where the curve bends that way or comes near itself again.
fn room_beside(spots: &[Spot], reach: f32) -> Vec<[f32; 2]> {
    let mut room = vec![[reach; 2]; spots.len()];
    for (i, pair) in spots.windows(2).enumerate() {
        let ahead = pair[1].at - pair[0].at;
        let bend = (pair[1].along - pair[0].along).rot90().dot(ahead);
        let radius = ahead.length_sq() / bend.abs().max(f32::EPSILON);
        let side = usize::from(bend < 0.0);
        for room in &mut room[i..i + 2] {
            room[side] = room[side].min(radius * INSIDE);
        }
    }
    for (spot, room) in spots.iter().zip(&mut room) {
        for other in spots {
            let way = other.at - spot.at;
            let aside = spot.along.rot90().dot(way);
            // Two that are further apart leave each other enough.
            if way.length_sq() < 4.0 * reach * reach && aside.abs() > 1e-4 {
                // To where the other one is as near.
                let halfway = way.length_sq() / (2.0 * aside.abs());
                let side = usize::from(aside > 0.0);
                room[side] = room[side].min(halfway * BETWEEN);
            }
        }
    }
    room
}

/// The things that leave a place one every `every` seconds from `from` on and last for `life`
/// seconds: the number of each one there at `t` and the share of its life that has passed.
fn in_the_air(t: f32, from: f32, every: f32, life: f32) -> impl Iterator<Item = (u32, f32)> {
    let first = ((t - from - life) / every).ceil().max(0.0) as u32;
    (first..)
        .map(move |i| (i, (t - from - i as f32 * every) / life))
        .take_while(|(_, share)| *share > 0.0)
        .filter(|(_, share)| *share < 1.0)
}

/// A record that turns, with notes that come off it.
fn record_player(pen: &Pen, t: f32, _share: f32, colours: &Colours) {
    let (ink, mark, page) = (colours.ink, colours.mark, colours.page);
    let centre = Vec2::new(400.0, 640.0);
    for (i, radius) in [190.0, 150.0, 122.0, 94.0].into_iter().enumerate() {
        let (width, alpha) = if i == 0 { (7.0, 1.0) } else { (4.0, 0.45) };
        let line = Line {
            alpha,
            drawn: smooth((t - i as f32 * 0.2) / 1.1),
            ..Line::new(width, ink, i as u32 + 1)
        };
        pen.line(&Path::circle(centre, radius), line);
    }

    let parts = pen.faded(smooth((t - 0.8) / 0.6));
    parts.solid(&Path::circle(centre, 58.0), Line::new(6.0, mark, 9));
    parts.solid(&Path::circle(centre, 7.0), Line::new(3.0, page, 10));
    for k in 0..2 {
        let from = t * 2.4 + k as f32 * PI;
        let line = Line {
            alpha: 0.9,
            ..Line::new(5.0, ink, 12 + k)
        };
        parts.line(&Path::arc(centre, 170.0, from, from + 0.45), line);
    }
    let sway = 0.02 * (t * 3.0).sin();
    let pivot = Vec2::new(690.0, 450.0);
    let arm = [
        pivot,
        Vec2::new(672.0 + 30.0 * sway, 590.0),
        Vec2::new(560.0 + 60.0 * sway, 690.0),
    ];
    parts.line(&Path::straight(&arm), Line::new(8.0, ink, 14));
    parts.solid(&Path::circle(pivot, 20.0), Line::new(6.0, ink, 15));

    for (i, u) in in_the_air(t, 1.8, 1.1, 3.4) {
        let n = i as f32;
        let at = Vec2::new(
            600.0 + u * 190.0 + 22.0 * (t * 2.0 + n).sin(),
            540.0 - u * 250.0,
        );
        let note = pen.at(at, 0.2 * (t * 1.6 + n).sin(), 0.75);
        let pair = i % 2 == 1;
        let shown = smooth(u / 0.2) * smooth((1.0 - u) / 0.35);
        note.faded(shown)
            .note(pair, if pair { ink } else { mark }, i + 30);
    }
}

/// Points given as pairs of numbers.
fn points<const N: usize>(points: [[f32; 2]; N]) -> Vec<Vec2> {
    points.map(Vec2::from).into()
}

/// A cloud around the pen's origin.
fn cloud(pen: Pen, colour: Color32, seed: u32) {
    let outline = Path::cornered(points([
        [-80.0, 20.0],
        [-92.0, -8.0],
        [-62.0, -26.0],
        [-46.0, -56.0],
        [-4.0, -58.0],
        [16.0, -34.0],
        [52.0, -46.0],
        [82.0, -16.0],
        [78.0, 18.0],
        [0.0, 24.0],
    ]));
    pen.line(&outline, Line::new(5.0, colour, seed));
}

/// A hot-air balloon that carries the cover across the page, past a few clouds.
fn album_balloon(pen: &Pen, t: f32, share: f32, colours: &Colours) {
    const FLAME: Color32 = Color32::from_rgb(0xf7, 0xc6, 0x6b);
    let (ink, mark) = (colours.ink, colours.mark);
    let there = pen.faded(smooth(t / 1.2));
    for (x, way, y, size, alpha, seed) in [
        (860.0, 312.0, 430.0, 1.0, 0.5, 3),
        (310.0, 144.0, 520.0, 0.7, 0.35, 5),
        (870.0, 456.0, 820.0, 0.85, 0.4, 8),
    ] {
        let at = Vec2::new(x - way * share, y);
        cloud(there.at(at, 0.0, size).faded(alpha), ink, seed);
    }

    let sway = (t * 0.9).sin();
    let at = Vec2::new(230.0 + 520.0 * share, 560.0 + 26.0 * sway - 84.0 * share);
    let pen = there.at(at, 0.06 * sway, 1.0);
    let (middle, radius) = (Vec2::new(0.0, -60.0), 150.0);
    let envelope = Path::circle(middle, radius);
    match colours.cover {
        Some(cover) => pen.picture(middle, radius, cover, 2),
        None => pen.fill(&envelope, mark, 2),
    }
    pen.line(&envelope, Line::new(6.0, ink, 2));
    for side in [-1.0, 1.0] {
        let seam = [[0.0, -210.0], [70.0, -130.0], [70.0, 10.0], [34.0, 86.0]];
        let seam = Path::curve(points(seam.map(|[x, y]| [x * side, y])));
        pen.faded(0.5).line(&seam, Line::new(3.0, ink, 1));
    }
    for (side, seed) in [(-1.0, 3), (1.0, 4)] {
        let rope = points([[88.0 * side, 60.0], [36.0 * side, 150.0]]);
        pen.line(&Path::straight(&rope), Line::new(4.0, ink, seed));
    }
    let basket = [[-38.0, 150.0], [38.0, 150.0], [30.0, 200.0], [-30.0, 200.0]];
    let basket = Path::polygon(&points(basket));
    pen.fill(&basket, mark, 5);
    pen.line(&basket, Line::new(6.0, ink, 5));
    let tip = 128.0 - 34.0 * (1.0 + 0.25 * (t * 9.0).sin());
    let flame = Path::curve(points([[-10.0, 128.0], [0.0, tip], [10.0, 128.0]]));
    pen.line(&flame, Line::new(5.0, FLAME, 1));
}

/// A whale that swims through the sky, between stars and clouds, and blows music notes.
fn sky_whale(pen: &Pen, t: f32, share: f32, colours: &Colours) {
    const STARS: [[f32; 2]; 9] = [
        [626.0, 320.0],
        [736.0, 394.0],
        [576.0, 313.0],
        [887.0, 368.0],
        [839.0, 483.0],
        [769.0, 346.0],
        [862.0, 323.0],
        [715.0, 390.0],
        [641.0, 387.0],
    ];
    let (ink, mark) = (colours.ink, colours.mark);
    let there = pen.faded(smooth(t / 1.2));
    for (x, way, y, size, alpha, seed) in [
        (300.0, 96.0, 860.0, 0.9, 0.4, 2),
        (840.0, -168.0, 800.0, 0.7, 0.35, 4),
    ] {
        let at = Vec2::new(x + way * share, y);
        cloud(there.at(at, 0.0, size).faded(alpha), ink, seed);
    }
    for (i, star) in STARS.into_iter().enumerate() {
        let pen = there.at(star.into(), 0.0, 1.0);
        let pen = pen.faded(0.6 * (t + i as f32).sin().abs());
        for (k, arm) in [Vec2::new(6.0, 0.0), Vec2::new(0.0, 6.0)]
            .into_iter()
            .enumerate()
        {
            let line = Line::new(4.0, ink, (i * 5 + k) as u32);
            pen.line(&Path::curve(vec![-arm, arm]), line);
        }
    }

    let at = Vec2::new(330.0 + 380.0 * share, 650.0 + 34.0 * (t * 0.9).sin());
    whale(&there.at(at, 0.09 * (t * 0.9).cos(), 1.15), t, colours);

    for (i, u) in in_the_air(t, 1.0, 0.75, 2.6) {
        let (n, pair) = (i as f32, i % 2 == 1);
        let side = if pair { 1.0 } else { -1.0 };
        let from_whale = Vec2::new(
            40.0 + side * (20.0 + 80.0 * u * u) + 20.0 * (t + n).sin(),
            -130.0 - 230.0 * (u * PI * 0.62).sin(),
        );
        let note = pen.at(at + from_whale, side * u * 0.8, 0.62);
        let shown = smooth(u / 0.15) * smooth((1.0 - u) / 0.35);
        let colour = if i % 3 == 0 { mark } else { ink };
        note.faded(shown).note(pair, colour, i);
    }
}

/// The whale's tail, which moves up and down by `beat`.
fn tail(beat: f32) -> Path {
    Path::curve(points([
        [-150.0, 10.0],
        [-205.0, -10.0 + beat * 0.5],
        // Two points for a tip that is round enough for its line.
        [-235.5, -48.0 + beat],
        [-229.0, -56.0 + beat],
        [-214.0, -44.0 + beat],
        [-196.0, -74.0 + beat],
        [-186.0, -24.0 + beat * 0.5],
        [-140.0, -30.0],
    ]))
}

/// The whale itself, around the pen's origin.
fn whale(pen: &Pen, t: f32, colours: &Colours) {
    let (ink, mark, page) = (colours.ink, colours.mark, colours.page);
    let beat = (t * 2.2).sin() * 28.0;
    let filled = |path: &Path, colour: Color32, line: Line| {
        pen.fill(path, colour, line.seed);
        pen.line(path, line);
    };
    filled(&tail(beat), page, Line::new(7.0, ink, 3));
    let body = Path::cornered(points([
        [-160.0, 0.0],
        [-90.0, -62.0],
        [20.0, -96.0],
        [130.0, -78.0],
        [186.0, -20.0],
        [180.0, 40.0],
        [110.0, 82.0],
        [0.0, 84.0],
        [-90.0, 48.0],
    ]));
    filled(&body, page, Line::new(7.0, ink, 2));

    let mouth = [[186.0, 14.0], [120.0, 20.0], [60.0, 50.0], [20.0, 80.0]];
    pen.line(&Path::curve(points(mouth)), Line::new(5.0, ink, 1));
    for i in 0..4 {
        let (n, back) = (i as f32, i as f32 * 26.0);
        let fold = [
            [150.0 - back, 34.0 + n * 3.0],
            [130.0 - back, 54.0 + n * 4.0],
            [104.0 - back, 76.0],
        ];
        let line = Line::new(3.0, ink, i);
        pen.faded(0.6).line(&Path::curve(points(fold)), line);
    }
    let eye = Vec2::new(118.0, -22.0);
    pen.solid(&Path::circle(eye, 8.0), Line::new(6.0, ink, 1));
    let brow = Path::arc(eye, 20.0, PI * 1.1, PI * 1.8);
    pen.line(&brow, Line::new(4.0, ink, 1));
    let fin = Path::curve(points([
        [30.0, 52.0],
        [4.0, 104.0 + beat * 0.6],
        [-44.0, 118.0 + beat * 0.6],
        [-12.0, 58.0],
    ]));
    filled(&fin, mark, Line::new(6.0, ink, 6));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::{Origin, PlayState, PlayerState};

    fn song(n: usize) -> SongInfo {
        SongInfo {
            id: 1,
            file: format!("Quill/{:02} Harbour {n}.flac", n % 17),
            title: format!("Harbour {n}"),
            artist: format!("Quill {}", n % 40),
            album: String::new(),
            duration: None,
            origin: Origin::Mpd,
        }
    }

    /// How a pen draws, and how many pixels a point has.
    #[derive(Clone, Copy)]
    struct Look {
        pixels: f32,
        origin: Pos2,
        turn: Rot2,
        scale: f32,
        alpha: f32,
        page: Color32,
        strength: f32,
        frame: u32,
    }

    const PLAIN: Look = Look {
        pixels: 1.0,
        origin: Pos2::ZERO,
        turn: Rot2::IDENTITY,
        scale: 1.0,
        alpha: 1.0,
        page: COLOURS.page,
        strength: 1.0,
        frame: 0,
    };

    /// The meshes `draw` paints with a pen of this `scale`.
    fn drawn(scale: f32, frame: u32, draw: impl Fn(&Pen)) -> Vec<Mesh> {
        let look = Look {
            scale,
            frame,
            ..PLAIN
        };
        drawn_after(&mut Kept::default(), look, draw)
    }

    /// The meshes `draw` paints after a frame that has left `kept`, where what this one used is
    /// left in turn.
    fn drawn_after(kept: &mut Kept, look: Look, draw: impl Fn(&Pen)) -> Vec<Mesh> {
        let ctx = egui::Context::default();
        let mut input = egui::RawInput::default();
        let screen = input.viewports.entry(input.viewport_id).or_default();
        screen.native_pixels_per_point = Some(look.pixels);
        let shapes = Shapes::after(std::mem::take(kept));
        let mut output = ctx.run_ui(input, |ui| {
            assert_eq!(ui.painter().pixels_per_point(), look.pixels);
            draw(&Pen {
                painter: ui.painter(),
                shapes: &shapes,
                origin: look.origin,
                turn: look.turn,
                scale: look.scale,
                alpha: look.alpha,
                page: look.page,
                strength: look.strength,
                frame: look.frame,
            });
        });
        output.textures_delta.clear();
        *kept = shapes.used.into_inner();
        meshes(output.shapes)
    }

    fn meshes(shapes: Vec<egui::epaint::ClippedShape>) -> Vec<Mesh> {
        let mesh = |shape: egui::epaint::ClippedShape| match shape.shape {
            Shape::Mesh(mesh) => Some(mesh.as_ref().clone()),
            _ => None,
        };
        shapes.into_iter().filter_map(mesh).collect()
    }

    /// Everything about the meshes, with numbers as their bits.
    fn to_the_bit(meshes: &[Mesh]) -> Vec<(egui::TextureId, Vec<[u32; 5]>, Vec<u32>)> {
        let bits = |v: &egui::epaint::Vertex| {
            let [x, y, u, w] = [v.pos.x, v.pos.y, v.uv.x, v.uv.y].map(f32::to_bits);
            [x, y, u, w, u32::from_ne_bytes(v.color.to_array())]
        };
        let all = meshes.iter().map(|mesh| {
            let vertices = mesh.vertices.iter().map(bits).collect();
            (mesh.texture_id, vertices, mesh.indices.clone())
        });
        all.collect()
    }

    const COLOURS: Colours<'static> = Colours {
        ink: Color32::WHITE,
        mark: Color32::YELLOW,
        page: Color32::BLUE,
        cover: None,
    };

    /// A cover of this size.
    fn cover(size: [usize; 2]) -> TextureHandle {
        let image = egui::ColorImage::filled(size, Color32::RED);
        egui::Context::default().load_texture("cover", image, Default::default())
    }

    /// What a drawing paints at `t` seconds of a stay of `stay`, and what it does with a cover.
    fn paintings(doodle: &Doodle, t: f32, stay: f32) -> Vec<Mesh> {
        let cover = cover([80, 80]);
        let with_cover = Colours {
            cover: Some(&cover),
            ..COLOURS
        };
        let frame = (t * TREMBLES) as u32;
        let of = |colours| drawn(1.0, frame, |pen| (doodle.paint)(pen, t, t / stay, colours));
        let mut meshes = of(&COLOURS);
        let is_picture = |mesh: &Mesh| mesh.texture_id != egui::TextureId::default();
        meshes.extend(of(&with_cover).into_iter().filter(is_picture));
        meshes
    }

    /// The corners of the triangles of `mesh`, and the box around each.
    fn triangles(mesh: &Mesh) -> Vec<([Pos2; 3], Rect)> {
        let corners = mesh.indices.chunks(3).map(|corners| {
            let corners = [0, 1, 2].map(|i| mesh.vertices[corners[i] as usize].pos);
            (corners, Rect::from_points(&corners))
        });
        corners.collect()
    }

    /// How many of the triangles lie over a point.
    fn layers(triangles: &[([Pos2; 3], Rect)], at: Pos2) -> usize {
        let over = |(corners, bounds): &&([Pos2; 3], Rect)| {
            let [a, b, c] = *corners;
            let side = |a: Pos2, b: Pos2| (b - a).rot90().dot(at - a);
            let sides = || [side(a, b), side(b, c), side(c, a)];
            bounds.contains(at)
                && (sides().iter().all(|s| *s > 1e-3) || sides().iter().all(|s| *s < -1e-3))
        };
        triangles.iter().filter(over).count()
    }

    /// Whether no part of `mesh` lies over another.
    fn is_flat(mesh: &Mesh) -> bool {
        let mut triangles = triangles(mesh);
        triangles.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
        let widest = triangles.iter().map(|t| t.1.width()).fold(0.0, f32::max);
        triangles.iter().all(|([a, b, c], _)| {
            let middle = ((a.to_vec2() + b.to_vec2() + c.to_vec2()) / 3.0).to_pos2();
            let from = triangles.partition_point(|t| t.1.left() < middle.x - widest);
            let to = triangles.partition_point(|t| t.1.left() <= middle.x);
            layers(&triangles[from..to], middle) <= 1
        })
    }

    #[test]
    fn a_song_keeps_its_drawing_and_each_drawing_gets_its_share() {
        for count in [1, 3, 7] {
            let mut songs = vec![0; count];
            for n in 0..3000 {
                let chosen = choose(&song(n), count);
                assert_eq!(chosen, choose(&song(n), count));
                songs[chosen] += 1;
            }
            let share = 3000.0 / count as f64;
            for of_one in &songs {
                assert!(
                    (f64::from(*of_one) / share - 1.0).abs() <= 0.2,
                    "{count}: {songs:?}"
                );
            }
        }
        // The number in the queue and what else is known of the song make no difference.
        let again = SongInfo {
            id: 9,
            album: "Lanterns".into(),
            ..song(5)
        };
        assert_eq!(choose(&song(5), 1000), choose(&again, 1000));
        assert!(of_song(&song(5)) < DOODLES.len());
    }

    #[test]
    fn a_stay_ends_before_the_first_line_and_is_never_short() {
        let stay = Stay::before(12.7, 0).expect("stay");
        assert!((stay.until - 12.4).abs() < 1e-9);
        assert_eq!(stay.at(0.39, true), None);
        let ((seconds, share), shown) = stay.at(0.4, true).expect("start");
        assert_eq!((seconds, share, shown), (0.0, 0.0, 1.0));
        let ((seconds, share), shown) = stay.at(6.4, true).expect("middle");
        assert!((seconds - 6.0).abs() < 1e-5 && (share - 0.5).abs() < 1e-5);
        assert_eq!(shown, 1.0);
        assert_eq!(stay.at(11.49, true).expect("whole").1, 1.0);
        assert!((stay.at(11.95, true).expect("fading").1 - 0.5).abs() < 1e-3);
        assert!(stay.at(12.39, true).expect("end").1 < 0.01);
        assert_eq!(stay.at(12.4, true), None);

        assert!(Stay::before(5.71, 0).is_some());
        for first in [0.0, 1.0, 5.0, 5.69] {
            assert_eq!(Stay::before(first, 0), None, "{first}");
        }
    }

    #[test]
    fn a_stay_without_motion_is_one_picture() {
        let stay = Stay::before(12.7, 0).expect("stay");
        let at = |now| stay.at(now, false).expect("picture");
        assert_eq!(at(0.4), (STILL, 0.0));
        assert!((at(0.7).1 - 0.5).abs() < 1e-3);
        for now in [1.0, 5.0, 11.4] {
            assert_eq!(at(now), (STILL, 1.0));
        }
        assert!((at(11.95).1 - 0.5).abs() < 1e-3);
        assert_eq!((stay.at(0.39, false), stay.at(12.4, false)), (None, None));
    }

    /// The drawings in place of notes for a song of this duration without synced lyrics.
    fn turns(duration: Option<f64>, motion: bool) -> Plan {
        let song = SongInfo {
            duration: duration.map(std::time::Duration::from_secs_f64),
            ..song(5)
        };
        Plan::new(&song, None, true, motion)
    }

    /// The number of the turn at `now`, counted by its drawing from the one after the song's own,
    /// and the seconds passed, the share of the turn and the opacity.
    fn turn_at(plan: Plan, now: f64) -> Option<(usize, f32, f32, f32)> {
        let stay = plan.at(now)?;
        assert_eq!(stay.place, Place::Notes);
        let count = DOODLES.len();
        let number = (stay.doodle + count - (of_song(&song(5)) + 1) % count) % count;
        let ((seconds, share), shown) = stay.at(now, true)?;
        Some((number, seconds, share, shown))
    }

    #[test]
    fn drawings_in_place_of_notes_take_turns_of_forty_seconds() {
        let count = DOODLES.len();
        // From 0.4 s to the end in five turns and one of 20 s.
        for duration in [Some(220.4), None, Some(0.0)] {
            let plan = turns(duration, true);
            assert_eq!(plan.at(0.39), None);
            for k in 0..5 {
                let from = 0.4 + 40.0 * k as f64;
                let check = |passed: f64, opacity: f32| {
                    let (number, seconds, share, shown) =
                        turn_at(plan, from + passed).expect("a turn");
                    assert_eq!(number, k % count, "{passed} s into turn {k}");
                    assert!((f64::from(seconds) - passed).abs() < 1e-3);
                    assert!((f64::from(share) - passed / 40.0).abs() < 1e-4);
                    assert!((shown - opacity).abs() < 1e-3, "{shown} at {passed}");
                };
                check(1e-6, 1.0);
                check(20.0, 1.0);
                check(38.79, 1.0);
                check(39.4, 0.5);
                check(39.9999, 0.0);
            }
            let (number, seconds, share, _) = turn_at(plan, 210.4).expect("the sixth");
            assert_eq!(number, 5 % count);
            assert!((seconds - 10.0).abs() < 1e-3);
            let whole = if duration == Some(220.4) { 20.0 } else { 40.0 };
            assert!((share - 10.0 / whole).abs() < 1e-4);
        }
        // They go on for good without a duration.
        assert_eq!(
            turn_at(turns(None, true), 40_020.4).map(|t| t.0),
            Some(1000 % count)
        );
    }

    #[test]
    fn the_last_turn_is_never_short_and_ends_with_the_song() {
        // With the duration, how many turns there are and how long the last one is.
        for (duration, count, last) in [
            (30.4, 1, 30.0),
            (40.4, 1, 40.0),
            (55.3, 1, 54.9),
            (55.5, 2, 15.1),
            (95.3, 2, 54.9),
            (95.5, 3, 15.1),
            (120.4, 3, 40.0),
        ] {
            let plan = turns(Some(duration), true);
            let end = plan.at(duration - 0.01).expect("the last turn");
            assert!((end.until - duration).abs() < 1e-6, "{duration}");
            assert!(
                (end.until - end.from - last).abs() < 1e-6,
                "{duration}: {end:?}"
            );
            let begun = 0.4 + 40.0 * f64::from(count - 1);
            assert!((end.from - begun).abs() < 1e-6, "{duration}: {end:?}");
            assert_eq!(plan.at(end.from + 1e-3), Some(end));
            // Faded out as the song ends.
            assert!(end.at(duration - 1e-4, true).expect("end").1 < 1e-3);
            assert!((end.at(duration - 0.6, true).expect("fade").1 - 0.5).abs() < 1e-3);
            assert_eq!(plan.at(duration), None);
        }
        // Nothing for a moment only.
        assert_eq!(turns(Some(5.0), true).turns, None);
        assert_eq!(turns(Some(0.2), true).turns, None);
        assert!(turns(Some(5.5), true).turns.is_some());
    }

    #[test]
    fn drawings_in_place_of_notes_begin_after_the_one_before_the_lyrics() {
        let song = song(5);
        let begins = |first: Option<f64>| {
            let plan = Plan::new(&song, first, true, true);
            // Never two at once, as there is one answer for each moment.
            let from = plan.turns.expect("turns").from;
            assert_eq!(plan.at(from + 1.0).map(|s| s.place), Some(Place::Notes));
            assert_eq!(plan.at(from - 1e-3), None);
            (from, plan.at(3.0).map(|s| s.place))
        };
        let (from, early) = begins(Some(20.0));
        assert!((from - 21.7).abs() < 1e-9);
        assert_eq!(early, Some(Place::Lyrics));
        for first in [None, Some(0.0), Some(5.6)] {
            assert_eq!(begins(first), (0.4, Some(Place::Notes)));
        }
        let plan = Plan::new(&song, Some(20.0), false, true);
        assert_eq!((plan.turns, plan.at(60.0)), (None, None));
        assert_eq!(plan.at(3.0).map(|s| s.doodle), Some(of_song(&song)));
    }

    #[test]
    fn without_motion_the_first_turn_takes_the_whole_song() {
        for duration in [Some(200.0), None] {
            let plan = turns(duration, false);
            let first = plan.at(0.4);
            for now in [1.0, 50.0, 100.0, 199.9] {
                assert_eq!(plan.at(now), first, "{now}");
            }
            let first = first.expect("a drawing");
            assert_eq!(first.doodle, (of_song(&song(5)) + 1) % DOODLES.len());
            assert_eq!(first.at(0.4, false), Some((STILL, 0.0)));
            assert!((first.at(0.7, false).expect("fade").1 - 0.5).abs() < 1e-3);
            assert_eq!(first.at(100.0, false), Some((STILL, 1.0)));
            assert_eq!(plan.at(200.0).is_some(), duration.is_none());
        }
    }

    #[test]
    fn a_drawing_in_place_of_notes_is_urgent_around_a_change_only() {
        let plan = turns(Some(300.0), true);
        let urgent = |now: f64| plan.at(now).expect("a turn").is_urgent(now, true);
        for now in [0.4, 1.3, 39.3, 40.3, 40.5, 41.3, 79.3, 81.3, 299.0] {
            assert!(urgent(now), "{now}");
        }
        for now in [1.5, 20.0, 39.1, 41.5, 60.0, 79.1, 81.5, 298.7] {
            assert!(!urgent(now), "{now}");
        }
    }

    #[test]
    fn a_still_drawing_is_urgent_while_it_fades_only() {
        let before = Stay::before(20.7, 0).expect("stay");
        let turn = turns(Some(300.0), false).at(1.0).expect("a turn");
        // It fades out over 0.9 s before the first line and over 1.2 s in place of notes.
        for (stay, end) in [(before, 20.4 - 0.9), (turn, 300.0 - 1.2)] {
            for now in [0.4, 0.99, end + 0.01, end + 0.8] {
                assert!(stay.is_urgent(now, false), "{stay:?} at {now}");
            }
            for now in [1.01, 1.3, 10.0, end - 0.01] {
                assert!(!stay.is_urgent(now, false), "{stay:?} at {now}");
            }
        }
        for now in [0.4, 1.01, 10.0, 19.49, 20.3] {
            assert!(before.is_urgent(now, true), "{now}");
        }
    }

    /// What [`showing`] gives in frames 0.05 s apart by the clock at `now` seconds into a song,
    /// each with the drawings that `wanted` has for it.
    fn shown_at(
        now: f64,
        frames: usize,
        wanted: impl Fn(usize) -> Plan,
    ) -> Vec<Option<(Stay, f32)>> {
        let ctx = egui::Context::default();
        let mut shown = Vec::new();
        for i in 0..frames {
            let input = egui::RawInput {
                time: Some(i as f64 * 0.05),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let id = Id::unique("page");
                shown.push(showing(ui.ctx(), id, &song(5), wanted(i), now));
            });
            output.textures_delta.clear();
        }
        shown
    }

    /// The drawings of a song whose first line is written from `first` on.
    fn plan(first: f64, duration: Option<f64>) -> Plan {
        let song = SongInfo {
            duration: duration.map(std::time::Duration::from_secs_f64),
            ..song(5)
        };
        Plan::new(&song, Some(first), true, true)
    }

    /// 0 where there is no drawing.
    fn opacities(shown: &[Option<(Stay, f32)>]) -> Vec<f32> {
        shown.iter().map(|s| s.map_or(0.0, |s| s.1)).collect()
    }

    #[test]
    fn a_drawing_whose_times_move_a_little_stays_and_takes_them_over() {
        // On the left, in the first turn on the right and in the last one.
        for (now, place) in [
            (10.0, Place::Lyrics),
            (50.0, Place::Notes),
            (190.0, Place::Notes),
        ] {
            for duration in [Some(200.0), None] {
                for by in [0.1, -0.1, 0.9, 3.5e-7] {
                    let wanted = |i| plan(if i < 3 { 30.0 } else { 30.0 + by }, duration);
                    let shown = shown_at(now, 10, wanted);
                    for (i, seen) in shown.into_iter().enumerate() {
                        let due = wanted(i).at(now).expect("a stay");
                        assert_eq!(due.place, place);
                        assert_eq!(seen, Some((due, 1.0)), "{by} at {now}, frame {i}");
                    }
                }
            }
        }
        // The song's duration is corrected in the last turn.
        let wanted = |i| plan(30.0, Some(if i < 3 { 200.0 } else { 200.2 }));
        let shown = shown_at(190.0, 10, wanted);
        assert!(opacities(&shown).iter().all(|o| *o == 1.0));
        let (stay, _) = shown[9].expect("a drawing");
        assert!((stay.until - 200.2).abs() < 1e-6);
    }

    #[test]
    fn small_moves_in_a_row_count_from_the_last_one() {
        for now in [10.0, 50.0] {
            for duration in [Some(200.0), None] {
                let wanted = |i| plan(30.0 + 0.3 * i as f64, duration);
                let shown = shown_at(now, 20, wanted);
                assert!(opacities(&shown).iter().all(|o| *o == 1.0), "{shown:?}");
                assert_eq!(shown[19].map(|s| s.0), wanted(19).at(now));
            }
        }
    }

    #[test]
    fn a_fade_under_way_goes_on_when_the_times_move_a_little() {
        let empty = Plan {
            before: None,
            turns: None,
        };
        for now in [10.0, 50.0] {
            // It comes from the fourth frame on, moving in some of them.
            let coming = |step: f64| {
                shown_at(now, 20, |i| match i {
                    0..3 => empty,
                    _ => plan(30.0 + step * (i / 3) as f64, None),
                })
            };
            let (moved, still) = (opacities(&coming(0.1)), opacities(&coming(0.0)));
            assert_eq!(moved, still);
            assert!(still.iter().any(|o| (0.3..0.5).contains(o)), "{still:?}");
            assert_eq!(still[19], 1.0);
            // It goes, and turns around for one whose times are nearly its own.
            let back = shown_at(now, 20, |i| match i {
                0..3 => plan(30.0, None),
                3..6 => empty,
                _ => plan(30.1, None),
            });
            let back = opacities(&back);
            assert!((0.1..0.9).contains(&back[5]), "{back:?}");
            assert!(back[5..].windows(2).all(|w| w[0] <= w[1]), "{back:?}");
            assert_eq!(back[19], 1.0);
        }
    }

    #[test]
    fn times_that_move_a_little_make_no_fade_at_the_edges_of_a_stay() {
        // The one on the left has gone at 29.7 or 29.8 s, the first turn starts 2 s later and the
        // second one 40 s after that.
        for now in [29.75, 31.75, 71.75] {
            for (a, b) in [(30.0, 30.1), (30.1, 30.0)] {
                let wanted = |i| plan(if i < 3 { a } else { b }, None);
                let shown = shown_at(now, 10, wanted);
                for (i, seen) in shown.into_iter().enumerate() {
                    let due = wanted(i).at(now).map(|stay| (stay, 1.0));
                    assert_eq!(seen, due, "{now}, frame {i}");
                }
            }
        }
    }

    #[test]
    fn larger_moves_and_other_drawings_fade() {
        let other = |plan: Plan| Plan {
            before: plan.before.map(|stay| Stay {
                doodle: (stay.doodle + 1) % 3,
                ..stay
            }),
            turns: plan.turns.map(|turns| Turns {
                doodle: (turns.doodle + 1) % 3,
                ..turns
            }),
        };
        let usual = plan(30.0, Some(200.0));
        for (now, next) in [
            (10.0, plan(32.0, Some(200.0))),
            (10.0, plan(31.0 + 1e-6, Some(200.0))),
            (50.0, plan(32.0, Some(200.0))),
            (190.0, plan(30.0, Some(202.0))),
            // An end that is not known any more.
            (190.0, plan(30.0, None)),
            (10.0, other(usual)),
            (50.0, other(usual)),
        ] {
            let shown = shown_at(now, 30, |i| if i < 3 { usual } else { next });
            let seen = opacities(&shown);
            let gone = seen.iter().position(|o| *o == 0.0).expect("between");
            assert!((9..=11).contains(&gone), "{now}: {seen:?}");
            assert!(seen[..=gone].windows(2).all(|w| w[0] >= w[1]), "{seen:?}");
            assert!(seen[gone..].windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
            assert_eq!(shown[gone - 1].map(|s| s.0), usual.at(now));
            assert_eq!((shown[29].map(|s| s.0), seen[29]), (next.at(now), 1.0));
        }
    }

    #[test]
    fn no_shape_of_a_drawing_has_darker_spots() {
        for i in 0..60 {
            let t = i as f32 * 0.207;
            for doodle in DOODLES {
                for (n, mesh) in paintings(doodle, t, 12.4).iter().enumerate() {
                    assert!(mesh.is_valid() && is_flat(mesh), "shape {n} at {t}");
                }
            }
        }
    }

    #[test]
    fn no_part_of_a_line_lies_over_another() {
        let arm = [
            Vec2::new(-60.0, -80.0),
            Vec2::new(-50.0, 0.0),
            Vec2::new(60.0, 70.0),
        ];
        let corner = [
            Vec2::new(-60.0, 60.0),
            Vec2::new(-60.0, -60.0),
            Vec2::new(60.0, -60.0),
        ];
        // As small as the ends of a beam between two notes.
        let tight = corner.map(|c| c * 0.5);
        let paths = [
            Path::circle(Vec2::ZERO, 80.0),
            Path::circle(Vec2::ZERO, 20.0),
            Path::arc(Vec2::ZERO, 90.0, 0.3, 0.75),
            Path::straight(&arm),
            Path::straight(&corner),
            Path::straight(&tight),
        ];
        for (i, path) in paths.iter().enumerate() {
            for drawn_so_far in [0.05, 0.5, 0.97, 0.995, 1.0] {
                for frame in 0..2 {
                    let line = Line {
                        drawn: drawn_so_far,
                        ..Line::new(6.0, Color32::WHITE, 3)
                    };
                    let meshes = drawn(2.0, frame, |pen| pen.line(path, line));
                    assert_eq!(meshes.len(), 1);
                    let mesh = &meshes[0];
                    assert!(mesh.is_valid());
                    assert!(is_flat(mesh), "path {i}, {drawn_so_far}, frame {frame}");
                }
            }
        }
    }

    #[test]
    fn a_line_with_sharp_corners_does_not_lie_over_itself() {
        let wedge = points([[-60.0, 0.0], [60.0, -50.0], [60.0, 50.0]]);
        let basket = points([[-38.0, 0.0], [38.0, 0.0], [30.0, 50.0], [-30.0, 50.0]]);
        for path in [
            Path::cornered(wedge),
            Path::polygon(&basket),
            tail(-28.0),
            tail(28.0),
        ] {
            for frame in 0..40 {
                let line = Line::new(7.0, Color32::WHITE, 3);
                let mesh = &drawn(1.0, frame, |pen| pen.line(&path, line))[0];
                assert!(mesh.is_valid() && is_flat(mesh), "frame {frame}");
            }
        }
    }

    #[test]
    fn a_line_through_near_points_keeps_its_width() {
        // A piece of a large circle, whose points are close together.
        let path = Path::arc(Vec2::ZERO, 170.0, 0.0, 0.45);
        for frame in 0..40 {
            let spots = path.trace(12, frame);
            let narrowest = room_beside(&spots, 2.5).into_iter().flatten();
            let narrowest = narrowest.fold(f32::INFINITY, f32::min);
            assert!(narrowest > 0.6, "frame {frame}: {narrowest}");
        }
    }

    #[test]
    fn a_line_has_round_ends_and_its_width() {
        let path = Path::curve(vec![Vec2::ZERO, Vec2::new(100.0, 0.0)]);
        let line = |width| Line::new(width, Color32::WHITE, 1);
        let mesh = &drawn(1.0, 0, |pen| pen.line(&path, line(10.0)))[0];
        let opaque = |x: f32, y: f32| layers(&triangles(mesh), Pos2::new(x, y)) == 1;
        // The ends reach half the width past the line in its middle and less at its edges.
        assert!(opaque(-3.5, 0.0) && opaque(103.5, 0.0) && !opaque(-8.0, 0.0));
        assert!(!opaque(-4.8, 4.8) && !opaque(104.8, -4.8));
        assert!(opaque(51.3, 2.7) && opaque(51.3, -2.7) && !opaque(51.3, 8.0));
        // One thinner than a pixel is fainter instead.
        let mesh = &drawn(1.0, 0, |pen| pen.line(&path, line(0.5)))[0];
        let ink = mesh.vertices.iter().map(|v| v.color.a()).max();
        assert!(ink.is_some_and(|a| (120..=135).contains(&a)), "{ink:?}");
    }

    #[test]
    fn a_line_is_drawn_from_its_start() {
        let path = Path::curve(vec![Vec2::ZERO, Vec2::new(100.0, 0.0)]);
        let end = |drawn_so_far: f32| {
            let line = Line {
                drawn: drawn_so_far,
                ..Line::new(4.0, Color32::WHITE, 1)
            };
            let meshes = drawn(1.0, 0, |pen| pen.line(&path, line));
            meshes.first().map(|m| m.calc_bounds().right())
        };
        assert_eq!(end(0.0), None);
        for part in [0.25, 0.5, 1.0] {
            assert!((end(part).expect("line") - 100.0 * part - 2.5).abs() < 0.1);
        }
    }

    #[test]
    fn a_shape_is_filled_once_up_to_its_line() {
        for path in [
            Path::circle(Vec2::ZERO, 50.0),
            Path::ellipse(Vec2::ZERO, Vec2::new(17.0, 12.0)),
        ] {
            let mesh = &drawn(2.0, 0, |pen| pen.fill(&path, Color32::WHITE, 2))[0];
            assert!(mesh.is_valid());
            let (bounds, triangles) = (mesh.calc_bounds(), triangles(mesh));
            let mut filled = 0;
            for n in 0..5000 {
                let across = Vec2::new(
                    (n as f32 * 0.754_877_7).fract(),
                    (n as f32 * 0.569_840_3).fract(),
                );
                let layers = layers(&triangles, bounds.min + across * bounds.size());
                assert!(layers <= 1);
                filled += layers;
            }
            // The share of a circle in the square around it.
            let share = filled as f32 / 5000.0;
            assert!((share - PI / 4.0).abs() < 0.06, "{share}");
            // The soft edge is outside.
            let clear = mesh.vertices.iter().filter(|v| v.color.a() == 0);
            let nearest = clear.map(|v| v.pos.to_vec2().length()).fold(1e9, f32::min);
            let inked = mesh.vertices.iter().filter(|v| v.color.a() > 0);
            assert!(inked.clone().count() > 10 && nearest > 17.0);
        }
    }

    #[test]
    fn the_lines_tremble_six_times_a_second() {
        let circle = Path::circle(Vec2::ZERO, 50.0);
        let at = |frame| drawn(1.0, frame, |pen| pen.line(&circle, Line::new(4.0, INK, 1)));
        assert!(at(3) == at(3) && at(3) != at(4));
        let spots = |frame| circle.trace(1, frame);
        for (a, b) in spots(3).iter().zip(spots(4)) {
            assert!((a.at - b.at).length() <= 2.0 * TREMBLE + 0.01);
        }
    }

    #[test]
    fn notes_keep_coming_and_only_those_in_the_air_are_painted() {
        let numbers = |t: f32| -> Vec<u32> { in_the_air(t, 1.8, 1.1, 3.4).map(|n| n.0).collect() };
        assert!(numbers(1.7).is_empty());
        assert_eq!(numbers(2.0), [0]);
        assert_eq!(numbers(30.0), [23, 24, 25]);
        for i in 0..1200 {
            let t = i as f32 / 10.0;
            let shares: Vec<f32> = in_the_air(t, 1.8, 1.1, 3.4).map(|n| n.1).collect();
            assert!(shares.iter().all(|u| *u > 0.0 && *u < 1.0));
            assert!(shares.len() <= 4, "{t}");
        }
        let meshes = |t: f32| drawn(1.0, 0, |pen| record_player(pen, t, 0.5, &COLOURS)).len();
        // An eighth has two for its head and two lines, a pair four and two.
        assert_eq!(meshes(30.0) - meshes(1.79), 6 + 4 + 6);
        assert_eq!(meshes(100.0) - meshes(1.79), {
            let of = |i: &u32| if i % 2 == 1 { 6 } else { 4 };
            numbers(100.0).iter().map(of).sum::<usize>()
        });
    }

    #[test]
    fn notes_of_the_whale_keep_coming() {
        let notes = |t: f32| -> Vec<u32> { in_the_air(t, 1.0, 0.75, 2.6).map(|n| n.0).collect() };
        assert_eq!(notes(30.0), [36, 37, 38]);
        // Without the stars and the clouds, and with them.
        let whale = drawn(1.0, 0, |pen| whale(pen, 30.0, &COLOURS)).len();
        let stars = |t: f32| (0..9).filter(move |i| (t + *i as f32).sin().abs() * 0.6 >= FAINTEST);
        let rest = whale + 2 + 2 * stars(30.0).count();
        let meshes = drawn(1.0, 0, |pen| sky_whale(pen, 30.0, 0.75, &COLOURS));
        // An eighth has two for its head and two lines, a pair four and two.
        assert_eq!(meshes.len() - rest, 4 + 6 + 4);
        // They come out of the whale, which is at 615, and rise.
        for mesh in &meshes[rest..] {
            let bounds = mesh.calc_bounds();
            assert!((bounds.center().x - 655.0).abs() < 170.0, "{bounds}");
            assert!(bounds.bottom() < 600.0, "{bounds}");
        }
    }

    /// The area an outline surrounds.
    fn area(outline: &[Pos2]) -> f32 {
        let next = outline.iter().cycle().skip(1);
        let parts = outline.iter().zip(next).map(|(a, b)| a.x * b.y - a.y * b.x);
        parts.sum::<f32>().abs() / 2.0
    }

    /// Whether a point is within an outline.
    fn is_within(outline: &[Pos2], at: Pos2) -> bool {
        let next = outline.iter().cycle().skip(1);
        let crossed = outline.iter().zip(next).filter(|(a, b)| {
            (a.y > at.y) != (b.y > at.y) && at.x < a.x + (b.x - a.x) * (at.y - a.y) / (b.y - a.y)
        });
        crossed.count() % 2 == 1
    }

    #[test]
    fn the_filling_of_the_tail_stays_inside_its_outline() {
        for i in 0..=112 {
            let (path, frame) = (tail(i as f32 / 2.0 - 28.0), i);
            let outline: Vec<_> = path
                .trace(3, frame)
                .iter()
                .map(|s| s.at.to_pos2())
                .collect();
            let mesh = &drawn(1.0, frame, |pen| pen.fill(&path, Color32::WHITE, 3))[0];
            assert!(mesh.is_valid() && is_flat(mesh), "{i}");
            let is_opaque = |corners: &&[u32]| {
                corners
                    .iter()
                    .all(|v| mesh.vertices[*v as usize].color.a() > 0)
            };
            let mut filled = 0.0;
            for corners in mesh.indices.chunks(3).filter(is_opaque) {
                let corners = [0, 1, 2].map(|i| mesh.vertices[corners[i] as usize].pos);
                filled += area(&corners);
                let [a, b, c] = corners.map(|p| p.to_vec2());
                for at in [
                    (a + b + c) / 3.0,
                    (a + b) / 2.0,
                    (b + c) / 2.0,
                    (c + a) / 2.0,
                ] {
                    // The soft edge is half a pixel to each side of the outline.
                    let at = at.to_pos2();
                    let near = outline.iter().any(|p| p.distance(at) < 3.0);
                    assert!(is_within(&outline, at) || near, "{i}: {at}");
                }
            }
            let whole = area(&outline);
            assert!(
                (0.88..1.0).contains(&(filled / whole)),
                "{i}: {filled} of {whole}"
            );
        }
    }

    #[test]
    fn any_outline_is_filled_whole() {
        let corners =
            |points: &[[f32; 2]]| -> Vec<Pos2> { points.iter().map(|p| (*p).into()).collect() };
        let comb = corners(&[
            [0.0, 0.0],
            [50.0, 0.0],
            [50.0, 30.0],
            [40.0, 30.0],
            [40.0, 10.0],
            [30.0, 10.0],
            [30.0, 30.0],
            [20.0, 30.0],
            [20.0, 10.0],
            [10.0, 10.0],
            [10.0, 30.0],
            [0.0, 30.0],
        ]);
        let backwards = comb.iter().rev().copied().collect();
        for outline in [
            comb,
            backwards,
            corners(&[[0.0, 0.0], [9.0, 0.0], [0.0, 9.0]]),
        ] {
            let triangles = triangulate(&outline);
            assert_eq!(triangles.len(), outline.len() - 2);
            let filled: f32 = triangles.iter().map(|t| area(&t.map(|i| outline[i]))).sum();
            assert!((filled - area(&outline)).abs() < 1e-3);
            for corners in triangles {
                let sum = corners
                    .iter()
                    .fold(Vec2::ZERO, |sum, i| sum + outline[*i].to_vec2());
                assert!(is_within(&outline, (sum / 3.0).to_pos2()));
            }
        }
        assert!(triangulate(&[]).is_empty());
    }

    /// The balloon's picture, or what it has in place of one.
    fn envelope(scale: f32, t: f32, share: f32, cover: Option<&TextureHandle>) -> Mesh {
        let colours = Colours { cover, ..COLOURS };
        let meshes = drawn(scale, 0, |pen| album_balloon(pen, t, share, &colours));
        // It follows the three clouds.
        meshes[3].clone()
    }

    #[test]
    fn the_balloon_carries_the_cover_upright_in_a_circle() {
        for size in [[80, 80], [160, 80], [60, 90]] {
            let cover = cover(size);
            let crop = square_uv(cover.size_vec2());
            // The scale in a window of 1920x1080 and at most in one of 3840x2160, leaning to one
            // side and to the other.
            for (scale, t) in [(1.0, 1.75), (2.5, 1.75), (2.5, 5.24)] {
                let mesh = envelope(scale, t, 0.5, Some(&cover));
                assert_eq!(mesh.texture_id, cover.id());
                let sway = (t * 0.9).sin();
                let lean = Rot2::from_angle(0.06 * sway) * Vec2::new(0.0, -60.0);
                let middle = Vec2::new(490.0, 518.0 + 26.0 * sway) + lean;
                let middle = (middle * scale).to_pos2();
                let (inked, clear): (Vec<&egui::epaint::Vertex>, Vec<_>) =
                    mesh.vertices.iter().partition(|v| v.color.a() > 0);
                assert!(clear.len() >= 64);
                assert!(inked.iter().all(|v| v.color == Color32::WHITE));
                for vertex in &clear {
                    let radius = vertex.pos.distance(middle) / scale;
                    assert!((147.0..152.5).contains(&radius), "{radius}");
                }
                for vertex in &mesh.vertices {
                    // A step to the right or down on the page is one in the picture.
                    let at = (vertex.pos - middle) / (303.0 * scale);
                    let uv = crop.center() + at * crop.size();
                    assert!((vertex.uv - uv).length() < 0.005, "{:?} {uv}", vertex.uv);
                    assert!(crop.contains(vertex.uv));
                }
                // The soft rim is one pixel wide.
                for pair in mesh.vertices[..2 * clear.len()].chunks(2) {
                    assert!((pair[0].pos.distance(pair[1].pos) - 1.0).abs() < 0.01);
                }
            }
        }
    }

    #[test]
    fn the_balloon_has_the_highlighters_colour_without_a_cover() {
        let cover = cover([80, 80]);
        let (with, without) = (
            envelope(1.0, 3.0, 0.5, Some(&cover)),
            envelope(1.0, 3.0, 0.5, None),
        );
        assert_eq!(without.texture_id, egui::TextureId::default());
        assert_eq!(without.calc_bounds(), with.calc_bounds());
        let ink = with_alpha(COLOURS.mark, FILL_ALPHA);
        let is_filled = |v: &egui::epaint::Vertex| v.color == ink || v.color.a() == 0;
        assert!(without.vertices.iter().all(is_filled));
    }

    #[test]
    fn a_faint_drawing_is_mixed_with_the_page_and_not_seen_through() {
        let cover = cover([80, 80]);
        let line = Line::new(6.0, Color32::WHITE, 1);
        let circle = Path::circle(Vec2::ZERO, 50.0);
        let paint = |pen: &Pen, strength: f32| {
            let pen = Pen { strength, ..*pen };
            pen.line(&circle, line);
            pen.fill(&circle, Color32::YELLOW, 1);
            pen.picture(Vec2::ZERO, 50.0, &cover, 1);
        };
        let strongest = |mesh: &Mesh| {
            let inked = mesh.vertices.iter().map(|v| v.color);
            inked.max_by_key(|c| c.a()).expect("vertices")
        };
        // The page is blue.
        let [line, fill, under, picture] = &drawn(1.0, 0, |pen| paint(pen, 0.6))[..] else {
            panic!("four shapes");
        };
        assert_eq!(strongest(line), Color32::from_rgb(153, 153, 255));
        let mixed = Color32::from_rgb(153, 153, 102);
        assert_eq!(strongest(fill), with_alpha(mixed, FILL_ALPHA));
        // Nothing behind the cover shows, which can only be painted fainter.
        assert_eq!(strongest(under), Color32::BLUE);
        assert_eq!(under.calc_bounds(), picture.calc_bounds());
        assert_eq!(picture.texture_id, cover.id());
        assert_eq!(strongest(picture), with_alpha(Color32::WHITE, 0.6));
        // At full strength the shapes have their own colours.
        let [line, _, picture] = &drawn(1.0, 0, |pen| paint(pen, 1.0))[..] else {
            panic!("three shapes");
        };
        assert_eq!(
            (strongest(line), strongest(picture)),
            (Color32::WHITE, Color32::WHITE)
        );
    }

    #[test]
    fn what_travels_makes_its_way_once() {
        // The clouds in front, and the balloon after its three or the whale by its body, the
        // largest shape.
        let balloon = |meshes: &[Mesh]| meshes[3].calc_bounds().center().x;
        let whale = |meshes: &[Mesh]| {
            let widths = meshes.iter().map(|m| m.calc_bounds());
            let widest = widths.max_by(|a, b| a.width().total_cmp(&b.width()));
            widest.expect("whale").center().x - 13.0 * 1.15
        };
        type Place = fn(&[Mesh]) -> f32;
        let ways: [(usize, usize, Place, f32, f32); 2] =
            [(1, 3, balloon, 230.0, 750.0), (2, 2, whale, 330.0, 710.0)];
        for (number, clouds, place, from, to) in ways {
            for stay in [6.0, 60.0] {
                let at = |share: f32| {
                    let t = share * stay;
                    let paint = |pen: &Pen| (DOODLES[number].paint)(pen, t, share, &COLOURS);
                    let meshes = drawn(1.0, 0, paint);
                    let mut places = vec![place(&meshes)];
                    places.extend(meshes[..clouds].iter().map(|m| m.calc_bounds().center().x));
                    places
                };
                for share in [0.05, 0.3, 0.5, 0.8, 1.0] {
                    let way = lerp(from, to, share);
                    let there = at(share)[0];
                    assert!(
                        (there - way).abs() < 12.0,
                        "{number} {stay}: {there} for {way}"
                    );
                }
                // The clouds are where they are by the share alone, too.
                let (start, end) = (at(0.05), at(1.0));
                let ways: &[f32] = if number == 1 {
                    &[-312.0, -144.0, -456.0]
                } else {
                    &[96.0, -168.0]
                };
                for (i, way) in ways.iter().enumerate() {
                    let gone = end[i + 1] - start[i + 1];
                    assert!((gone - way * 0.95).abs() < 0.5, "{number} {stay}: {gone}");
                }
            }
        }
    }

    #[test]
    fn every_drawing_keeps_to_its_bounds() {
        for doodle in DOODLES {
            for stay in [5.0, 12.0, 40.0, 120.0] {
                for i in 0..=(stay * 10.0) as u32 {
                    let t = i as f32 / 10.0;
                    let paint = |pen: &Pen| (doodle.paint)(pen, t, t / stay, &COLOURS);
                    for mesh in drawn(1.0, (t * TREMBLES) as u32, paint) {
                        let bounds = mesh.calc_bounds();
                        assert!(doodle.bounds.contains_rect(bounds), "{t}: {bounds}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_drawing_is_left_out_where_it_would_be_tiny() {
        let size = Vec2::new(600.0, 600.0);
        assert_eq!(fit(size, Vec2::splat(600.0), 1080.0), Some(1.0));
        assert_eq!(fit(size, Vec2::new(300.0, 900.0), 1080.0), Some(0.5));
        assert_eq!(fit(size, Vec2::splat(3000.0), 1080.0), Some(1.25));
        assert_eq!(fit(size, Vec2::splat(3000.0), 540.0), Some(0.625));
        for area in [Vec2::new(200.0, 900.0), Vec2::new(900.0, -5.0), Vec2::ZERO] {
            assert_eq!(fit(size, area, 1080.0), None);
        }
    }

    #[test]
    fn kept_shapes_look_as_if_made_anew() {
        let cover = cover([80, 60]);
        let looks = [
            PLAIN,
            Look {
                origin: Pos2::new(217.3, -41.9),
                ..PLAIN
            },
            Look {
                turn: Rot2::from_angle(0.7),
                ..PLAIN
            },
            Look {
                scale: 0.83,
                ..PLAIN
            },
            Look {
                alpha: 0.4,
                strength: QUIET,
                ..PLAIN
            },
        ];
        // Each frame draws from what the one before it left, also where that was another drawing.
        let mut kept = Kept::default();
        for doodle in DOODLES {
            for cover in [None, Some(&cover)] {
                let colours = Colours { cover, ..COLOURS };
                // The drawing draws itself in the first two runs. Each goes over two trembles.
                for from in [0.05, 1.1, 7.0, 31.0] {
                    for i in 0..24 {
                        let t = from + i as f32 / 60.0;
                        let paint = |pen: &Pen| (doodle.paint)(pen, t, t / 40.0, &colours);
                        // Mostly the first look, and all of them one after another now and then.
                        let count = if i % 7 == 3 { looks.len() } else { 1 };
                        for (n, look) in looks.iter().enumerate().take(count) {
                            let look = Look {
                                frame: (t * TREMBLES) as u32,
                                ..*look
                            };
                            let shown = drawn_after(&mut kept, look, paint);
                            let anew = drawn_after(&mut Kept::default(), look, paint);
                            assert!(to_the_bit(&shown) == to_the_bit(&anew), "look {n} at {t}");
                        }
                    }
                }
            }
        }
    }

    /// The only geometry kept.
    fn only(kept: &Kept) -> &Arc<Geometry> {
        assert_eq!(kept.len(), 1);
        kept.values().next().expect("geometry")
    }

    /// A line or a filling as it is drawn in a frame.
    #[derive(Clone)]
    struct Shot {
        look: Look,
        points: Vec<Vec2>,
        closed: bool,
        line: Line,
        draw: fn(&Pen, &Path, Line),
    }

    impl Shot {
        /// The shot after a change.
        fn with(&self, change: impl Fn(&mut Self)) -> Self {
            let mut shot = self.clone();
            change(&mut shot);
            shot
        }

        /// Paints it after a frame that has left `kept`.
        fn paint(&self, kept: &mut Kept) -> Vec<Mesh> {
            let path = Path {
                points: self.points.clone(),
                closed: self.closed,
            };
            drawn_after(kept, self.look, |pen| (self.draw)(pen, &path, self.line))
        }

        /// Whether it is painted with the geometry of `before`, which it follows. Either way it
        /// must look as it does by itself.
        fn reuses(&self, before: &Self) -> bool {
            let mut kept = Kept::default();
            before.paint(&mut kept);
            let geometry = Arc::clone(only(&kept));
            let shown = self.paint(&mut kept);
            assert_eq!(shown.len(), 1);
            assert!(to_the_bit(&shown) == to_the_bit(&self.paint(&mut Kept::default())));
            Arc::ptr_eq(&geometry, only(&kept))
        }

        /// Shots that differ from it in one of the things every geometry depends on.
        fn others(&self) -> Vec<(&'static str, Self)> {
            vec![
                ("across", self.with(|s| s.points[1].x += 0.01)),
                ("down", self.with(|s| s.points[1].y += 0.01)),
                ("fewer points", self.with(|s| s.points.truncate(7))),
                ("closed", self.with(|s| s.closed = !s.closed)),
                ("seed", self.with(|s| s.line.seed += 1)),
                ("frame", self.with(|s| s.look.frame += 1)),
                ("scale", self.with(|s| s.look.scale = 1.01)),
                ("pixels", self.with(|s| s.look.pixels = 1.5)),
            ]
        }

        /// Shots at another place, with pixels as large as before in units of the drawing.
        fn moved(&self) -> Vec<(&'static str, Self)> {
            vec![
                ("across", self.with(|s| s.look.origin.x += 217.3)),
                ("down", self.with(|s| s.look.origin.y -= 41.9)),
                ("turn", self.with(|s| s.look.turn = Rot2::from_angle(0.7))),
                (
                    "scale",
                    self.with(|s| (s.look.scale, s.look.pixels) = (0.5, 2.0)),
                ),
            ]
        }

        /// The shot in another ink, page and opacity.
        fn recoloured(&self) -> Self {
            self.with(|s| {
                s.line.colour = Color32::GREEN;
                (s.look.page, s.look.alpha, s.look.strength) = (Color32::GRAY, 0.4, QUIET);
            })
        }
    }

    #[test]
    fn a_line_is_kept_until_something_it_depends_on_changes() {
        let line = Shot {
            look: PLAIN,
            points: Path::arc(Vec2::ZERO, 60.0, 0.0, 4.0).points,
            closed: false,
            line: Line {
                drawn: 0.8,
                ..Line::new(6.0, INK, 3)
            },
            draw: |pen, path, line| pen.line(path, line),
        };
        assert!(line.reuses(&line) && line.recoloured().reuses(&line));
        assert!(line.with(|s| s.line.alpha = 0.5).reuses(&line));
        for (what, moved) in line.moved() {
            assert!(moved.reuses(&line), "{what}");
        }
        let mut others = line.others();
        others.push(("width", line.with(|s| s.line.width = 6.1)));
        others.push(("drawn", line.with(|s| s.line.drawn = 0.81)));
        for (what, other) in others {
            assert!(!other.reuses(&line), "{what}");
        }
    }

    #[test]
    fn a_filling_is_kept_until_something_it_depends_on_changes() {
        // All of the outline of the first one is visible from its middle, unlike the second's.
        for (path, is_seen) in [(Path::circle(Vec2::ZERO, 60.0), true), (tail(20.0), false)] {
            let filling = Shot {
                look: PLAIN,
                points: path.points,
                closed: path.closed,
                line: Line::new(6.0, INK, 3),
                draw: |pen, path, line| pen.fill(path, line.colour, line.seed),
            };
            assert!(filling.reuses(&filling) && filling.recoloured().reuses(&filling));
            for (what, other) in filling.others() {
                assert!(!other.reuses(&filling), "{what}, {is_seen}");
            }
            // The triangles of the second one are cut from places on the page.
            for (what, moved) in filling.moved() {
                assert_eq!(moved.reuses(&filling), is_seen, "{what}");
            }
            // Turns with the same cosine, and with the same sine.
            for angles in [[0.7, -0.7], [PI / 2.0 + 1e-3, PI / 2.0 - 1e-3]] {
                let turned = |angle| filling.with(|s| s.look.turn = Rot2::from_angle(angle));
                let [first, second] = angles.map(turned);
                assert_eq!(second.reuses(&first), is_seen, "{angles:?}");
            }
        }
    }

    #[test]
    fn a_line_and_a_filling_of_a_path_are_kept_apart() {
        let circle = Path::circle(Vec2::ZERO, 60.0);
        let line = Line::new(6.0, INK, 3);
        let mut kept = Kept::default();
        for _ in 0..2 {
            let solid = drawn_after(&mut kept, PLAIN, |pen| pen.solid(&circle, line));
            assert_eq!(kept.len(), 2);
            let filling = drawn(1.0, 0, |pen| pen.fill(&circle, INK, 3));
            let line = drawn(1.0, 0, |pen| pen.line(&circle, line));
            assert!(to_the_bit(&solid) == to_the_bit(&[filling, line].concat()));
            // The outer half of the corners is clear, for the soft edges.
            for mesh in &solid {
                let clear = mesh.vertices.iter().filter(|v| v.color.a() == 0);
                assert_eq!(clear.count(), mesh.vertices.len() / 2);
            }
        }
        drawn(1.0, 0, |pen| {
            let [line, filling] = [Part::Line, Part::Filling].map(|p| pen.key(p, &circle, 3));
            assert_ne!(line.finish(), filling.finish());
        });
    }

    #[test]
    fn a_picture_leaves_nothing_of_itself_in_what_is_kept() {
        let covers = [cover([160, 80]), cover([60, 90])];
        let circle = Path::circle(Vec2::ZERO, 50.0);
        let faint = Look {
            strength: QUIET,
            ..PLAIN
        };
        let picture = |pen: &Pen, cover| pen.picture(Vec2::ZERO, 50.0, cover, 1);
        let mut kept = Kept::default();
        for _ in 0..2 {
            let shown = drawn_after(&mut kept, faint, |pen| {
                covers.iter().for_each(|cover| picture(pen, cover));
                pen.fill(&circle, Color32::YELLOW, 1);
            });
            assert_eq!((shown.len(), kept.len()), (5, 1));
            let alone = |draw: &dyn Fn(&Pen)| drawn_after(&mut Kept::default(), faint, draw);
            let mut anew: Vec<_> = covers
                .iter()
                .flat_map(|cover| alone(&|pen| picture(pen, cover)))
                .collect();
            anew.extend(alone(&|pen| pen.fill(&circle, Color32::YELLOW, 1)));
            assert!(to_the_bit(&shown) == to_the_bit(&anew));
            // The page beneath the cover has no texture.
            for mesh in [&shown[0], &shown[2], &shown[4]] {
                assert_eq!(mesh.texture_id, egui::TextureId::default());
                let is_plain = |v: &egui::epaint::Vertex| v.uv == egui::epaint::WHITE_UV;
                assert!(mesh.vertices.iter().all(is_plain));
            }
        }
    }

    #[test]
    fn a_shape_that_would_not_be_seen_is_not_made() {
        let circle = Path::circle(Vec2::ZERO, 60.0);
        let of = |width: f32, alpha: f32, drawn: f32| Line {
            alpha,
            drawn,
            ..Line::new(width, INK, 3)
        };
        // How many shapes are painted and kept by a pen of this opacity.
        let count = |alpha: f32, draw: &dyn Fn(&Pen)| {
            let mut kept = Kept::default();
            let shapes = drawn_after(&mut kept, Look { alpha, ..PLAIN }, draw);
            (shapes.len(), kept.len())
        };
        let line = |pen: f32, line: Line| count(pen, &|pen| pen.line(&circle, line));
        let below = FAINTEST.next_down();
        for drawn in [0.0, -0.0, -0.5] {
            assert_eq!(line(1.0, of(6.0, 1.0, drawn)), (0, 0), "{drawn}");
        }
        assert_eq!(line(1.0, of(6.0, 1.0, 1e-3)), (1, 1));
        // By the pen, by the line, and by a width of a part of a pixel.
        for (faintest, is_painted) in [(below, 0), (FAINTEST, 1)] {
            let expected = (is_painted, is_painted);
            assert_eq!(line(faintest, of(6.0, 1.0, 1.0)), expected);
            assert_eq!(line(1.0, of(6.0, faintest, 1.0)), expected);
            assert_eq!(line(1.0, of(faintest, 1.0, 1.0)), expected);
            let fill = |pen: &Pen| pen.fill(&circle, INK, 3);
            assert_eq!(count(faintest, &fill), expected);
        }
        // Nor is anything painted of a path that leads nowhere.
        for points in [vec![], vec![Vec2::ZERO], vec![Vec2::ZERO; 2]] {
            for closed in [false, true] {
                let points = points.clone();
                let path = Path { points, closed };
                let paint = |pen: &Pen| pen.solid(&path, of(6.0, 1.0, 1.0));
                assert_eq!(count(1.0, &paint).0, 0);
            }
        }
    }

    /// The meshes of the drawings that are painted in one frame, each for a time in its stay of
    /// 40 seconds and in an area, and what is kept after it.
    fn painted(ctx: &egui::Context, drawings: &[(usize, f64, Rect)]) -> (Vec<Mesh>, Kept) {
        let mut output = ctx.run_ui(Default::default(), |ui| {
            for (doodle, now, area) in drawings {
                let now = std::time::Duration::from_secs_f64(*now);
                let player = PlayerState::snapshot(song(1), now, PlayState::Paused);
                let stay = Stay::before(40.0 + APPEARS + CLEAR, *doodle).expect("stay");
                paint(ui.painter(), *area, 1080.0, &view(&player), stay, 1.0);
            }
        });
        output.textures_delta.clear();
        (meshes(output.shapes), kept_in(ctx))
    }

    /// What the last drawing has left.
    fn kept_in(ctx: &egui::Context) -> Kept {
        let kept = ctx.data(|d| d.get_temp(Id::unique(KEPT_SHAPES)));
        kept.unwrap_or_default()
    }

    fn view(player: &PlayerState) -> View<'_> {
        View {
            player,
            art: Default::default(),
            next_cover: None,
            show_clock: false,
            lyrics_enabled: true,
            lyrics: encore::lyrics::LyricsState::Loading,
            singers: None,
            notes: None,
            notes_missing: false,
            now: Default::default(),
            capture: false,
            motion: true,
            artist_bg: false,
            tint: true,
            skip_buttons: false,
            lyrics_align: crate::config::LyricsAlign::Left,
            lyrics_flow: crate::config::LyricsFlow::Stacked,
            lyrics_writing: crate::config::LyricsWriting::Ahead,
            sizes: crate::ui::TextSizes::default(),
            up_next_size: 1.0,
        }
    }

    const AREA: Rect = Rect::from_min_max(Pos2::new(40.0, 30.0), Pos2::new(1100.0, 1010.0));

    #[test]
    fn shapes_are_kept_from_one_frame_to_the_next_only() {
        let ctx = egui::Context::default();
        let keys = |kept: &Kept| {
            let mut keys: Vec<_> = kept.keys().copied().collect();
            keys.sort_unstable();
            keys
        };
        for i in 0..120 {
            // One after another, each for two trembles and a little of a third.
            let (doodle, t) = ((i / 22) % DOODLES.len(), 7.0 + i as f64 / 60.0);
            let place = AREA.translate(Vec2::new(i as f32 * 0.3, 0.0));
            let before = kept_in(&ctx);
            let (shown, kept) = painted(&ctx, &[(doodle, t, place)]);
            let (anew, used) = painted(&egui::Context::default(), &[(doodle, t, place)]);
            assert!(to_the_bit(&shown) == to_the_bit(&anew), "frame {i}");
            assert_eq!(keys(&kept), keys(&used), "frame {i}");
            for (key, geometry) in &kept {
                if let Some(before) = before.get(key) {
                    assert!(Arc::ptr_eq(before, geometry), "frame {i}");
                }
            }
            // The next frame of the same tremble.
            if i % 22 > 0 && ((t - APPEARS) * 6.0).fract() > 0.2 {
                let taken_over = kept.keys().filter(|key| before.contains_key(key));
                assert!(taken_over.count() * 2 > kept.len(), "frame {i}");
            }
        }
    }

    #[test]
    fn a_drawing_that_is_left_out_or_follows_another_leaves_the_right_shapes() {
        let ctx = egui::Context::default();
        let tiny = Rect::from_min_size(Pos2::ZERO, Vec2::splat(50.0));
        let (whale, balloon) = ((2, 7.0, AREA), (1, 7.0, AREA));
        let alone = |drawing| painted(&egui::Context::default(), &[drawing]);
        // Its time has not come, or there is no room for it.
        for left_out in [(2, 0.1, AREA), (2, 7.0, tiny)] {
            assert!(!painted(&ctx, &[whale]).1.is_empty());
            let (shown, kept) = painted(&ctx, &[left_out]);
            assert!(shown.is_empty() && kept.is_empty());
            let (shown, _) = painted(&ctx, &[whale]);
            assert!(to_the_bit(&shown) == to_the_bit(&alone(whale).0));
        }
        // Two in one frame.
        let (shown, kept) = painted(&ctx, &[whale, balloon]);
        let both = [alone(whale).0, alone(balloon).0].concat();
        assert!(to_the_bit(&shown) == to_the_bit(&both));
        assert_eq!(kept.len(), alone(balloon).1.len());
    }
}
