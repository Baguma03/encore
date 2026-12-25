//! What the panels' surfaces are made of: the base of a window, which is glass over the display or,
//! where there is none, opaque with the cover in it, the faint steps on it, and the fill of the main
//! controls.

use egui::epaint::tessellator::path;
use egui::epaint::{
    CornerRadius, Mesh, PathShape, PathStroke, RectShape, RoundedRect, Shadow, Vertex, WHITE_UV,
};
use egui::{
    Color32, ColorImage, Context, Id, Painter, Pos2, Rect, Shape, Stroke, StrokeKind,
    TextureHandle, TextureId, TextureOptions, Vec2,
};

use super::super::backdrop;
use super::super::panel_theme::{PanelTheme, FOOT};
use super::super::widgets::lerp;
use super::super::{cover_rect, with_alpha, ArtView, FULL_UV};
use super::glass::Pane;
use crate::art::ArtTextures;

/// Brightness of a cover in the base of dark panels, and the mean luminance from which on it is
/// darkened further.
const DARK_DIM: f32 = 0.55;
const COVER_BRIGHTNESS: f32 = 0.11;
/// Opacity of a black cover in the base of light panels, and the mean luminance from which on a
/// cover has its full opacity.
const DARK_COVER: f32 = 0.2;
const LIGHT_COVER: f32 = 0.35;
/// The most opacity a cover has there, so that none of it is darker than [`DARKEST_TEXEL`].
const MOST_COVER: f32 = 0.3;
/// Opacity of the edge of the glass, in dark and in light panels.
const GLASS_EDGE: [f32; 2] = [0.07, 0.45];

/// Opacity of the covers in the middle of an inset area, and what their brightness is multiplied by
/// in dark panels.
const BREATH: f32 = 0.16;
/// Share of it in light panels, where a dark cover would be a cloud behind the texts.
const BREATH_LIGHT: f32 = 0.6;
const BREATH_DIM: f32 = 0.8;
/// How far from the middle they begin to fade and are gone, as shares of the area's sides, and the
/// cells along a side of the mesh that this is drawn with.
const BREATH_REACH: [f32; 2] = [0.12, 0.62];
const BREATH_CELLS: u32 = 12;
/// Opacity of the edge of an inset area at its top and at its bottom.
const WELL_EDGE: [f32; 2] = [0.05, 0.09];

/// The colour ramp from transparent at the top to opaque at the bottom, over the whole of a
/// rect: between the middles of the texture's two texels.
const RAMP_DOWN: Rect = Rect::from_min_max(Pos2::new(0.0, 0.25), Pos2::new(1.0, 0.75));

/// The song's cover, which the panels take their colours and the texture of their base from,
/// whatever image the display uses. Without one, or with album colours off, they are neutral.
#[derive(Clone, Copy, Default)]
pub struct Material<'a> {
    art: Option<ArtView<'a>>,
    glass: Option<Pane>,
}

impl<'a> Material<'a> {
    /// The material from the art that the display shows; `tint` is off with album colours off.
    pub fn new(art: ArtView<'a>, tint: bool) -> Self {
        let cover = ArtView {
            artist_colours: false,
            switch: None,
            ..art
        };
        Self {
            art: Some(cover).filter(|a| tint && a.current.is_some()),
            glass: None,
        }
    }

    /// The same with the display showing through `glass`, if there is any.
    pub fn over(self, glass: Option<Pane>) -> Self {
        Self { glass, ..self }
    }

    /// The `light` or dark theme in the cover's colours, for a window of size `window`. Between two
    /// songs it blends from the theme of one cover to that of the other, so every colour goes
    /// straight from the one to the other, whatever their hues are. Called every frame, so panels
    /// follow the cross-fade and the window.
    pub fn theme(&self, light: bool, window: Vec2) -> PanelTheme {
        let of = |art: &ArtTextures| {
            let scheme = art.colours(false);
            PanelTheme::new(Some((&scheme, art.palette[0])), light, window)
        };
        let Some((art, current)) = self.art.and_then(|art| Some((art, art.current?))) else {
            return PanelTheme::new(None, light, window);
        };
        match art.previous.filter(|_| art.fade < 1.0) {
            Some(previous) => of(previous).lerp(&of(current), art.fade),
            None => of(current),
        }
    }

    /// The base of a window or panel over `rect`, whose corners have this `radius`, with its shadow,
    /// which comes first: the display behind it, or else the covers, strongly tinted, with more of
    /// their hue towards the bottom, faint grain against banding and a thin light edge.
    pub fn base(&self, ctx: &Context, t: &PanelTheme, rect: Rect, radius: f32) -> Shape {
        let radius = CornerRadius::from(t.px(radius));
        let layer = |fill: Color32| RectShape::filled(rect, radius, fill);
        let mut shapes = vec![shadow(t, 12.0, 48.0, 140).as_shape(rect, radius).into()];
        shapes.push(layer(t.base).into());
        if let Some(glass) = self.glass {
            let behind = layer(Color32::WHITE).with_texture(glass.texture, glass.behind(rect));
            shapes.push(behind.into());
            shapes.push(layer(with_alpha(t.base, t.tint())).into());
        } else if let Some(art) = self.art {
            // Only during the cross-fade is there a previous cover.
            let previous = art.previous.filter(|_| art.fade < 1.0).map(|a| (a, 1.0));
            let covers = previous
                .into_iter()
                .chain(art.current.map(|a| (a, art.fade)));
            shapes.extend(covers.flat_map(|(art, opacity)| cover(t, art, opacity, rect, radius)));
            shapes.push(layer(with_alpha(t.base, t.tint())).into());
        }
        let foot = layer(with_alpha(t.foot, FOOT));
        shapes.push(foot.with_texture(ramp(ctx), RAMP_DOWN).into());
        let (grain, uv) = backdrop::grain_texture(ctx, rect);
        shapes.push(layer(Color32::WHITE).with_texture(grain, uv).into());
        let [dark, light] = GLASS_EDGE;
        let edge = with_alpha(Color32::WHITE, lerp(dark, light, t.light));
        let edge = Stroke::new(t.px(1.0), edge);
        shapes.push(RectShape::stroke(rect, radius, edge, StrokeKind::Inside).into());
        Shape::Vec(shapes)
    }

    /// The covers in an area over `rect` that is inset in a panel: their soft colours at their
    /// clearest in the middle, gone in the corners. Nothing without a cover.
    pub fn breath(&self, t: &PanelTheme, rect: Rect) -> Vec<Shape> {
        let Some(art) = self.art else {
            return vec![];
        };
        // Together the covers of a cross-fade are as clear as one.
        let previous = art.previous.filter(|_| art.fade < 1.0);
        let previous = previous.map(|cover| (cover, 1.0 - art.fade));
        let covers = previous.into_iter().chain(art.current.map(|cover| {
            let shown = if previous.is_some() { art.fade } else { 1.0 };
            (cover, shown)
        }));
        let covers = covers.map(|(cover, shown)| Shape::mesh(breath(t, cover, shown, rect)));
        covers.collect()
    }

    /// The face of what floats over `panel`, which has a base of this material: solid, with the look
    /// that the panel has there, and `step`, a translucent colour, on it. `around` is its outline,
    /// as for [`filled`].
    pub fn face(
        &self,
        t: &PanelTheme,
        panel: Rect,
        around: &[Pos2],
        step: Color32,
        soft: f32,
    ) -> Shape {
        let plain = |color: &dyn Fn(Pos2) -> Color32| {
            let white = TextureId::default();
            Shape::mesh(filled(white, around, soft, |i| {
                (WHITE_UV, color(around[i]))
            }))
        };
        let mut shapes = vec![plain(&|_| t.base)];
        if let Some(glass) = self.glass {
            let part = glass.behind(panel);
            let behind = filled(glass.texture, around, soft, |i| {
                let at = (around[i] - panel.min) / panel.size();
                (part.lerp_inside(at), Color32::WHITE)
            });
            shapes.push(Shape::mesh(behind));
        }
        let tint = with_alpha(t.base, t.tint());
        shapes.push(plain(&|at| {
            let down = (at.y - panel.top()) / panel.height();
            let foot = with_alpha(t.foot, FOOT * down.clamp(0.0, 1.0));
            tint.blend(foot).blend(step)
        }));
        Shape::Vec(shapes)
    }
}

/// The thin edge of an area over `rect` in the accent's hue, a little stronger towards the bottom.
pub(super) fn accent_edge(t: &PanelTheme, rect: Rect, radius: f32) -> Shape {
    let mut points = vec![];
    path::rounded_rectangle(&mut points, RoundedRect::new(rect, radius));
    let (accent, [top, bottom]) = (t.accent, WELL_EDGE);
    let color = move |_: Rect, at: Pos2| {
        let down = ((at.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
        with_alpha(accent, lerp(top, bottom, down))
    };
    let stroke = PathStroke::new_uv(t.px(1.0), color).with_kind(StrokeKind::Inside);
    Shape::Path(PathShape {
        points,
        closed: true,
        fill: Color32::TRANSPARENT,
        stroke,
    })
}

/// The cover `art` in the base over `rect`, below its tint, with `opacity` over what is there: its
/// colour field, too soft to show a shape behind text.
fn cover(
    t: &PanelTheme,
    art: &ArtTextures,
    opacity: f32,
    rect: Rect,
    radius: CornerRadius,
) -> [Shape; 2] {
    let brightness = lerp(dimming(art), 1.0, t.light);
    let color = Color32::BLACK.lerp_to_gamma(Color32::WHITE, brightness);
    let strength = lerp(1.0, strength(art), t.light) * opacity;
    let uv = crop(art.field.size_vec2(), rect.size());
    let field = RectShape::filled(rect, radius, with_alpha(color, strength));
    [
        // What a paler cover leaves open is the base, not the cover before it.
        RectShape::filled(rect, radius, with_alpha(t.base, opacity)).into(),
        field.with_texture(art.field.id(), uv).into(),
    ]
}

/// The colours of `art` over `rect`, fading from its middle to its corners, with this share of the
/// opacity that they have in an inset area.
fn breath(t: &PanelTheme, art: &ArtTextures, shown: f32, rect: Rect) -> Mesh {
    let most = BREATH * shown * lerp(1.0, BREATH_LIGHT * strength(art) / MOST_COVER, t.light);
    let brightness = lerp(BREATH_DIM * dimming(art) / DARK_DIM, 1.0, t.light);
    let color = Color32::BLACK.lerp_to_gamma(Color32::WHITE, brightness);
    let uv = crop(art.field.size_vec2(), rect.size());
    let mut mesh = Mesh::with_texture(art.field.id());
    let places = 0..=BREATH_CELLS;
    for (y, x) in places
        .clone()
        .flat_map(|y| places.clone().map(move |x| (y, x)))
    {
        let share = Vec2::new(x as f32, y as f32) / BREATH_CELLS as f32;
        let away = (share - Vec2::splat(0.5)).length();
        let [near, far] = BREATH_REACH;
        let left = ((far - away) / (far - near)).clamp(0.0, 1.0);
        mesh.vertices.push(Vertex {
            pos: rect.lerp_inside(share),
            uv: uv.lerp_inside(share),
            color: with_alpha(color, most * left),
        });
    }
    let row = BREATH_CELLS + 1;
    for (y, x) in (0..BREATH_CELLS).flat_map(|y| (0..BREATH_CELLS).map(move |x| (y, x))) {
        let corner = y * row + x;
        mesh.add_triangle(corner, corner + 1, corner + row);
        mesh.add_triangle(corner + 1, corner + row, corner + row + 1);
    }
    mesh
}

/// What the colours of a cover are multiplied by in dark panels. Bright covers are darkened more,
/// so that the panels stay calm, and none gets brighter than
/// [`BRIGHTEST_TEXEL`].
fn dimming(art: &ArtTextures) -> f32 {
    let mean = (COVER_BRIGHTNESS / art.brightness.max(COVER_BRIGHTNESS)).powf(1.0 / 2.2);
    DARK_DIM * mean.min(art.field_tone.dim)
}

/// Opacity of a cover in light panels: less for a dark one, which would leave the base muddy.
fn strength(art: &ArtTextures) -> f32 {
    let share = (art.brightness / LIGHT_COVER).min(1.0);
    lerp(DARK_COVER, MOST_COVER, share.sqrt())
}

/// A convex shape filled with a texture, with edges as `soft` as a pixel is wide. The outline
/// `around` goes clockwise from its left end along the top and back along the bottom, with as many
/// points on both, each above its counterpart. `look` gives each its place in the texture and its
/// colour.
pub fn filled(
    texture: TextureId,
    around: &[Pos2],
    soft: f32,
    look: impl Fn(usize) -> (Pos2, Color32),
) -> Mesh {
    let n = around.len();
    let mut mesh = Mesh::with_texture(texture);
    for (i, at) in around.iter().enumerate() {
        let way = (around[(i + 1) % n] - around[(i + n - 1) % n]).normalized();
        let out = Vec2::new(way.y, -way.x) * soft / 2.0;
        let (uv, color) = look(i);
        for (pos, color) in [(*at - out, color), (*at + out, Color32::TRANSPARENT)] {
            mesh.vertices.push(Vertex { pos, uv, color });
        }
    }
    let [inner, outer] = [|i: usize| 2 * i as u32, |i: usize| 2 * i as u32 + 1];
    for i in 0..n {
        let next = (i + 1) % n;
        mesh.add_triangle(inner(i), outer(i), outer(next));
        mesh.add_triangle(inner(i), outer(next), inner(next));
    }
    for top in 0..n / 2 - 1 {
        let bottom = n - 1 - top;
        mesh.add_triangle(inner(top), inner(top + 1), inner(bottom));
        mesh.add_triangle(inner(top + 1), inner(bottom), inner(bottom - 1));
    }
    mesh
}

/// The part of an image of size `image` that fills an area of size `target` without being
/// distorted.
pub fn crop(image: Vec2, target: Vec2) -> Rect {
    let cover = cover_rect(image, Rect::from_min_size(Pos2::ZERO, target));
    Rect::from_center_size(FULL_UV.center(), target / cover.size())
}

/// White, transparent in the upper texel and opaque in the lower one; [`RAMP_DOWN`] is
/// the part to paint, tinted, as a gradient.
fn ramp(ctx: &Context) -> TextureId {
    let id = Id::unique("surface-ramp");
    let made = ctx.data(|d| d.get_temp::<TextureHandle>(id));
    let texture = made.unwrap_or_else(|| {
        let pixels = vec![Color32::TRANSPARENT, Color32::WHITE];
        let image = ColorImage::new([1, 2], pixels);
        let texture = ctx.load_texture("surface-ramp", image, TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
        texture
    });
    texture.id()
}

/// A soft shadow `below` what casts it, black at `alpha` of 255.
pub fn shadow(t: &PanelTheme, below: f32, blur: f32, alpha: u8) -> Shadow {
    Shadow {
        offset: [0, t.px(below).round() as i8],
        blur: t.px(blur).round() as u8,
        spread: 0,
        color: Color32::from_black_alpha(alpha),
    }
}

/// A surface filled with `fill`, one of the theme's levels, with a lighter top edge.
pub fn raised(
    t: &PanelTheme,
    rect: Rect,
    radius: impl Into<CornerRadius>,
    fill: Color32,
) -> [Shape; 2] {
    let radius = radius.into();
    let mut face = rect;
    face.min.y += t.px(1.0);
    [
        RectShape::filled(rect, radius, t.edge(fill)).into(),
        RectShape::filled(face, radius, fill).into(),
    ]
}

/// What rests on a panel, or on something that does: a faint step lighter, with an edge that is
/// fainter still.
pub fn resting(t: &PanelTheme, rect: Rect, radius: impl Into<CornerRadius>) -> Shape {
    let edge = Stroke::new(t.px(1.0), t.step_edge());
    RectShape::new(rect, radius, t.step, edge, StrokeKind::Inside).into()
}

/// The fill of a main action, of a switch that is on and of the play button: the accent, flat. `lit`
/// is that of [`PanelTheme::lit_accent`].
pub fn fill_accent(
    painter: &Painter,
    t: &PanelTheme,
    rect: Rect,
    radius: impl Into<CornerRadius>,
    lit: f32,
) {
    painter.rect_filled(rect, radius, t.lit_accent(lit));
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};

    use super::super::super::panel_theme::{BRIGHTEST_TEXEL, DARKEST_TEXEL};
    use super::super::super::scheme::{contrast, luminance, mix, to_hsl, Scheme};
    use super::super::WINDOW_RADIUS;
    use super::*;
    use crate::art::{cover_images, upload, ArtImages};

    const WINDOW: Vec2 = Vec2::new(1920.0, 1080.0);
    const RED: [u8; 3] = [200, 30, 40];
    const BLUE: [u8; 3] = [30, 60, 200];

    fn images(width: u32, height: u32, color: impl Fn(u32, u32) -> [u8; 3]) -> ArtImages {
        let cover = RgbImage::from_fn(width, height, |x, y| Rgb(color(x, y)));
        cover_images(cover.into(), None)
    }

    fn art(ctx: &Context, color: [u8; 3]) -> ArtTextures {
        upload(ctx, "song", images(32, 32, |_, _| color))
    }

    fn view<'a>(current: &'a ArtTextures, previous: &'a ArtTextures, fade: f32) -> ArtView<'a> {
        ArtView {
            current: Some(current),
            previous: Some(previous),
            fade,
            ..Default::default()
        }
    }

    /// The textures that `material` has in the base of a window, from the lowest up.
    fn textures(ctx: &Context, material: &Material, light: bool) -> Vec<TextureId> {
        let t = material.theme(light, WINDOW);
        let rect = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(1184.0, 614.0));
        let Shape::Vec(shapes) = material.base(ctx, &t, rect, WINDOW_RADIUS) else {
            panic!("the base is several shapes");
        };
        let texture = |shape: &Shape| match shape {
            Shape::Rect(rect) => Some(rect.fill_texture_id()),
            _ => None,
        };
        let drawn = shapes.iter().filter_map(texture);
        drawn.filter(|&id| id != TextureId::default()).collect()
    }

    #[test]
    fn the_cover_is_in_the_base_only_with_album_colours() {
        let ctx = Context::default();
        let red = art(&ctx, RED);
        let shown = view(&red, &red, 1.0);
        for light in [false, true] {
            let with = textures(&ctx, &Material::new(shown, true), light);
            assert!(with.contains(&red.field.id()), "light {light}");
            for (without, name) in [
                (Material::new(shown, false), "album colours off"),
                (Material::new(ArtView::default(), true), "no cover"),
                (Material::default(), "neutral"),
            ] {
                let neutral = PanelTheme::new(None, light, WINDOW);
                assert_eq!(without.theme(light, WINDOW), neutral, "{name}");
                let own = [ramp(&ctx), textures(&ctx, &without, light)[1]];
                assert_eq!(textures(&ctx, &without, light), own, "{name}");
                assert!(!own.contains(&red.field.id()), "{name}");
                // The cover is all that the base has more.
                assert_eq!(with[1..], own, "{name}");
            }
        }
    }

    #[test]
    fn the_previous_cover_is_there_only_during_the_fade() {
        let ctx = Context::default();
        let (red, blue) = (art(&ctx, RED), art(&ctx, BLUE));
        for light in [false, true] {
            let covers = |fade| {
                let mut ids = textures(&ctx, &Material::new(view(&blue, &red, fade), true), light);
                ids.truncate(ids.len() - 2);
                ids
            };
            assert_eq!(covers(0.4), [red.field.id(), blue.field.id()]);
            assert_eq!(covers(1.0), [blue.field.id()]);
        }
    }

    #[test]
    fn colours_come_from_the_cover_whatever_the_display_shows() {
        let ctx = Context::default();
        let mut red = art(&ctx, RED);
        let artist = Scheme::from_art(Color32::from_rgb(30, 60, 200));
        red.artist_scheme = Some(artist);
        let shown = ArtView {
            artist_colours: true,
            switch: Some((artist, 0.5)),
            ..view(&red, &red, 1.0)
        };
        assert_eq!(
            shown.scheme().primary,
            artist.primary.lerp_to_gamma(artist.primary, 0.5)
        );
        let plain = view(&red, &red, 1.0);
        let [shown, cover] = [shown, plain].map(|art| Material::new(art, true));
        assert_eq!(shown.theme(false, WINDOW), cover.theme(false, WINDOW));
        assert_ne!(red.scheme.primary, artist.primary);
    }

    /// The texts are measured against the base with a texel of [`BRIGHTEST_TEXEL`] in dark panels.
    #[test]
    fn no_cover_is_brighter_than_the_texts_allow() {
        let ctx = Context::default();
        let most = luminance(Color32::from_gray(BRIGHTEST_TEXEL));
        let white = [255; 3];
        let spot = |x: u32, y: u32| if x < 20 && y < 20 { white } else { [0; 3] };
        let sides = |x: u32, _: u32| if (32..64).contains(&x) { [0; 3] } else { white };
        let mut covers = vec![images(64, 64, spot), images(96, 32, sides)];
        for color in [
            white,
            [0, 255, 0],
            [255, 255, 0],
            [255, 0, 0],
            [0, 255, 255],
        ] {
            covers.push(images(32, 32, |_, _| color));
            covers.push(images(64, 64, |x, _| if x < 24 { color } else { [0; 3] }));
        }
        for (i, images) in covers.into_iter().enumerate() {
            let pixels = images.field.pixels.clone();
            let dim = dimming(&upload(&ctx, "song", images));
            let dark = |c: Color32| Color32::BLACK.lerp_to_gamma(c, dim);
            let brightest = pixels.into_iter().map(|c| luminance(dark(c)));
            let brightest = brightest.fold(0.0, f32::max);
            assert!(brightest <= most, "cover {i}: {brightest} over {most}");
        }
    }

    const SKY: [u8; 3] = [90, 150, 200];
    const SAND: [u8; 3] = [240, 215, 160];
    const CORAL: [u8; 3] = [235, 120, 100];

    /// A cover of vertical stripes, each as wide as its share.
    fn striped(ctx: &Context, stripes: &[(u32, [u8; 3])]) -> ArtTextures {
        let colors = stripes.iter().flat_map(|&(n, c)| vec![c; n as usize]);
        let colors: Vec<_> = colors.collect();
        let width = colors.len() as u32;
        upload(ctx, "song", images(width, width, |x, _| colors[x as usize]))
    }

    fn theme(art: &ArtTextures, light: bool) -> PanelTheme {
        Material::new(view(art, art, 1.0), true).theme(light, WINDOW)
    }

    /// Every colour role of `t`.
    fn roles(t: &PanelTheme) -> Vec<(&'static str, Color32)> {
        vec![
            ("scrim", t.scrim),
            ("base", t.base),
            ("foot", t.foot),
            ("card", t.card),
            ("control", t.control),
            ("selected", t.selected),
            ("heading", t.heading),
            ("text", t.text),
            ("body", t.body),
            ("muted", t.muted),
            ("outline", t.outline),
            ("accent", t.accent),
            ("on accent", t.on_accent),
            ("warning", t.warning),
        ]
    }

    /// Difference between the largest and the smallest channel.
    fn chroma(c: Color32) -> u8 {
        let [r, g, b, _] = c.to_array();
        r.max(g).max(b) - r.min(g).min(b)
    }

    fn turn(a: f32, b: f32) -> f32 {
        let turn = (a - b).abs();
        turn.min(360.0 - turn)
    }

    /// Mostly teal with a good deal of orange, whose average is neither.
    fn two_hues(ctx: &Context) -> ArtTextures {
        striped(ctx, &[(18, [20, 130, 140]), (14, [230, 120, 40])])
    }

    #[test]
    fn levels_and_accent_have_the_hue_of_the_leading_colour() {
        let ctx = Context::default();
        let covers = [
            ("two hues", two_hues(&ctx)),
            (
                "bright",
                striped(&ctx, &[(14, SAND), (12, SKY), (6, CORAL)]),
            ),
            (
                "muted",
                striped(&ctx, &[(20, [130, 95, 70]), (12, [70, 80, 95])]),
            ),
            ("one hue", striped(&ctx, &[(32, [140, 40, 170])])),
        ];
        let average = to_hsl(covers[0].1.scheme.primary)[0];
        let lead = to_hsl(covers[0].1.palette[0])[0];
        assert!(turn(average, lead) > 30.0, "{average} {lead}");
        for (name, art) in &covers {
            let lead = to_hsl(art.palette[0])[0];
            for light in [false, true] {
                let t = theme(art, light);
                assert!(chroma(t.accent) > 40, "{name} {light} {:?}", t.accent);
                for (role, color) in [
                    ("base", t.base),
                    ("foot", t.foot),
                    ("card", t.card),
                    ("control", t.control),
                    ("selected", t.selected),
                    ("accent", t.accent),
                ] {
                    // Rounding to 8 bits moves the hue of what is nearly grey.
                    let near = 1.0 + 90.0 / f32::from(chroma(color).max(1));
                    let hue = to_hsl(color)[0];
                    assert!(
                        turn(hue, lead) <= near,
                        "{name} {light} {role} {hue} {lead}"
                    );
                }
            }
        }
    }

    #[test]
    fn grey_covers_stay_grey() {
        let ctx = Context::default();
        let grey = striped(&ctx, &[(16, [120; 3]), (16, [60; 3])]);
        let square = art(&ctx, [80; 3]);
        let colourful = two_hues(&ctx);
        for light in [false, true] {
            for (name, material) in [
                ("grey", Material::new(view(&grey, &grey, 1.0), true)),
                ("no art", Material::new(view(&square, &square, 1.0), true)),
                ("no cover", Material::new(ArtView::default(), true)),
                (
                    "colours off",
                    Material::new(view(&colourful, &colourful, 1.0), false),
                ),
            ] {
                let t = material.theme(light, WINDOW);
                for (role, color) in roles(&t) {
                    let grey = role == "warning" || chroma(color) <= 2;
                    assert!(grey, "{name} {light} {role} {color:?}");
                }
            }
            // A tinge of white is no colour to take the hue from, though its saturation is high.
            let cream = striped(&ctx, &[(30, [250, 245, 240]), (2, [30; 3])]);
            assert!(to_hsl(cream.palette[0])[1] > 0.3);
            let average = (&cream.scheme, Color32::GRAY);
            let average = PanelTheme::new(Some(average), light, WINDOW);
            assert_eq!(theme(&cream, light), average);
        }
    }

    #[test]
    fn colours_go_from_one_cover_to_the_next_without_a_jump() {
        let ctx = Context::default();
        let [red, cyan, grey, violet, yellow] = [
            RED,
            [30, 200, 190],
            [120; 3],
            [140, 40, 170],
            [250, 220, 40],
        ]
        .map(|color| art(&ctx, color));
        let two = two_hues(&ctx);
        for (i, (from, to)) in [
            (&red, &cyan),
            (&violet, &yellow),
            (&grey, &red),
            (&yellow, &grey),
            (&two, &red),
        ]
        .into_iter()
        .enumerate()
        {
            for light in [false, true] {
                let at = |step: u8| {
                    let fade = f32::from(step) / 50.0;
                    Material::new(view(to, from, fade), true).theme(light, WINDOW)
                };
                assert_eq!(at(0), theme(from, light));
                assert_eq!(at(50), theme(to, light));
                for step in 0..50 {
                    let (before, after) = (at(step), at(step + 1));
                    for ((role, a), (_, b)) in roles(&before).into_iter().zip(roles(&after)) {
                        let far = (0..3).map(|c| a[c].abs_diff(b[c])).max();
                        assert!(far <= Some(6), "{i} {light} {role} {step} {a:?} {b:?}");
                    }
                    // The texts stay readable on the way.
                    let t = after;
                    let texel = if light {
                        DARKEST_TEXEL
                    } else {
                        BRIGHTEST_TEXEL
                    };
                    let base = mix(t.base, Color32::from_gray(texel), t.tint());
                    let one = base.blend(t.step);
                    let two = one.blend(t.step);
                    let accent = if light { 4.5 } else { 6.0 };
                    for surface in [base, one, two, t.card, t.control, t.lit(t.control, 1.0)] {
                        for (role, min) in [
                            (t.heading, 9.0),
                            (t.text, 7.0),
                            (t.body, 4.5),
                            (t.accent, accent),
                            (t.muted, 3.5),
                            (t.outline, 3.0),
                        ] {
                            // Rounding both colours may cost a little.
                            let ratio = contrast(role, surface);
                            assert!(ratio >= 0.99 * min, "{i} {light} {step} {ratio} {min}");
                        }
                    }
                    for lit in [-1.0, 0.0, 1.0] {
                        let ratio = contrast(t.on_accent, t.lit_accent(lit));
                        assert!(ratio >= 0.99 * 4.5, "{i} {light} {step} {ratio}");
                    }
                }
            }
        }
    }

    /// The part of the glass that a panel paints is the part behind it, whatever the size and the
    /// scale of Encore's window are, and it takes the place of the cover.
    #[test]
    fn the_glass_shows_what_is_behind_a_panel() {
        let ctx = Context::default();
        let red = art(&ctx, RED);
        let texture = TextureId::User(7);
        for window in [[640.0, 480.0], [1920.0, 1080.0], [3840.0, 2160.0]] {
            let window = Vec2::from(window);
            // The texture may show a little less than all of the window.
            let over = Rect::from_min_size(Pos2::ZERO, window - Vec2::new(6.0, 3.0));
            let pane = Some(Pane { texture, over });
            for shown in [view(&red, &red, 1.0), ArtView::default()] {
                let material = Material::new(shown, true).over(pane);
                let t = material.theme(false, window);
                let rect = Rect::from_min_size((0.2 * window).to_pos2(), 0.5 * window);
                let base = material.base(&ctx, &t, rect, WINDOW_RADIUS);
                let Shape::Vec(shapes) = base else {
                    panic!("the base is several shapes");
                };
                let rects = shapes.iter().filter_map(|shape| match shape {
                    Shape::Rect(rect) => Some(rect),
                    _ => None,
                });
                let rects: Vec<_> = rects.collect();
                let of = |id| {
                    rects
                        .iter()
                        .filter(move |rect| rect.fill_texture_id() == id)
                };
                assert_eq!(of(red.field.id()).count(), 0);
                let [glass] = of(texture).collect::<Vec<_>>()[..] else {
                    panic!("one layer of glass");
                };
                let uv = glass.brush.as_ref().expect("a texture").uv;
                let at = |uv: Pos2| over.min + uv.to_vec2() * over.size();
                assert!(at(uv.min).distance(rect.min) < 0.1, "{window} {uv:?}");
                assert!(at(uv.max).distance(rect.max) < 0.1, "{window} {uv:?}");
                assert_eq!(glass.rect, rect);
                // Something opaque is below it, and the tint above it.
                assert!(rects.iter().any(|r| r.fill == t.base && r.rect == rect));
                let tint = with_alpha(t.base, t.tint());
                assert!(rects.iter().any(|r| r.fill == tint));
            }
        }
    }

    #[test]
    fn a_main_action_is_flat() {
        let ctx = Context::default();
        let t = PanelTheme::default();
        let input = egui::RawInput::default();
        for lit in [-1.0, 0.0, 1.0] {
            let mut output = ctx.run_ui(input.clone(), |ui| {
                let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(40.0));
                let before = ui.painter().add(Shape::Noop);
                fill_accent(ui.painter(), &t, rect, 8.0, lit);
                let after = ui.painter().add(Shape::Noop);
                assert_eq!(after.0 - before.0, 2);
            });
            output.textures_delta.clear();
            let fills = output.shapes.iter().filter_map(|shape| match &shape.shape {
                Shape::Rect(rect) => Some((rect.fill, rect.blur_width, rect.brush.is_some())),
                _ => None,
            });
            assert_eq!(fills.collect::<Vec<_>>(), [(t.lit_accent(lit), 0.0, false)]);
        }
    }

    #[test]
    fn the_display_keeps_its_colours_whatever_leads_the_cover() {
        let ctx = Context::default();
        let teal = two_hues(&ctx);
        let mut orange = teal.clone();
        orange.palette.reverse();
        let [a, b] = [&teal, &orange].map(|art| view(art, art, 1.0));
        assert_eq!(a.scheme(), b.scheme());
        let [a, b] = [a, b].map(|art| Material::new(art, true).theme(false, WINDOW));
        assert_ne!(a.accent, b.accent);
    }

    #[test]
    fn covers_fill_the_base_undistorted() {
        let target = Vec2::new(1184.0, 614.0);
        let image = Vec2::splat(128.0);
        let uv = crop(image, target);
        assert!(FULL_UV.contains_rect(uv), "{uv:?}");
        let part = uv.size() * image;
        assert!(
            (part.x / part.y - target.x / target.y).abs() < 1e-3,
            "{uv:?}"
        );
        assert!((uv.width() - 1.0).abs() < 1e-6 && uv.center() == FULL_UV.center());
    }

    #[test]
    fn what_floats_over_a_panel_is_solid_and_looks_like_it() {
        let t = PanelTheme::default();
        let panel = Rect::from_min_size(Pos2::new(300.0, 100.0), Vec2::new(900.0, 700.0));
        let glass = Pane {
            texture: TextureId::User(3),
            over: Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0)),
        };
        let material = Material::default().over(Some(glass));
        let place = Rect::from_min_size(Pos2::new(400.0, 200.0), Vec2::new(200.0, 300.0));
        let around = [
            place.left_top(),
            place.right_top(),
            place.right_bottom(),
            place.left_bottom(),
        ];
        let Shape::Vec(layers) = material.face(&t, panel, &around, t.step, 1.0) else {
            panic!("one shape for each layer");
        };
        let layers = layers.iter().map(|layer| match layer {
            Shape::Mesh(mesh) => mesh,
            _ => panic!("a mesh"),
        });
        let [solid, behind, tint] = layers.collect::<Vec<_>>()[..] else {
            panic!("three layers");
        };
        // Nothing shows through but at the soft edge around it.
        for pair in solid.vertices.chunks(2) {
            assert_eq!((pair[0].color, pair[1].color.a()), (t.base, 0));
        }
        let area = |i: &[u32]| {
            let [a, b, c] = [0, 1, 2].map(|k| solid.vertices[i[k] as usize].pos);
            let [b, c] = [b - a, c - a];
            (b.x * c.y - b.y * c.x).abs() / 2.0
        };
        let all: f32 = solid.indices.chunks(3).map(area).sum();
        assert!(
            all >= place.area() && all < place.expand(1.0).area(),
            "{all}"
        );
        // The glass is the part behind it.
        for (at, vertex) in around.iter().zip(behind.vertices.iter().step_by(2)) {
            let expected = glass.behind(Rect::from_min_max(*at, *at)).min;
            assert!((vertex.uv - expected).length() < 1e-4, "{at}");
        }
        // The tint hides as much of it as that of the panel, or more with the step on it.
        let hides = f32::from(tint.vertices[0].color.a()) / 255.0;
        assert!(hides >= t.tint() && hides < 0.95, "{hides}");
    }

    #[test]
    fn an_inset_area_has_the_covers_in_its_middle_and_not_in_its_corners() {
        let ctx = Context::default();
        let (red, blue) = (art(&ctx, RED), art(&ctx, BLUE));
        let rect = Rect::from_min_size(Pos2::new(40.0, 20.0), Vec2::new(420.0, 600.0));
        let clear = |material: &Material, light: bool| -> Vec<f32> {
            let t = material.theme(light, WINDOW);
            let shapes = material.breath(&t, rect);
            let most = shapes.iter().map(|shape| {
                let Shape::Mesh(mesh) = shape else {
                    panic!("a mesh");
                };
                assert_ne!(mesh.texture_id, TextureId::default());
                assert_eq!(mesh.calc_bounds(), rect);
                for corner in [rect.min, rect.max, rect.left_bottom(), rect.right_top()] {
                    let at = mesh.vertices.iter().find(|v| v.pos == corner);
                    assert_eq!(at.expect("a corner").color, Color32::TRANSPARENT);
                }
                let alpha = mesh.vertices.iter().map(|v| v.color.a()).max();
                f32::from(alpha.expect("a point")) / 255.0
            });
            most.collect()
        };
        for light in [false, true] {
            assert!(clear(&Material::default(), light).is_empty());
            assert!(clear(&Material::new(view(&red, &blue, 1.0), false), light).is_empty());
            let one = clear(&Material::new(view(&red, &blue, 1.0), true), light);
            assert!(
                one.len() == 1 && one[0] > 0.01 && one[0] <= BREATH + 0.01,
                "{one:?}"
            );
            // Both covers of a cross-fade together are as clear as one.
            let two = clear(&Material::new(view(&red, &red, 0.5), true), light);
            assert_eq!(two.len(), 2);
            assert!((two[0] + two[1] - one[0]).abs() < 0.02, "{two:?} {one:?}");
        }
    }

    /// Texts can be read where a cover is at its clearest.
    #[test]
    fn texts_can_be_read_in_an_inset_area() {
        let ctx = Context::default();
        let greys = [0, 60, 128, 200, 255].map(|v| [v; 3]);
        for color in greys.into_iter().chain([RED, BLUE, [250, 220, 40]]) {
            let cover = art(&ctx, color);
            for light in [false, true] {
                let material = Material::new(view(&cover, &cover, 1.0), true);
                let t = material.theme(light, WINDOW);
                let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(300.0));
                let Shape::Mesh(mesh) = &material.breath(&t, rect)[0] else {
                    panic!("a mesh");
                };
                let middle = mesh.vertices.iter().max_by_key(|v| v.color.a());
                let tint = middle.expect("a point").color;
                // The soft colours of a plain cover are its own.
                let [r, g, b] = color;
                let on = t.card.blend(tint * Color32::from_rgb(r, g, b));
                for ink in [t.body, t.heading, t.accent] {
                    let clear = contrast(ink, on);
                    assert!(clear >= 4.5, "{color:?} {light} {ink:?} {clear}");
                }
            }
        }
    }
}
