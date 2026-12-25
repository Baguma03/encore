//! The panels' icons, drawn as vectors on a grid of 24: outlines in one stroke weight with round
//! ends and corners, and filled shapes for the transport.
//!
//! The middle of an icon is put on the middle of a pixel. Straight lines whose distance from it is
//! a multiple of 4/3 units are then crisp at 18 points, the size of the icons on controls.

use std::f32::consts::TAU;

use egui::emath::Rot2;
use egui::epaint::Mesh;
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2};

/// Units along the side of an icon's box.
const GRID: f32 = 24.0;
/// Thickness of the outlines in units, and the least in points, which keeps small icons clear.
const STROKE: f32 = 1.75;
const MIN_STROKE: f32 = 1.0;
/// Corner radius of straight lines that meet, and of the filled shapes, in units.
const JOINT: f32 = 0.8;
const SOFT: f32 = 1.6;
/// Line segments of a full turn, of a rounded corner and of a round end.
const TURN_STEPS: f32 = 48.0;
const CORNER_STEPS: usize = 6;
const END_STEPS: usize = 4;

/// A point on the grid, y pointing down.
type Point = [f32; 2];

const SPEAKER: [Point; 6] = [
    [4.0, 9.33],
    [7.25, 9.33],
    [12.0, 5.33],
    [12.0, 18.67],
    [7.25, 14.67],
    [4.0, 14.67],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    // Pages, besides the lyrics.
    /// A house.
    Home,
    /// A screen.
    Display,
    /// An arrow out of a tray.
    Export,
    /// A keyboard.
    Shortcuts,
    About,
    // Actions.
    Fullscreen,
    LeaveFullscreen,
    Quit,
    Menu,
    Cross,
    Minus,
    Plus,
    /// An arrow onto a line: fill a field.
    Fill,
    Copy,
    Trash,
    Timer,
    /// A page of lines.
    Lyrics,
    // Playback.
    Play,
    Pause,
    Previous,
    Next,
    /// A note.
    Song,
    Shuffle,
    Repeat,
    /// A speaker without a sound.
    Muted,
    // Settings.
    /// A moon.
    Theme,
    Clock,
    /// An outline of the next-song button.
    SkipButtons,
    /// The mouse cursor.
    Cursor,
    Style,
    Size,
    Alignment,
    Flow,
    Writing,
    Motion,
    ArtistBackground,
    AlbumColours,
    GeniusNotes,
    Audio,
    Quality,
    Stretch,
}

impl Icon {
    #[cfg(test)]
    pub const ALL: [Icon; 41] = [
        Icon::Home,
        Icon::Display,
        Icon::Export,
        Icon::Shortcuts,
        Icon::About,
        Icon::Fullscreen,
        Icon::LeaveFullscreen,
        Icon::Quit,
        Icon::Menu,
        Icon::Cross,
        Icon::Minus,
        Icon::Plus,
        Icon::Fill,
        Icon::Copy,
        Icon::Trash,
        Icon::Timer,
        Icon::Lyrics,
        Icon::Play,
        Icon::Pause,
        Icon::Previous,
        Icon::Next,
        Icon::Song,
        Icon::Shuffle,
        Icon::Repeat,
        Icon::Muted,
        Icon::Theme,
        Icon::Clock,
        Icon::SkipButtons,
        Icon::Cursor,
        Icon::Style,
        Icon::Size,
        Icon::Alignment,
        Icon::Flow,
        Icon::Writing,
        Icon::Motion,
        Icon::ArtistBackground,
        Icon::AlbumColours,
        Icon::GeniusNotes,
        Icon::Audio,
        Icon::Quality,
        Icon::Stretch,
    ];

    /// Paints the icon in `color` on the square `rect`.
    pub fn paint(self, painter: &Painter, rect: Rect, color: Color32) {
        let unit = rect.width() / GRID;
        let ppp = painter.pixels_per_point();
        let middle = rect.center().to_vec2() * ppp;
        let middle = (middle.floor() + Vec2::splat(0.5)) / ppp;
        let pen = Pen {
            painter,
            origin: middle.to_pos2() - Vec2::splat(GRID / 2.0 * unit),
            unit,
            stroke: Stroke::new((STROKE * unit).max(MIN_STROKE), color),
            blur: 1.0 / ppp,
        };
        match self {
            Icon::Home => {
                let house = [
                    [4.0, 10.0],
                    [12.0, 3.33],
                    [20.0, 10.0],
                    [20.0, 20.0],
                    [4.0, 20.0],
                ];
                pen.outline(&house, 2.5);
                pen.line(&[[12.0, 14.67], [12.0, 20.0]]);
            }
            Icon::Display => {
                pen.frame([2.67, 4.0], [21.33, 16.0], 3.0);
                pen.line(&[[12.0, 16.0], [12.0, 20.0]]);
                pen.line(&[[8.0, 20.0], [16.0, 20.0]]);
            }
            Icon::Export => {
                pen.bent(
                    &[[4.0, 14.0], [4.0, 20.0], [20.0, 20.0], [20.0, 14.0]],
                    2.75,
                );
                pen.line(&[[12.0, 15.0], [12.0, 4.5]]);
                pen.line(&[[7.75, 8.25], [12.0, 4.0], [16.25, 8.25]]);
            }
            Icon::Shortcuts => {
                pen.frame([2.67, 5.33], [21.33, 18.67], 3.0);
                for x in [6.67, 10.22, 13.78, 17.33] {
                    pen.dot([x, 9.33]);
                }
                pen.line(&[[8.0, 14.67], [16.0, 14.67]]);
            }
            Icon::About => {
                pen.circle([12.0, 12.0], 8.67);
                pen.line(&[[12.0, 11.33], [12.0, 16.0]]);
                pen.dot([12.0, 8.0]);
            }
            Icon::Fullscreen => {
                pen.bent(&[[4.0, 9.33], [4.0, 4.0], [9.33, 4.0]], 2.0);
                pen.bent(&[[14.67, 4.0], [20.0, 4.0], [20.0, 9.33]], 2.0);
                pen.bent(&[[20.0, 14.67], [20.0, 20.0], [14.67, 20.0]], 2.0);
                pen.bent(&[[9.33, 20.0], [4.0, 20.0], [4.0, 14.67]], 2.0);
            }
            Icon::LeaveFullscreen => {
                pen.bent(&[[9.33, 4.0], [9.33, 9.33], [4.0, 9.33]], 2.0);
                pen.bent(&[[20.0, 9.33], [14.67, 9.33], [14.67, 4.0]], 2.0);
                pen.bent(&[[14.67, 20.0], [14.67, 14.67], [20.0, 14.67]], 2.0);
                pen.bent(&[[4.0, 14.67], [9.33, 14.67], [9.33, 20.0]], 2.0);
            }
            Icon::Quit => {
                pen.arc([12.0, 13.0], 7.5, [-0.13, 0.63]);
                pen.line(&[[12.0, 3.75], [12.0, 11.5]]);
            }
            Icon::Menu => {
                for y in [6.67, 12.0, 17.33] {
                    pen.line(&[[4.0, y], [20.0, y]]);
                }
            }
            Icon::Cross => {
                pen.line(&[[6.67, 6.67], [17.33, 17.33]]);
                pen.line(&[[6.67, 17.33], [17.33, 6.67]]);
            }
            Icon::Minus => pen.line(&[[5.33, 12.0], [18.67, 12.0]]),
            Icon::Plus => {
                pen.line(&[[5.33, 12.0], [18.67, 12.0]]);
                pen.line(&[[12.0, 5.33], [12.0, 18.67]]);
            }
            Icon::Fill => {
                pen.line(&[[5.33, 20.0], [18.67, 20.0]]);
                pen.line(&[[18.0, 4.67], [8.4, 14.27]]);
                pen.line(&[[8.0, 8.0], [8.0, 14.67], [14.67, 14.67]]);
            }
            Icon::Copy => {
                pen.frame([9.33, 9.33], [20.0, 20.0], 2.75);
                let back = [
                    [6.0, 14.67],
                    [4.0, 14.67],
                    [4.0, 4.0],
                    [14.67, 4.0],
                    [14.67, 6.0],
                ];
                pen.bent(&back, 2.75);
            }
            Icon::Trash => {
                pen.line(&[[4.0, 6.67], [20.0, 6.67]]);
                let handle = [[9.33, 6.67], [9.33, 4.0], [14.67, 4.0], [14.67, 6.67]];
                pen.bent(&handle, 1.25);
                let bin = [[5.75, 6.67], [6.75, 20.0], [17.25, 20.0], [18.25, 6.67]];
                pen.bent(&bin, 2.5);
            }
            Icon::Timer => {
                pen.circle([12.0, 13.33], 6.67);
                pen.line(&[[12.0, 13.33], [12.0, 10.0]]);
                pen.line(&[[9.75, 4.0], [14.25, 4.0]]);
            }
            Icon::Lyrics => {
                pen.frame([5.33, 4.0], [18.67, 20.0], 3.0);
                pen.line(&[[9.0, 8.0], [15.0, 8.0]]);
                pen.line(&[[9.0, 12.0], [15.0, 12.0]]);
                pen.line(&[[9.0, 16.0], [12.0, 16.0]]);
            }
            Icon::Play => pen.fill(&[[7.33, 4.0], [20.5, 12.0], [7.33, 20.0]]),
            Icon::Pause => {
                pen.fill(&[[6.0, 4.67], [10.0, 4.67], [10.0, 19.33], [6.0, 19.33]]);
                pen.fill(&[[14.0, 4.67], [18.0, 4.67], [18.0, 19.33], [14.0, 19.33]]);
            }
            Icon::Previous => {
                pen.fill(&[[4.0, 5.33], [6.67, 5.33], [6.67, 18.67], [4.0, 18.67]]);
                pen.fill(&[[20.0, 5.0], [20.0, 19.0], [8.33, 12.0]]);
            }
            Icon::Next => {
                pen.fill(&[[4.0, 5.0], [15.67, 12.0], [4.0, 19.0]]);
                pen.fill(&[[17.33, 5.33], [20.0, 5.33], [20.0, 18.67], [17.33, 18.67]]);
            }
            Icon::Song => {
                pen.circle([8.67, 17.0], 3.0);
                pen.line(&[[11.67, 17.0], [11.67, 4.0], [17.33, 7.0]]);
            }
            Icon::Shuffle => {
                for (from, to) in [(6.67, 17.33), (17.33, 6.67)] {
                    let way = [[3.33, from], [8.0, from], [15.0, to], [20.0, to]];
                    pen.bent(&way, 3.0);
                    pen.line(&[[17.33, to - 2.67], [20.0, to], [17.33, to + 2.67]]);
                }
            }
            Icon::Repeat => {
                pen.bent(&[[4.0, 11.0], [4.0, 6.67], [20.0, 6.67]], 3.5);
                pen.line(&[[17.33, 4.0], [20.0, 6.67], [17.33, 9.33]]);
                pen.bent(&[[20.0, 13.0], [20.0, 17.33], [4.0, 17.33]], 3.5);
                pen.line(&[[6.67, 14.67], [4.0, 17.33], [6.67, 20.0]]);
            }
            Icon::Muted => {
                pen.outline(&SPEAKER, 1.0);
                pen.line(&[[15.33, 9.67], [20.0, 14.33]]);
                pen.line(&[[15.33, 14.33], [20.0, 9.67]]);
            }
            Icon::Theme => pen.moon([12.0, 12.0], 8.33),
            Icon::Clock => {
                pen.circle([12.0, 12.0], 8.67);
                pen.line(&[[12.0, 6.67], [12.0, 12.0], [15.5, 14.0]]);
            }
            Icon::SkipButtons => {
                pen.outline(&[[5.0, 5.0], [15.33, 12.0], [5.0, 19.0]], 1.75);
                pen.line(&[[18.67, 5.33], [18.67, 18.67]]);
            }
            Icon::Cursor => {
                let arrow = [[4.67, 4.67], [10.33, 19.33], [13.0, 13.0], [19.33, 10.33]];
                pen.outline(&arrow, 1.0);
            }
            Icon::Style => {
                pen.frame([4.0, 5.33], [20.0, 18.67], 3.0);
                pen.line(&[[10.67, 5.33], [10.67, 18.67]]);
                pen.line(&[[10.67, 12.0], [20.0, 12.0]]);
            }
            Icon::Size => {
                pen.frame([4.0, 5.33], [20.0, 18.67], 3.0);
                pen.line(&[[8.0, 12.0], [8.0, 9.33], [10.67, 9.33]]);
                pen.line(&[[16.0, 12.0], [16.0, 14.67], [13.33, 14.67]]);
            }
            Icon::Alignment => {
                pen.line(&[[4.0, 5.33], [20.0, 5.33]]);
                pen.line(&[[10.5, 12.0], [20.0, 12.0]]);
                pen.line(&[[7.0, 18.67], [20.0, 18.67]]);
            }
            Icon::Flow => {
                pen.line(&[[4.0, 5.33], [11.0, 5.33]]);
                pen.line(&[[4.0, 12.0], [11.0, 12.0]]);
                pen.line(&[[4.0, 18.67], [11.0, 18.67]]);
                pen.line(&[[17.33, 18.67], [17.33, 6.0]]);
                pen.line(&[[14.5, 8.17], [17.33, 5.33], [20.17, 8.17]]);
            }
            Icon::Writing => {
                let pencil = [
                    [4.25, 19.75],
                    [5.25, 15.25],
                    [16.25, 4.25],
                    [19.75, 7.75],
                    [8.75, 18.75],
                ];
                pen.outline(&pencil, 1.25);
                pen.line(&[[13.5, 7.0], [17.0, 10.5]]);
            }
            Icon::Motion => {
                for y in [6.67, 12.0, 17.33] {
                    pen.wave([4.0, y], 16.0, 1.5);
                }
            }
            Icon::ArtistBackground => {
                pen.frame([4.0, 4.0], [20.0, 20.0], 3.0);
                pen.circle([12.0, 9.75], 2.5);
                pen.arc([12.0, 20.0], 5.0, [0.5, 1.0]);
            }
            Icon::AlbumColours => {
                pen.drop([12.0, 3.25], [12.0, 14.0], 6.0);
                pen.arc([12.0, 14.0], 2.67, [0.25, 0.5]);
            }
            Icon::GeniusNotes => {
                let note = [
                    [4.0, 4.0],
                    [20.0, 4.0],
                    [20.0, 13.75],
                    [13.75, 20.0],
                    [4.0, 20.0],
                ];
                pen.outline(&note, 2.75);
                pen.bent(&[[20.0, 14.67], [14.67, 14.67], [14.67, 20.0]], 2.0);
                pen.line(&[[8.0, 8.0], [16.0, 8.0]]);
                pen.line(&[[8.0, 12.0], [11.0, 12.0]]);
            }
            Icon::Audio => {
                pen.outline(&SPEAKER, 1.0);
                pen.arc([12.0, 12.0], 4.0, [-0.12, 0.12]);
                pen.arc([12.0, 12.0], 8.0, [-0.12, 0.12]);
            }
            Icon::Quality => {
                pen.arc([12.0, 14.0], 8.0, [0.45, 1.05]);
                pen.line(&[[12.0, 14.0], [15.5, 9.75]]);
            }
            Icon::Stretch => {
                pen.line(&[[4.0, 6.67], [4.0, 17.33]]);
                pen.line(&[[20.0, 6.67], [20.0, 17.33]]);
                pen.line(&[[8.0, 12.0], [16.0, 12.0]]);
                pen.line(&[[10.17, 9.33], [7.5, 12.0], [10.17, 14.67]]);
                pen.line(&[[13.83, 9.33], [16.5, 12.0], [13.83, 14.67]]);
            }
        }
    }
}

/// Draws on the grid of an icon.
struct Pen<'a> {
    painter: &'a Painter,
    origin: Pos2,
    /// Points per unit.
    unit: f32,
    stroke: Stroke,
    /// Width of the soft edge of what is drawn, one pixel.
    blur: f32,
}

impl Pen<'_> {
    fn at(&self, [x, y]: Point) -> Pos2 {
        self.origin + Vec2::new(x, y) * self.unit
    }

    /// A line through `points` with round ends, as one mesh: ends laid over the line would show
    /// as dots where the soft edges add up.
    fn path(&self, points: &[Pos2]) {
        let [first, .., last] = *points else {
            return;
        };
        let radius = self.stroke.width / 2.0;
        // Where the line is cut across: the way it goes there, and how far the cut is moved along
        // that and half its length, both in radii.
        let mut cuts: Vec<(Pos2, Vec2, f32, f32)> = vec![];
        let round = |i: usize| (i as f32 / END_STEPS as f32 * TAU / 4.0).sin_cos();
        let start = (points[1] - first).normalized();
        for i in (1..=END_STEPS).rev() {
            let (along, half) = round(i);
            cuts.push((first, start, -along, half));
        }
        for (i, &point) in points.iter().enumerate() {
            let before = i.checked_sub(1).map(|i| (point - points[i]).normalized());
            let after = points.get(i + 1).map(|p| (*p - point).normalized());
            let ways = [before.or(after), after.or(before)].map(Option::unwrap_or_default);
            let way = (ways[0] + ways[1]).normalized();
            // Longer in a bend, so that the line keeps its width.
            cuts.push((point, way, 0.0, 1.0 / ways[0].dot(way).max(0.5)));
        }
        let stop = (last - points[points.len() - 2]).normalized();
        for i in 1..=END_STEPS {
            let (along, half) = round(i);
            cuts.push((last, stop, along, half));
        }

        let mut mesh = Mesh::default();
        let (inner, outer) = (radius - self.blur / 2.0, radius + self.blur / 2.0);
        for (i, (at, way, along, half)) in cuts.into_iter().enumerate() {
            for (side, radius, color) in [
                (-half, outer, Color32::TRANSPARENT),
                (-half, inner, self.stroke.color),
                (half, inner, self.stroke.color),
                (half, outer, Color32::TRANSPARENT),
            ] {
                let to = (way * along + way.rot90() * side) * radius.max(0.0);
                mesh.colored_vertex(at + to, color);
            }
            if let Some(from) = (i as u32).checked_sub(1).map(|i| i * 4) {
                for a in from..from + 3 {
                    mesh.add_triangle(a, a + 1, a + 4);
                    mesh.add_triangle(a + 1, a + 4, a + 5);
                }
            }
        }
        self.painter.add(Shape::mesh(mesh));
    }

    /// Straight lines from point to point.
    fn line(&self, points: &[Point]) {
        self.bent(points, JOINT);
    }

    /// Straight lines from point to point, with corners rounded by up to `radius`.
    fn bent(&self, points: &[Point], radius: f32) {
        let mut path = vec![];
        for (i, &point) in points.iter().enumerate() {
            let next = i.checked_sub(1).zip(points.get(i + 1));
            match next {
                Some((before, &after)) => path.extend(corner(points[before], point, after, radius)),
                None => path.push(point),
            }
        }
        let path: Vec<Pos2> = path.into_iter().map(|p| self.at(p)).collect();
        self.path(&path);
    }

    /// The outline of the polygon `points`, with corners rounded by up to `radius`.
    fn outline(&self, points: &[Point], radius: f32) {
        let around = self.polygon(points, radius);
        self.painter.add(Shape::closed_line(around, self.stroke));
    }

    /// The convex polygon `points`, filled, with soft corners.
    fn fill(&self, points: &[Point]) {
        let around = self.polygon(points, SOFT);
        let shape = Shape::convex_polygon(around, self.stroke.color, Stroke::NONE);
        self.painter.add(shape);
    }

    fn polygon(&self, points: &[Point], radius: f32) -> Vec<Pos2> {
        let n = points.len();
        let corners = (0..n).flat_map(|i| {
            corner(
                points[(i + n - 1) % n],
                points[i],
                points[(i + 1) % n],
                radius,
            )
        });
        corners.map(|p| self.at(p)).collect()
    }

    /// The outline of a box. egui's own rounded rects have whole points as radius.
    fn frame(&self, [l, t]: Point, [r, b]: Point, radius: f32) {
        self.outline(&[[l, t], [r, t], [r, b], [l, b]], radius);
    }

    /// A spot as wide as the lines.
    fn dot(&self, center: Point) {
        let radius = self.stroke.width * 0.6;
        self.painter
            .circle_filled(self.at(center), radius, self.stroke.color);
    }

    fn circle(&self, center: Point, radius: f32) {
        self.painter
            .circle_stroke(self.at(center), radius * self.unit, self.stroke);
    }

    /// Part of a circle, in turns clockwise from the right.
    fn arc(&self, center: Point, radius: f32, turns: [f32; 2]) {
        self.path(&self.arc_points(center, radius, turns));
    }

    fn arc_points(&self, center: Point, radius: f32, [from, to]: [f32; 2]) -> Vec<Pos2> {
        let steps = ((to - from).abs() * TURN_STEPS).ceil().max(1.0);
        let spoke = Vec2::new(radius * self.unit, 0.0);
        let at = |i: usize| from + (to - from) * i as f32 / steps;
        let points = (0..=steps as usize).map(|i| Rot2::from_angle(at(i) * TAU) * spoke);
        points.map(|spoke| self.at(center) + spoke).collect()
    }

    /// One and a half waves to the right of `start`.
    fn wave(&self, [x, y]: Point, width: f32, height: f32) {
        let steps = TURN_STEPS as usize;
        let points = (0..=steps).map(|i| {
            let along = i as f32 / steps as f32;
            [x + width * along, y - height * (along * 1.5 * TAU).sin()]
        });
        let points: Vec<Pos2> = points.map(|p| self.at(p)).collect();
        self.path(&points);
    }

    /// A waning moon whose dark side is on the upper right.
    fn moon(&self, center: Point, radius: f32) {
        // Both arcs end shortly before the inner circle, three quarters as large, cuts the outer
        // one, which leaves the tips blunt.
        let [x, y] = center;
        let off = 0.54 * radius;
        let mut around = self.arc_points(center, radius, [0.035, 0.715]);
        let bite = self.arc_points([x + off, y - off], 0.775 * radius, [0.575, 0.175]);
        around.extend(bite);
        self.painter.add(Shape::closed_line(around, self.stroke));
    }

    /// A drop that hangs from `tip`, round about `center`.
    fn drop(&self, tip: Point, center: Point, radius: f32) {
        // Where the straight sides meet the circle.
        let half = (radius / (center[1] - tip[1])).acos() / TAU;
        let mut around = self.arc_points(center, radius, [0.75 + half - 1.0, 0.75 - half]);
        let sides = [around[around.len() - 1], around[0]];
        let near = |side: Pos2| self.at(tip) + (side - self.at(tip)) * 0.16;
        let [left, right] = sides.map(near);
        around.extend(
            (0..=CORNER_STEPS)
                .map(|i| curve(left, self.at(tip), right, i as f32 / CORNER_STEPS as f32)),
        );
        self.painter.add(Shape::closed_line(around, self.stroke));
    }
}

/// The corner at `point` between two others, rounded by `radius` or as far as its sides allow.
fn corner(before: Point, point: Point, after: Point, radius: f32) -> impl Iterator<Item = Point> {
    let [before, point, after] = [before, point, after].map(Pos2::from);
    let towards = |other: Pos2| {
        let side = other - point;
        point + side.normalized() * radius.min(side.length() / 2.0)
    };
    let (from, to) = (towards(before), towards(after));
    (0..=CORNER_STEPS).map(move |i| curve(from, point, to, i as f32 / CORNER_STEPS as f32).into())
}

/// The quadratic curve from `a` to `b`, pulled towards `pull`, at `t`.
fn curve(a: Pos2, pull: Pos2, b: Pos2, t: f32) -> Pos2 {
    a.lerp(pull, t).lerp(pull.lerp(b, t), t)
}
