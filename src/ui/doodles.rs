//! Small drawings that move, as if drawn by hand frame by frame, for the parts of the Handwritten
//! page that would be empty. Each is a function that paints itself for its own time and an entry
//! in [`DOODLES`]. The same time gives the same shapes, so they follow the playback position like
//! the writing.

use std::collections::hash_map::DefaultHasher;
use std::f32::consts::{PI, TAU};
use std::hash::{Hash, Hasher};

use egui::emath::Rot2;
use egui::{Color32, Id, Mesh, Painter, Pos2, Rect, Vec2};

use super::handwritten::{add_grid, keep_writing, mark_colour, noise, page_colour, ramp, INK};
use super::widgets::lerp;
use super::{with_alpha, View};
use crate::player::SongInfo;

/// Shorter side of the window whose points are the units drawings are made in.
const CANVAS: f32 = 1080.0;
/// Smallest and largest scale of a drawing in such a window.
const MIN_SCALE: f32 = 0.35;
const MAX_SCALE: f32 = 1.25;

/// Seconds into the song when a drawing appears before the first line, how long before that line
/// is written it is gone, how long it takes to fade out, and the shortest time it is worth
/// showing for.
const APPEARS: f64 = 0.4;
const CLEAR: f64 = 0.3;
const FADE_OUT: f64 = 0.9;
const MIN_STAY: f64 = 5.0;
/// Seconds to appear without motion, and the moment a drawing stands still at.
const STILL_FADE: f64 = 0.6;
const STILL: (f32, f32) = (6.0, 0.5);
/// Seconds by the clock for a drawing to come and go where the position is not the reason.
const COMES: f32 = 0.6;
const GOES: f32 = 0.35;

/// How often a second the lines tremble, and how far a point moves.
const TREMBLES: f32 = 6.0;
const TREMBLE: f32 = 1.5;
/// Opacity of a filled shape relative to its outline.
const FILL_ALPHA: f32 = 0.9;
/// How far a line reaches at most towards the inside of a bend, relative to its radius.
const INSIDE: f32 = 0.6;
/// Opacity below which nothing would be seen.
const FAINTEST: f32 = 0.01;
/// Parts of a curve from one point of a path to the next, and of a line's round end.
const CURVE_STEPS: usize = 6;
const CAP_STEPS: u32 = 8;

/// A drawing. Lengths are in points of a window with a shorter side of [`CANVAS`].
struct Doodle {
    /// Holds everything the drawing paints, however long it stays.
    bounds: Rect,
    /// Paints it for the seconds since it appeared, which pace what turns and trembles, and the
    /// share of its stay that has passed, which paces what travels across it.
    paint: fn(&Pen, f32, f32, &Colours),
}

static DOODLES: &[Doodle] = &[Doodle {
    bounds: Rect::from_min_max(Pos2::new(200.0, 245.0), Pos2::new(860.0, 840.0)),
    paint: record_player,
}];

/// The colours drawings are made of: the writing's, the highlighter's and the page's.
struct Colours {
    ink: Color32,
    mark: Color32,
    page: Color32,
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

/// When a drawing is on the page, in seconds into the song.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stay {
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
            doodle,
            from: APPEARS,
            until,
        })
    }

    fn contains(self, now: f64) -> bool {
        (self.from..self.until).contains(&now)
    }

    /// The seconds and the share of the stay that have passed at `now`, and the drawing's opacity.
    /// It draws itself as it appears; without `motion` it fades in as it stands.
    fn at(self, now: f64, motion: bool) -> Option<((f32, f32), f32)> {
        if !self.contains(now) {
            return None;
        }
        let left = 1.0 - ramp(now, self.until - FADE_OUT, FADE_OUT);
        if !motion {
            return Some((STILL, left * ramp(now, self.from, STILL_FADE)));
        }
        let seconds = now - self.from;
        let share = seconds / (self.until - self.from);
        Some(((seconds as f32, share as f32), left))
    }
}

/// The stay on show in one place of the page, and how far it has faded in by the clock.
#[derive(Clone, Copy)]
struct Showing {
    song: u64,
    stay: Option<Stay>,
    /// From 0 to 1.
    level: f32,
    /// Whether it was coming or staying in the last frame, rather than going, and the time then.
    stays: bool,
    time: f64,
}

/// The stay to show at `now` seconds into the song in the place `id` stands for, and its opacity,
/// when `wanted` is the one that belongs there. When that changes in the middle of a stay, the
/// old one fades out by the clock before the new one fades in. A song's drawing never fades into
/// another song.
pub(super) fn showing(
    ctx: &egui::Context,
    id: Id,
    song: &SongInfo,
    wanted: Option<Stay>,
    now: f64,
) -> Option<(Stay, f32)> {
    let (time, song) = (ctx.input(|i| i.time), song_key(song));
    let on_show = |stay: Option<Stay>| stay.is_some_and(|s| s.contains(now));
    let before = ctx.data(|d| d.get_temp::<Showing>(id));
    let mut showing = before.filter(|s| s.song == song).unwrap_or(Showing {
        song,
        stay: wanted,
        level: 1.0,
        stays: true,
        time,
    });
    let stays = showing.stay == wanted;
    // The frame before a change may be long ago.
    if stays == showing.stays {
        let step = (time - showing.time).max(0.0) as f32;
        showing.level += if stays { step / COMES } else { -step / GOES };
        showing.level = showing.level.clamp(0.0, 1.0);
    }
    showing.stays = stays;
    showing.time = time;
    if !stays && (showing.level == 0.0 || !on_show(showing.stay)) {
        showing.stay = wanted;
        showing.stays = true;
        // One that is still to appear does so by itself.
        showing.level = if on_show(wanted) { 0.0 } else { 1.0 };
    }
    ctx.data_mut(|d| d.insert_temp(id, showing));
    let stay = showing.stay.filter(|s| s.contains(now))?;
    if showing.level < 1.0 || !showing.stays {
        ctx.request_repaint();
    }
    Some((stay, smooth(showing.level)))
}

/// Paints the drawing of a stay for the playback position in the middle of `area`, at opacity
/// `alpha`. `unit` is the window's shorter side. It is left out where there is no room for it.
pub(super) fn paint(painter: &Painter, area: Rect, unit: f32, view: &View, stay: Stay, alpha: f32) {
    let doodle = &DOODLES[stay.doodle];
    let now = view.player.elapsed().as_secs_f64();
    let Some(((seconds, share), shown)) = stay.at(now, view.motion) else {
        return;
    };
    let Some(scale) = fit(doodle.bounds.size(), area.size(), unit) else {
        return;
    };
    keep_writing(painter, view);
    let pen = Pen {
        painter,
        origin: area.center() - doodle.bounds.center().to_vec2() * scale,
        turn: Rot2::IDENTITY,
        scale,
        alpha: alpha * shown,
        frame: (seconds * TREMBLES).floor() as u32,
    };
    let colours = Colours {
        ink: INK,
        mark: mark_colour(view),
        page: page_colour(view),
    };
    (doodle.paint)(&pen, seconds, share, &colours);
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
        // Each point with its distance from the still curve.
        let point = |i: usize| (points[i % n], TREMBLE * noise(seed, (i % n) as i32));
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
            for k in 0..CURVE_STEPS + usize::from(i == last) {
                let t = k as f32 / CURVE_STEPS as f32;
                let (u, v, w) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
                let along = ((c.0 - a.0) * (1.0 - t) + (b.0 - c.0) * t).normalized();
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

/// Draws at a place, size, lean and opacity. Every shape is a mesh of its own, with edges one
/// pixel soft.
#[derive(Clone, Copy)]
struct Pen<'a> {
    painter: &'a Painter,
    origin: Pos2,
    turn: Rot2,
    /// Points a unit of the drawing takes.
    scale: f32,
    alpha: f32,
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

    fn place(&self, at: Vec2) -> Pos2 {
        self.origin + self.turn * (at * self.scale)
    }

    /// Half a pixel in units of the drawing.
    fn half_pixel(&self) -> f32 {
        0.5 / (self.painter.pixels_per_point() * self.scale)
    }

    /// Draws a line along `path` with round ends. No part of it lies over another, so it has one
    /// opacity all along.
    fn line(&self, path: &Path, line: Line) {
        let mut spots = path.trace(line.seed, self.frame);
        let whole = spots.last().map_or(0.0, |s| s.way);
        cut(&mut spots, whole * line.drawn);
        let (half, soft) = (line.width / 2.0, self.half_pixel());
        // Lines thinner than a pixel are fainter instead.
        let ink = self.alpha * line.alpha * (half / soft).min(1.0);
        if line.drawn <= 0.0 || ink < FAINTEST || spots.len() < 2 {
            return;
        }
        let colour = with_alpha(line.colour, ink);
        let (inner, outer) = ((half - soft).max(0.0), half.max(soft) + soft);
        let mut mesh = Mesh::default();
        for (spot, [left, right]) in spots.iter().zip(room_beside(&spots)) {
            let mut add = |aside: f32, colour: Color32| {
                let at = spot.at + spot.along.rot90() * aside;
                mesh.colored_vertex(self.place(at), colour);
            };
            add(-outer.min(left), Color32::TRANSPARENT);
            add(-inner.min(left), colour);
            add(inner.min(right), colour);
            add(outer.min(right), Color32::TRANSPARENT);
        }
        add_grid(&mut mesh, 0, spots.len() as u32 - 1, 3);

        // The ends of a line that closes grow flat as they meet.
        let reach = match path.closed {
            true => whole * (1.0 - line.drawn.min(1.0)) / 2.0,
            false => f32::INFINITY,
        };
        if reach > 0.0 {
            let (first, last) = (spots[0], spots[spots.len() - 1]);
            for (at, out) in [(first.at, -first.along), (last.at, last.along)] {
                self.add_cap(&mut mesh, at, out, [inner, outer], reach, colour);
            }
        }
        self.painter.add(mesh);
    }

    /// Adds the round end of a line that ends at `at` in the direction `out`, reaching no
    /// further than `reach`.
    fn add_cap(
        &self,
        mesh: &mut Mesh,
        at: Vec2,
        out: Vec2,
        [inner, outer]: [f32; 2],
        reach: f32,
        colour: Color32,
    ) {
        let base = mesh.vertices.len() as u32;
        for i in 0..=CAP_STEPS {
            let round = Vec2::angled(PI * i as f32 / CAP_STEPS as f32);
            for (radius, colour) in [(inner, colour), (outer, Color32::TRANSPARENT)] {
                let aside = out.rot90() * round.x * radius;
                let ahead = out * round.y * radius.min(reach);
                mesh.colored_vertex(self.place(at + aside + ahead), colour);
            }
        }
        add_grid(mesh, base, CAP_STEPS, 1);
        for i in 1..CAP_STEPS {
            mesh.add_triangle(base, base + 2 * i, base + 2 * i + 2);
        }
    }

    /// Fills `path`, whose whole outline has to be visible from its middle, up to the middle of
    /// the line drawn along it with the same `seed`.
    fn fill(&self, path: &Path, colour: Color32, seed: u32) {
        let mut spots = path.trace(seed, self.frame);
        if path.closed {
            // The start again.
            spots.pop();
        }
        if spots.len() < 3 || self.alpha < FAINTEST {
            return;
        }
        let count = spots.len();
        let middle = spots.iter().fold(Vec2::ZERO, |sum, s| sum + s.at) / count as f32;
        // Positive when the curve runs around with its left side out.
        let around = |i: usize| {
            let (a, b) = (spots[i].at - middle, spots[(i + 1) % count].at - middle);
            a.x * b.y - a.y * b.x
        };
        let out = (0..count).map(around).sum::<f32>().signum();
        let colour = with_alpha(colour, self.alpha * FILL_ALPHA);
        let soft = self.half_pixel();
        let mut mesh = Mesh::default();
        for spot in spots.iter().chain(&spots[..1]) {
            let aside = spot.along.rot90() * out * soft;
            mesh.colored_vertex(self.place(spot.at - aside), colour);
            mesh.colored_vertex(self.place(spot.at + aside), Color32::TRANSPARENT);
        }
        let count = count as u32;
        add_grid(&mut mesh, 0, count, 1);
        let centre = mesh.vertices.len() as u32;
        mesh.colored_vertex(self.place(middle), colour);
        for i in 0..count {
            mesh.add_triangle(centre, 2 * i, 2 * i + 2);
        }
        self.painter.add(mesh);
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

/// How far a line may reach to the left and right of each spot of a curve without folding over
/// itself where the curve bends that way.
fn room_beside(spots: &[Spot]) -> Vec<[f32; 2]> {
    let mut room = vec![[f32::INFINITY; 2]; spots.len()];
    for (i, pair) in spots.windows(2).enumerate() {
        let ahead = pair[1].at - pair[0].at;
        let bend = (pair[1].along - pair[0].along).rot90().dot(ahead);
        let radius = ahead.length_sq() / bend.abs().max(f32::EPSILON);
        let side = usize::from(bend < 0.0);
        for room in &mut room[i..i + 2] {
            room[side] = room[side].min(radius * INSIDE);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::Origin;
    use egui::Shape;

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

    /// The meshes `draw` paints with a pen of this `scale`.
    fn drawn(scale: f32, frame: u32, draw: impl Fn(&Pen)) -> Vec<Mesh> {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            draw(&Pen {
                painter: ui.painter(),
                origin: Pos2::ZERO,
                turn: Rot2::IDENTITY,
                scale,
                alpha: 1.0,
                frame,
            });
        });
        output.textures_delta.clear();
        let mesh = |shape: egui::epaint::ClippedShape| match shape.shape {
            Shape::Mesh(mesh) => Some(mesh.as_ref().clone()),
            _ => None,
        };
        output.shapes.into_iter().filter_map(mesh).collect()
    }

    const COLOURS: Colours = Colours {
        ink: Color32::WHITE,
        mark: Color32::YELLOW,
        page: Color32::BLUE,
    };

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
        let triangles = triangles(mesh);
        triangles.iter().all(|([a, b, c], _)| {
            let middle = (a.to_vec2() + b.to_vec2() + c.to_vec2()) / 3.0;
            layers(&triangles, middle.to_pos2()) <= 1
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

    #[test]
    fn no_shape_of_a_drawing_has_darker_spots() {
        for i in 0..40 {
            let t = i as f32 * 0.31;
            for doodle in DOODLES {
                let paint = |pen: &Pen| (doodle.paint)(pen, t, t / 12.4, &COLOURS);
                for (n, mesh) in drawn(1.0, i, paint).iter().enumerate() {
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
}
