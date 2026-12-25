//! The covers on the Home page: the current song's card in the middle, large and flat, and on each
//! side those of the songs around it, smaller and turned away, partly behind the card before them.
//!
//! A card has a place: 0 is the middle, -1 and 1 are beside it, and so on. Between two songs the
//! cards move from place to place, and everything about a card follows from the place that it has
//! got to. A turned card is one picture: its frame, cover and text go through one projection.

use std::cmp::Ordering;
use std::sync::Arc;

use egui::emath::GuiRounding;
use egui::epaint::{Mesh, PathShape, PathStroke, TextShape};
use egui::layers::ShapeIdx;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Color32, Context, Galley, Id, Painter, Pos2, Rect, Sense, Shape, Stroke, TextureHandle, Ui,
    Vec2,
};

use crate::app::playback::{same_place, Around, Neighbour};
use crate::art::{ArtTextures, Cover, NO_COVER};
use crate::player::{SongInfo, NEIGHBOURS};
use crate::ui::kit::{
    crop, filled, hit_at, shadow, song_fonts, Icon, Material, CARD_RADIUS, EASE, FOCUS_GAP,
    FOCUS_STROKE, GAP_M, GAP_S, GAP_XL,
};
use crate::ui::panel_theme::PanelTheme;
use crate::ui::widgets::{ease, lerp};
use crate::ui::{with_alpha, ArtView};

/// What a card is like at a whole place.
struct Stop {
    /// From the middle of the page to that of the card.
    x: f32,
    /// Side of the cover.
    cover: f32,
    /// Height below the cover, which has the texts.
    foot: f32,
    /// Share of its width that a card turned this far shows.
    turned: f32,
    /// How much lower its inner edge begins than its outer one, and ends higher.
    slant: f32,
    /// How far it is dimmed towards the page.
    dim: f32,
}

/// The cards from the middle outwards. The last stop is for those that come and go. `x`, `cover`
/// and `slant` grow with the room there is, and the room for the texts does not.
const STOPS: [Stop; NEIGHBOURS + 2] = [
    Stop {
        x: 0.0,
        cover: 348.0,
        foot: 96.0,
        turned: 1.0,
        slant: 0.0,
        dim: 0.0,
    },
    Stop {
        x: 232.0,
        cover: 276.0,
        foot: 90.0,
        turned: 0.753,
        slant: 12.0,
        dim: 0.1,
    },
    Stop {
        x: 372.0,
        cover: 226.0,
        foot: 84.0,
        turned: 0.704,
        slant: 10.0,
        dim: 0.38,
    },
    Stop {
        x: 392.0,
        cover: 196.0,
        foot: 84.0,
        turned: 0.68,
        slant: 9.0,
        dim: 0.6,
    },
];
/// How much further out a card goes that has no place on the page.
const BEYOND: f32 = 20.0;
/// Least width of the page's contents that has cards beside the middle one.
const BESIDE: f32 = 380.0;
/// How close the cards beside the middle one may come to it, as a share of their distance, where
/// there is only one on each side and the page is high enough for a larger one in the middle.
const CLOSER: f32 = 0.82;
/// Least side of the middle cover whose title has the largest size.
const ROOMY: f32 = 240.0;
/// Least side of the middle cover, however low the page is, where that is wide enough.
const MIN_COVER: f32 = 120.0;
/// Seconds that the cards take to move on.
const MOVE: f64 = 0.35;
/// Side of the note on a card without a cover, as a share of the cover's.
const NOTE: f32 = 0.16;
/// How many steps a round corner has, and the width between two.
const CORNER: usize = 8;
const ACROSS: usize = 10;

/// Where the cards are on a page.
#[derive(Clone, Copy, Debug)]
struct Plan {
    middle: Pos2,
    /// Factor of the sizes of [`STOPS`] that grow with the page.
    grown: f32,
    /// Factor of the distances from the middle, besides that.
    spread: f32,
    /// How many cards there is room for on each side.
    beside: usize,
    scale: f32,
}

impl Plan {
    /// The largest middle card that leaves room for `beside` cards on each side in `room`.
    fn new(t: &PanelTheme, room: Rect, beside: usize) -> Self {
        let beside = if room.width() < t.px(BESIDE) {
            0
        } else {
            beside.min(NEIGHBOURS)
        };
        let [middle, last] = [&STOPS[0], &STOPS[beside]];
        // The cards keep off the edges of the page where there are any beside the middle one.
        let edge = if beside > 0 { t.px(GAP_XL) } else { 0.0 };
        let half = room.width() / 2.0 - edge;
        let margin = last.turned * t.px(GAP_M);
        let shown = last.turned * last.cover / 2.0;
        let wide = |spread: f32| (half - margin) / (last.x * spread + shown);
        let high = (room.height() - t.px(GAP_M) - t.px(middle.foot)) / middle.cover;
        let high = high.max(t.px(MIN_COVER) / middle.cover);
        let closest = if beside == 1 { CLOSER } else { 1.0 };
        let grown = wide(closest).min(high).max(0.0);
        let spread = if beside == 1 && grown > 0.0 {
            // As far out as there is room for.
            let most = ((half - margin) / grown - shown) / last.x;
            most.clamp(closest, 1.0)
        } else {
            1.0
        };
        Self {
            middle: room.center(),
            grown,
            spread,
            beside,
            scale: t.scale,
        }
    }

    /// The card at `place`, which can be between two stops.
    fn card(&self, place: f32) -> Card {
        let last = (STOPS.len() - 1) as f32;
        let at = place.abs().min(last);
        let from = at.floor().min(last - 1.0);
        let stops = [&STOPS[from as usize], &STOPS[from as usize + 1]];
        let of = |value: fn(&Stop) -> f32| lerp(value(stops[0]), value(stops[1]), at - from);
        // What has no place on the page goes away behind the last card that has.
        let kept = at.min(self.beside as f32);
        let x = if at > kept {
            STOPS[self.beside].x * self.spread + (at - kept) * BEYOND
        } else {
            of(|stop| stop.x) * self.spread
        };
        let margin = GAP_M * self.scale;
        let cover = of(|stop| stop.cover) * self.grown;
        let height = margin + cover + of(|stop| stop.foot) * self.scale;
        let size = Vec2::new(cover + 2.0 * margin, height);
        let shown = Vec2::new(size.x * of(|stop| stop.turned), size.y);
        let middle = self.middle + Vec2::new(x * self.grown * place.signum(), 0.0);
        let mut card = Card {
            place,
            size,
            rect: Rect::from_center_size(middle, shown),
            margin,
            slant: of(|stop| stop.slant) * self.grown,
            dim: of(|stop| stop.dim),
            opacity: (self.beside as f32 + 1.0 - at).clamp(0.0, 1.0),
        };
        if place == 0.0 {
            card.rect = card.rect.round_ui();
            card.size = card.rect.size();
        }
        card
    }
}

/// A card at its place, and the projection that turns it.
#[derive(Clone, Copy, Debug)]
struct Card {
    place: f32,
    /// Its size before it is turned.
    size: Vec2,
    /// What it covers of the page.
    rect: Rect,
    margin: f32,
    slant: f32,
    dim: f32,
    opacity: f32,
}

impl Card {
    /// Where `at`, a point on the card as it is before it is turned, shows on the page. The outer
    /// edge is nearest and has the card's height, and everything gets smaller towards the inner one.
    fn project(&self, at: Pos2) -> Pos2 {
        let across = at.x / self.size.x;
        let left = self.place < 0.0;
        let inwards = if left { across } else { 1.0 - across };
        let far = self.size.y / (self.size.y - 2.0 * self.slant);
        let depth = lerp(1.0, far, inwards);
        let x = self.rect.width() * inwards * far / depth;
        let y = (at.y - self.size.y / 2.0) / depth;
        let x = if left {
            self.rect.left() + x
        } else {
            self.rect.right() - x
        };
        Pos2::new(x, self.rect.center().y + y)
    }

    fn is_flat(&self) -> bool {
        self.place == 0.0
    }

    fn face(&self) -> Rect {
        Rect::from_min_size(Pos2::ZERO, self.size)
    }

    fn cover(&self) -> Rect {
        let side = self.size.x - 2.0 * self.margin;
        Rect::from_min_size(Pos2::ZERO + Vec2::splat(self.margin), Vec2::splat(side))
    }

    /// The outline of `rect` on the card with round corners.
    fn outline(&self, rect: Rect, radius: f32) -> Vec<Pos2> {
        let flat = around(rect, radius).into_iter();
        flat.map(|at| self.project(at)).collect()
    }
}

/// The outline of `rect` with round corners, clockwise from its left end, as for [`filled`].
fn around(rect: Rect, radius: f32) -> Vec<Pos2> {
    let columns = columns(rect, radius);
    let upper = columns.iter().map(|[top, _]| *top);
    let lower = columns.iter().rev().map(|[_, bottom]| *bottom);
    upper.chain(lower).collect()
}

/// `rect` with round corners, cut into columns from its left to its right: the top and the bottom of
/// each line between them. They are narrow enough that a picture on them does not bend.
fn columns(rect: Rect, radius: f32) -> Vec<[Pos2; 2]> {
    let corner = (0..=CORNER).map(|i| {
        let (sin, cos) = (i as f32 / CORNER as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
        [radius * (1.0 - cos), radius * (1.0 - sin)]
    });
    let corner: Vec<[f32; 2]> = corner.collect();
    let left = corner.iter().copied();
    let right = corner.iter().rev().map(|[x, y]| [rect.width() - x, *y]);
    let straight = rect.width() - 2.0 * radius;
    let between = (1..ACROSS).map(|i| [radius + straight * i as f32 / ACROSS as f32, 0.0]);
    let all = left.chain(between).chain(right);
    all.map(|[x, y]| {
        let x = rect.left() + x;
        [
            Pos2::new(x, rect.top() + y),
            Pos2::new(x, rect.bottom() - y),
        ]
    })
    .collect()
}

/// `picture` on the part `rect` of `card`, cropped to its shape, with round corners.
fn picture(card: &Card, rect: Rect, radius: f32, picture: &TextureHandle, soft: f32) -> Mesh {
    let part = crop(picture.size_vec2(), rect.size());
    let flat = around(rect, radius);
    let shown: Vec<Pos2> = flat.iter().map(|at| card.project(*at)).collect();
    filled(picture.id(), &shown, soft, |i| {
        let at = (flat[i] - rect.min) / rect.size();
        (part.lerp_inside(at), Color32::WHITE)
    })
}

/// `galley` at `at` on `card`, `grown` by a factor and turned with it.
fn turned(card: &Card, galley: &Galley, at: Pos2, grown: f32) -> Galley {
    let mut galley = galley.clone();
    let mut bounds = Rect::NOTHING;
    for placed in &mut galley.rows {
        let from = at + placed.pos.to_vec2() * grown;
        placed.pos = Pos2::ZERO;
        let row = Arc::make_mut(&mut placed.row);
        row.visuals.mesh_bounds = Rect::NOTHING;
        for vertex in &mut row.visuals.mesh.vertices {
            vertex.pos = card.project(from + vertex.pos.to_vec2() * grown);
            row.visuals.mesh_bounds.extend_with(vertex.pos);
        }
        bounds = bounds.union(row.visuals.mesh_bounds);
    }
    galley.mesh_bounds = bounds;
    galley.rect = bounds;
    galley
}

/// Turns a shape painted on the flat card with it.
fn turn(card: &Card, shape: &mut Shape) {
    match shape {
        Shape::Vec(shapes) => shapes.iter_mut().for_each(|shape| turn(card, shape)),
        Shape::Mesh(mesh) => {
            for vertex in &mut Arc::make_mut(mesh).vertices {
                vertex.pos = card.project(vertex.pos);
            }
        }
        Shape::Path(path) => path
            .points
            .iter_mut()
            .for_each(|at| *at = card.project(*at)),
        Shape::Circle(circle) => {
            let around = (0..32).map(|i| {
                let way = Vec2::angled(i as f32 / 32.0 * std::f32::consts::TAU);
                card.project(circle.center + way * circle.radius)
            });
            let around = around.collect();
            *shape = Shape::Path(PathShape {
                points: around,
                closed: true,
                fill: circle.fill,
                stroke: PathStroke::from(circle.stroke),
            });
        }
        _ => {}
    }
}

/// A card that moves, or rests where it has moved to.
#[derive(Clone)]
struct Moving {
    song: SongInfo,
    queued: bool,
    from: f32,
    to: f32,
    /// How much of it there was at the beginning, for one that comes or goes.
    seen: f32,
    /// It has no place any more.
    leaves: bool,
    /// The cover of one that leaves, which nobody else keeps.
    cover: Option<TextureHandle>,
}

impl Moving {
    fn place(&self, moved: f32) -> f32 {
        lerp(self.from, self.to, moved)
    }

    fn opacity(&self, moved: f32) -> f32 {
        lerp(self.seen, if self.leaves { 0.0 } else { 1.0 }, moved)
    }
}

/// The cards on the page, with where they come from and when they set off.
#[derive(Clone, Default)]
struct Cards {
    cards: Vec<Moving>,
    start: Option<f64>,
}

impl Cards {
    /// How far the cards have moved at `now`, from 0 to 1.
    fn moved(&self, now: f64) -> f32 {
        let since = |start: f64| ease(((now - start) / MOVE) as f32);
        self.start.map_or(1.0, since)
    }

    /// Sends the cards to where `song` is in the middle of `around`, from where they are `now`. The
    /// first ones are just there. `keep` finds the cover of a card that leaves.
    fn follow(
        &mut self,
        song: &SongInfo,
        around: &Around<'_>,
        now: f64,
        keep: impl Fn(&SongInfo) -> Option<TextureHandle>,
    ) {
        let side = |side: &[Neighbour<'_>], sign: f32| -> Vec<(SongInfo, bool, f32)> {
            let places = side.iter().enumerate();
            let places = places.map(|(i, n)| (n.song.clone(), n.queued, sign * (i + 1) as f32));
            places.collect()
        };
        let mut wanted = vec![(song.clone(), false, 0.0)];
        wanted.extend(side(&around.before, -1.0));
        wanted.extend(side(&around.after, 1.0));

        let first = self.cards.is_empty();
        if self.moved(now) >= 1.0 {
            self.cards.retain(|card| !card.leaves);
            for card in &mut self.cards {
                (card.from, card.seen) = (card.to, 1.0);
            }
            self.start = None;
        }
        let staying = || self.cards.iter().filter(|card| !card.leaves);
        let same = staying().count() == wanted.len()
            && wanted.iter().all(|(song, _, place)| {
                staying().any(|card| same_place(&card.song, song) && card.to == *place)
            });
        if same {
            // Tags and what the player can jump to change without a move.
            for card in self.cards.iter_mut().filter(|card| !card.leaves) {
                let new = wanted.iter().find(|new| same_place(&new.0, &card.song));
                if let Some((song, queued, _)) = new {
                    card.song.clone_from(song);
                    card.queued = *queued;
                }
            }
            return;
        }

        // How far all cards move: as far as one that is in the middle before or after.
        let to_middle = staying().find(|card| same_place(&card.song, song));
        let from_middle = staying().find(|card| card.to == 0.0);
        let from_middle =
            from_middle.and_then(|card| wanted.iter().find(|new| same_place(&new.0, &card.song)));
        let shift = match (to_middle, from_middle) {
            (Some(card), _) => -card.to,
            (None, Some((.., place))) => *place,
            (None, None) => -1.0,
        };

        let end = (STOPS.len() - 1) as f32;
        let moved = self.moved(now);
        let mut old = std::mem::take(&mut self.cards);
        for card in &mut old {
            (card.from, card.seen) = (card.place(moved), card.opacity(moved));
        }
        for (song, queued, to) in wanted {
            // One that goes on at the other end of the queue does not cross the middle.
            let is_it = |card: &Moving| {
                let along = to - card.to == shift || card.to * to >= 0.0;
                !card.leaves && along && same_place(&card.song, &song)
            };
            let known = old.iter().position(is_it).map(|i| old.swap_remove(i));
            let (from, seen) = match known {
                Some(card) => (card.from, card.seen),
                None if first => (to, 1.0),
                None => ((to - shift).clamp(-end, end), 0.0),
            };
            self.cards.push(Moving {
                song,
                queued,
                from,
                to,
                seen,
                leaves: false,
                cover: None,
            });
        }
        for card in old {
            let to = if card.leaves {
                card.to
            } else {
                card.to + shift
            };
            self.cards.push(Moving {
                to: to.clamp(-end, end),
                leaves: true,
                cover: card.cover.or_else(|| keep(&card.song)),
                ..card
            });
        }
        self.start = (!first).then_some(now);
    }
}

fn id() -> Id {
    Id::unique("home-cards")
}

/// Drops what is kept of the cards from frame to frame. The next ones are just there.
pub fn forget(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<Cards>(id()));
}

/// The side of the largest cover beside the middle one, in a page with this `room`.
pub fn side_cover(t: &PanelTheme, room: Vec2, beside: usize) -> f32 {
    let plan = Plan::new(t, Rect::from_min_size(Pos2::ZERO, room), beside);
    plan.card(1.0).cover().width()
}

/// Where the covers of the songs are.
struct Covers<'a> {
    art: ArtView<'a>,
    beside: &'a [Cover],
}

impl Covers<'_> {
    /// The cover of `song`, or `None` while it is not loaded.
    fn of(&self, song: &SongInfo) -> Option<TextureHandle> {
        let shown = |art: Option<&ArtTextures>| {
            let art = art.filter(|art| art.song_file == song.file);
            art.map(|art| art.cover.clone())
        };
        let beside = self.beside.iter().find(|cover| cover.is_of(song));
        shown(self.art.current)
            .or_else(|| beside.map(|cover| cover.texture.clone()))
            .or_else(|| shown(self.art.previous))
    }
}

/// The panel that the cards float over, and what it is made of.
#[derive(Clone, Copy)]
pub struct Under<'a> {
    pub material: &'a Material<'a>,
    pub panel: Rect,
}

/// Draws the cards of `song` and those `around` it in the width that `ui` has and a room `height`
/// high, with room for `beside` on each side, and returns the id of the one clicked.
pub fn show(
    ui: &mut Ui,
    t: &PanelTheme,
    under: Under<'_>,
    song: &SongInfo,
    env: &super::Env<'_>,
    height: f32,
    beside: usize,
) -> Option<u32> {
    let room = Vec2::new(ui.available_width(), height);
    let plan = Plan::new(t, Rect::from_min_size(Pos2::ZERO, room), beside);
    let room = Vec2::new(room.x, room.y.max(plan.card(0.0).size.y));
    let (page, _) = ui.allocate_exact_size(room, Sense::hover());
    let plan = Plan::new(t, page, beside);

    let covers = Covers {
        art: env.art,
        beside: env.covers,
    };
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    let mut cards = ctx.data_mut(|d| d.remove_temp::<Cards>(id()).unwrap_or_default());
    cards.follow(song, env.around, now, |song| covers.of(song));
    let moved = cards.moved(now);
    if moved < 1.0 {
        ctx.request_repaint();
    }

    let mut drawn: Vec<(&Moving, Card)> = cards
        .cards
        .iter()
        .map(|moving| {
            let mut card = plan.card(moving.place(moved));
            card.opacity *= moving.opacity(moved);
            (moving, card)
        })
        .filter(|(_, card)| card.opacity > 0.0)
        .collect();
    // From the outermost to the middle, each over the one before.
    drawn.sort_by(|(a, x), (b, y)| {
        let further = y.place.abs().total_cmp(&x.place.abs());
        further.then(match (a.leaves, b.leaves) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            _ => Ordering::Equal,
        })
    });

    let mut chosen = None;
    let rects: Vec<Rect> = drawn.iter().map(|(_, card)| card.rect).collect();
    for (i, (moving, card)) in drawn.iter().enumerate() {
        let main = moving.to == 0.0;
        let texts = Texts::new(ui.painter(), t, &moving.song, moving.to, &plan);
        let mut touched = Touched::default();
        let part = visible(card, &rects[i + 1..]);
        if let Some(part) = part.filter(|_| !moving.leaves) {
            let id = ui.scope_id().with(("card", moving.song.id, main));
            let click = moving.queued && !main;
            let response = hit_at(ui, part, id, click);
            if response.clicked() {
                chosen = Some(moving.song.id);
            }
            touched.focus = response.has_focus();
            let hot = click && (response.hovered() || touched.focus);
            touched.lit = ctx.animate_bool_with_time(id.with("lit"), hot, EASE);
            // The card before it hides a part of its texts.
            if !main || texts.cut {
                response.on_hover_ui(|ui| tooltip(ui, &moving.song));
            }
        }
        let cover = moving.cover.clone().or_else(|| covers.of(&moving.song));
        paint(ui, t, under, card, &texts, cover.as_ref(), touched);
    }
    drop(drawn);
    ctx.data_mut(|d| d.insert_temp(id(), cards));
    chosen
}

fn tooltip(ui: &mut Ui, song: &SongInfo) {
    ui.label(&song.title);
    if !song.artist.is_empty() {
        ui.weak(&song.artist);
    }
}

/// The part of `card` that the cards `before` it leave to be seen, if any.
fn visible(card: &Card, before: &[Rect]) -> Option<Rect> {
    let mut part = card.rect;
    for front in before {
        if card.place < 0.0 {
            part.max.x = part.max.x.min(front.left());
        } else if card.place > 0.0 {
            part.min.x = part.min.x.max(front.right());
        }
    }
    part.is_positive().then_some(part)
}

/// The title and the artist on a card, one row each.
struct Texts {
    lines: Vec<Arc<Galley>>,
    /// Not all of them is there to read.
    cut: bool,
    /// Size of the title in the middle and beside it, relative to that of `lines`.
    sizes: [f32; 2],
    gap: f32,
}

impl Texts {
    /// Those of `song` for its card at `place`.
    fn new(painter: &Painter, t: &PanelTheme, song: &SongInfo, place: f32, plan: &Plan) -> Self {
        let main = place == 0.0;
        let roomy = plan.card(0.0).cover().width() >= t.px(ROOMY);
        let fonts = |main| song_fonts(t, main && roomy);
        let [title, artist] = fonts(main);
        let sizes = [true, false].map(|main| fonts(main)[0].size / title.size);
        let width = plan.card(place).cover().width();
        let colors = if main {
            [t.heading, t.body]
        } else {
            [t.text, t.body]
        };
        let lines = [(&song.title, title), (&song.artist, artist)];
        let lines = lines.into_iter().zip(colors);
        let lines = lines.filter(|((text, _), _)| !text.is_empty());
        let lines: Vec<Arc<Galley>> = lines
            .map(|((text, font), color)| {
                let mut job = LayoutJob::simple_singleline(text.clone(), font, color);
                job.wrap = TextWrapping::truncate_at_width(width);
                painter.layout_job(job)
            })
            .collect();
        Self {
            cut: lines.iter().any(|line| line.elided),
            lines,
            sizes,
            gap: t.px(GAP_S) / 2.0,
        }
    }

    /// Paints them in the middle of the room below the cover of `card`.
    fn paint(&self, painter: &Painter, card: &Card) {
        let grown = lerp(self.sizes[0], self.sizes[1], card.place.abs().min(1.0));
        let height = |line: &Arc<Galley>| (line.size().y + self.gap) * grown;
        let all = self.lines.iter().map(height).sum::<f32>() - self.gap * grown;
        // The gap between cover and texts is as large as that below them.
        let room = card.face().with_min_y(card.cover().bottom());
        let mut top = room.center().y - all / 2.0;
        for line in &self.lines {
            let left = room.center().x - line.size().x * grown / 2.0;
            let at = Pos2::new(left, top);
            if card.is_flat() && grown == 1.0 {
                let at = card.rect.min + at.to_vec2();
                painter.galley(at, Arc::clone(line), Color32::PLACEHOLDER);
            } else {
                let line = Arc::new(turned(card, line, at, grown));
                painter.add(TextShape::new(Pos2::ZERO, line, Color32::PLACEHOLDER));
            }
            top += height(line);
        }
    }
}

/// How far a pointer has lit a card up, and whether it has the keyboard.
#[derive(Clone, Copy, Default)]
struct Touched {
    lit: f32,
    focus: bool,
}

/// Paints `card`: solid, in the look of the page below it and a faint step lighter. The further out
/// it is, the less there is on it of the step, the cover and the texts, unless a pointer lights it
/// up.
fn paint(
    ui: &Ui,
    t: &PanelTheme,
    under: Under<'_>,
    card: &Card,
    texts: &Texts,
    cover: Option<&TextureHandle>,
    touched: Touched,
) {
    let Touched { lit, focus } = touched;
    let mut painter = ui.painter().clone();
    painter.multiply_opacity(card.opacity);
    let clear = 1.0 - card.dim * (1.0 - lit);
    let soft = 1.0 / painter.pixels_per_point();
    let radius = t.px(CARD_RADIUS + GAP_S);
    let below = card.rect.shrink2(Vec2::new(0.0, card.slant));
    painter.add(shadow(t, 3.0, 14.0, 46).as_shape(below, radius));
    let outline = card.outline(card.face(), radius);
    let step = with_alpha(t.lit_step(lit), clear);
    let face = under.material.face(t, under.panel, &outline, step, soft);
    painter.add(face);
    let edge = t.px(1.0);
    let within = card.outline(card.face().shrink(edge / 2.0), radius - edge / 2.0);
    painter.add(Shape::closed_line(within, Stroke::new(edge, t.step_edge())));
    if focus {
        let gap = t.px(FOCUS_GAP);
        let ring = card.outline(card.face().shrink(gap), radius - gap);
        let stroke = Stroke::new(t.px(FOCUS_STROKE), t.accent);
        painter.add(Shape::closed_line(ring, stroke));
    }

    painter.multiply_opacity(clear);
    let place = card.cover();
    let round = t.px(CARD_RADIUS);
    match cover.filter(|cover| cover.size() != NO_COVER) {
        Some(cover) => {
            let mesh = picture(card, place, round, cover, soft);
            painter.add(Shape::mesh(mesh));
        }
        None => {
            let quiet = card.outline(place, round);
            painter.add(Shape::convex_polygon(quiet, t.step, Stroke::NONE));
            // A cover that is still loading has only its place.
            if cover.is_some() {
                let side = Vec2::splat(NOTE * place.width());
                let note = Rect::from_center_size(place.center(), side);
                paint_note(&painter, t, card, note);
            }
        }
    }
    texts.paint(&painter, card);
}

/// Paints a note over `rect` on `card`, for a song without a cover.
fn paint_note(painter: &Painter, t: &PanelTheme, card: &Card, rect: Rect) {
    let start = painter.add(Shape::Noop);
    Icon::Song.paint(painter, rect, t.muted);
    let end = painter.add(Shape::Noop);
    painter.ctx().graphics_mut(|graphics| {
        let list = graphics.entry(painter.layer_id());
        for i in start.0..end.0 {
            list.mutate_shape(ShapeIdx(i), |shape| turn(card, &mut shape.shape));
        }
    });
}

/// The places and rects of the cards in `room`, from the left to the right.
#[cfg(test)]
pub fn cards(t: &PanelTheme, room: Rect, beside: usize) -> Vec<(i32, Rect)> {
    let plan = Plan::new(t, room, beside);
    let beside = plan.beside as i32;
    let places = -beside..=beside;
    places.map(|i| (i, plan.card(i as f32).rect)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::Origin;

    fn song(id: u32) -> SongInfo {
        SongInfo {
            id,
            file: format!("{id}.flac"),
            title: "Lanterns".into(),
            artist: String::new(),
            album: String::new(),
            duration: None,
            origin: Origin::Mpd,
        }
    }

    /// Rooms from a very small window to a very large one, with their scale.
    fn rooms() -> impl Iterator<Item = (PanelTheme, Rect, usize)> {
        let sizes = (120..2400)
            .step_by(97)
            .flat_map(|w| (160..1500).step_by(131).map(move |h| (w, h)));
        sizes.flat_map(|(w, h)| {
            [(1.0, 1), (1.0, 2), (2.0, 2)].map(|(scale, beside)| {
                let t = PanelTheme::new(None, false, Vec2::new(1920.0, 1080.0) * scale);
                let size = Vec2::new(w as f32, h as f32) * scale;
                (t, Rect::from_min_size(Pos2::new(70.0, 30.0), size), beside)
            })
        })
    }

    #[test]
    fn the_cards_stay_on_the_page_and_in_order_at_every_size() {
        for (t, room, beside) in rooms() {
            let plan = Plan::new(&t, room, beside);
            // The page's own margin is around the room.
            let page = room.expand2(Vec2::new(t.px(GAP_XL), 0.0));
            let mut last: Option<Card> = None;
            for step in -300..=300 {
                let card = plan.card(step as f32 / 100.0);
                if card.opacity <= 0.0 {
                    continue;
                }
                let across = card.rect.x_range();
                let at = format!("{room:?} {}", card.place);
                assert!(page.x_range().contains(across.min), "{at}");
                assert!(page.x_range().contains(across.max), "{at}");
                if step % 100 == 0 {
                    assert!(room.expand(0.5).x_range().contains(across.min), "{at}");
                }
                if let Some(last) = last {
                    // Level, and each further on than the one before.
                    assert!(
                        (card.rect.center().y - last.rect.center().y).abs() <= 0.5,
                        "{at}"
                    );
                    let on = card.rect.center().x - last.rect.center().x;
                    assert!(on > -0.5, "{at} {on}");
                    let grows = card.rect.height() - last.rect.height();
                    let inwards = if card.place > 0.0 { -1.0 } else { 1.0 };
                    assert!(grows * inwards >= -1.0, "{at} {grows}");
                }
                last = Some(card);
            }
            // As large as the page allows.
            let middle = plan.card(0.0).rect;
            let outer = plan.card(plan.beside as f32).rect.right()
                + if plan.beside > 0 { t.px(GAP_XL) } else { 0.0 };
            let full = middle.height() >= room.height() - 2.0 || outer >= room.right() - 2.0;
            assert!(full, "{room:?} {middle:?}");
        }
    }

    #[test]
    fn a_turned_card_is_a_picture_whose_lines_stay_straight() {
        let t = PanelTheme::default();
        let plan = Plan::new(
            &t,
            Rect::from_min_size(Pos2::ZERO, Vec2::new(980.0, 676.0)),
            2,
        );
        for place in [-2.0, -1.0, -0.4, 0.0, 0.7, 1.0, 2.0] {
            let card = plan.card(place);
            let face = card.face();
            let [a, b, c, d] = [
                face.left_top(),
                face.right_top(),
                face.right_bottom(),
                face.left_bottom(),
            ]
            .map(|corner| card.project(corner));
            // It fills its rect: the outer edge has all of its height, the inner one is lower.
            let [outer, inner] = if place < 0.0 {
                [[a, d], [b, c]]
            } else {
                [[b, c], [a, d]]
            };
            let shown = card.rect;
            assert!(
                (outer[1].y - outer[0].y - shown.height()).abs() < 0.01,
                "{place}"
            );
            assert!((inner[1].y - inner[0].y - shown.height() + 2.0 * card.slant).abs() < 0.01);
            let [left, right] = [a.x.min(d.x), b.x.max(c.x)];
            assert!((left - shown.left()).abs() < 0.01 && (right - shown.right()).abs() < 0.01);
            // Points on a line are on a line.
            for (from, to) in [
                (face.left_top(), face.right_bottom()),
                (Pos2::new(0.0, 40.0), Pos2::new(face.right(), 40.0)),
                (Pos2::new(90.0, 0.0), Pos2::new(90.0, face.bottom())),
            ] {
                let [p, q] = [from, to].map(|at| card.project(at));
                let way = (q - p).normalized();
                for i in 1..10 {
                    let on = card.project(from.lerp(to, i as f32 / 10.0));
                    assert!((on - p).dot(way.rot90()).abs() < 0.01, "{place} {i}");
                }
            }
            // Between two lines of the cover's mesh nothing is off by a part of a pixel.
            let columns = columns(card.cover(), 14.0);
            for pair in columns.windows(2) {
                for (p, q) in pair[0].into_iter().zip(pair[1]) {
                    let drawn = card.project(p).lerp(card.project(q), 0.5);
                    let right = card.project(p.lerp(q, 0.5));
                    assert!((drawn - right).length() < 0.25, "{place}");
                }
            }
        }
    }

    /// The cards of song `id` with those beside it, and where each is or goes.
    fn follow(cards: &mut Cards, id: u32, before: &[u32], after: &[u32], now: f64) {
        let [before, after] =
            [before, after].map(|ids| ids.iter().map(|id| song(*id)).collect::<Vec<_>>());
        let side = |songs: &'_ [SongInfo]| -> Vec<(SongInfo, bool)> {
            songs.iter().map(|song| (song.clone(), true)).collect()
        };
        let (before, after) = (side(&before), side(&after));
        fn all(side: &[(SongInfo, bool)]) -> Vec<Neighbour<'_>> {
            side.iter()
                .map(|(song, queued)| Neighbour {
                    song,
                    queued: *queued,
                })
                .collect()
        }
        let around = Around {
            before: all(&before),
            after: all(&after),
        };
        cards.follow(&song(id), &around, now, |_| None);
    }

    /// Each card with where it comes from and where it goes, and those that leave below zero.
    fn ways(cards: &Cards) -> Vec<(i32, f32, f32)> {
        let way = |card: &Moving| {
            let id = card.song.id as i32;
            (if card.leaves { -id } else { id }, card.from, card.to)
        };
        let mut ways: Vec<_> = cards.cards.iter().map(way).collect();
        ways.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.0.cmp(&b.0)));
        ways
    }

    #[test]
    fn the_cards_move_on_by_as_many_places_as_the_song() {
        let mut cards = Cards::default();
        follow(&mut cards, 3, &[2, 1], &[4, 5], 0.0);
        // The first ones are just there.
        assert_eq!((cards.start, cards.moved(0.0)), (None, 1.0));
        let there = [
            (1, -2.0, -2.0),
            (2, -1.0, -1.0),
            (3, 0.0, 0.0),
            (4, 1.0, 1.0),
            (5, 2.0, 2.0),
        ];
        assert_eq!(ways(&cards), there);

        follow(&mut cards, 4, &[3, 2], &[5, 6], 1.0);
        let on = [
            (-1, -2.0, -3.0),
            (2, -1.0, -2.0),
            (3, 0.0, -1.0),
            (4, 1.0, 0.0),
            (5, 2.0, 1.0),
            (6, 3.0, 2.0),
        ];
        assert_eq!(ways(&cards), on);
        assert_eq!((cards.moved(1.0), cards.moved(1.0 + MOVE)), (0.0, 1.0));
        // The same songs again leave them alone.
        follow(&mut cards, 4, &[3, 2], &[5, 6], 1.1);
        assert_eq!((ways(&cards), cards.start), (on.to_vec(), Some(1.0)));

        // A jump by two, once they rest, and back by one.
        follow(&mut cards, 6, &[5, 4], &[7, 8], 2.0);
        let jump = [
            (-3, -1.0, -3.0),
            (-2, -2.0, -3.0),
            (4, 0.0, -2.0),
            (5, 1.0, -1.0),
            (6, 2.0, 0.0),
            (7, 3.0, 1.0),
            (8, 3.0, 2.0),
        ];
        assert_eq!(ways(&cards), jump);
        follow(&mut cards, 5, &[4, 3], &[6, 7], 3.0);
        assert_eq!(ways(&cards)[..2], [(3, -3.0, -2.0), (4, -2.0, -1.0)]);
        // Songs from elsewhere come as the next one does.
        follow(&mut cards, 50, &[], &[51], 4.0);
        let elsewhere = ways(&cards);
        assert!(elsewhere.contains(&(50, 1.0, 0.0)) && elsewhere.contains(&(-5, 0.0, -1.0)));
        // Another next song takes the place of the one before it.
        follow(&mut cards, 50, &[], &[52], 5.0);
        assert_eq!(
            ways(&cards),
            [(50, 0.0, 0.0), (-51, 1.0, 1.0), (52, 1.0, 1.0)]
        );
        follow(&mut cards, 50, &[], &[52], 6.0);
        assert_eq!(cards.start, None);
        assert_eq!(cards.cards.len(), 2);
    }

    #[test]
    fn a_card_that_goes_on_at_the_other_end_does_not_cross_the_middle() {
        let mut cards = Cards::default();
        follow(&mut cards, 2, &[1], &[3], 0.0);
        follow(&mut cards, 3, &[2], &[1], 1.0);
        let ways = ways(&cards);
        assert_eq!(
            ways,
            [
                (-1, -1.0, -2.0),
                (2, 0.0, -1.0),
                (3, 1.0, 0.0),
                (1, 2.0, 1.0)
            ]
        );
    }

    #[test]
    fn a_song_that_changes_on_the_way_goes_on_from_where_the_cards_are() {
        let mut cards = Cards::default();
        follow(&mut cards, 3, &[2, 1], &[4, 5], 0.0);
        follow(&mut cards, 4, &[3, 2], &[5, 6], 1.0);
        let half = 1.0 + MOVE / 2.0;
        follow(&mut cards, 5, &[4, 3], &[6, 7], half);
        let ways = ways(&cards);
        assert!(
            ways.contains(&(5, 1.5, 0.0)) && ways.contains(&(4, 0.5, -1.0)),
            "{ways:?}"
        );
        // The one that was leaving still does, from what is left of it.
        let leaving = cards.cards.iter().find(|card| card.song.id == 1);
        let leaving = leaving.expect("song 1");
        assert_eq!(
            (leaving.leaves, leaving.seen, leaving.to),
            (true, 0.5, -3.0)
        );
        assert_eq!(cards.moved(half + MOVE), 1.0);
    }
}
