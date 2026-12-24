//! What the panels' surfaces are made of: the base of a window with the cover in it, the levels
//! raised above it, and the glowing fill of the main controls. Everything here is opaque, so
//! nothing of the display shows through a panel.

use egui::epaint::{CornerRadius, RectShape, Shadow};
use egui::{
    Color32, ColorImage, Context, Id, Painter, Pos2, Rect, Shape, TextureHandle, TextureId,
    TextureOptions, Vec2,
};

use super::super::backdrop;
use super::super::panel_theme::{PanelTheme, FOOT};
use super::super::scheme::Scheme;
use super::super::widgets::lerp;
use super::super::{cover_rect, with_alpha, ArtView, FULL_UV};
use super::WINDOW_RADIUS;
use crate::art::ArtTextures;

/// Brightness of a cover in the base of dark panels, and the mean luminance from which on it is
/// darkened further.
const DARK_DIM: f32 = 0.55;
const COVER_BRIGHTNESS: f32 = 0.11;
/// Opacity of a black cover in the base of light panels, and the mean luminance from which on a
/// cover has its full opacity.
const DARK_COVER: f32 = 0.2;
const LIGHT_COVER: f32 = 0.35;

/// Opacity of the level of the sidebar and of the strip over the base.
const SIDE: f32 = 0.55;

/// The colour ramp from transparent at the top to opaque at the bottom, over the whole of a
/// rect: between the middles of the texture's two texels.
const RAMP_DOWN: Rect = Rect::from_min_max(Pos2::new(0.0, 0.25), Pos2::new(1.0, 0.75));
/// The same from opaque at the top to transparent at the bottom.
const RAMP_UP: Rect = Rect::from_min_max(Pos2::new(0.0, 0.75), Pos2::new(1.0, 0.25));

/// The song's cover, which the panels take their colours and the texture of their base from,
/// whatever image the display uses. Without one, or with album colours off, they are neutral.
#[derive(Clone, Copy, Default)]
pub struct Material<'a> {
    art: Option<ArtView<'a>>,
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
        }
    }

    /// The cover's colours, following the cross-fade between two songs.
    pub fn scheme(&self) -> Option<Scheme> {
        self.art.map(|art| art.scheme())
    }

    /// The base of a window over `rect`, with its shadow: the covers, strongly tinted, with more
    /// of their hue towards the bottom, and faint grain against banding.
    pub fn base(&self, ctx: &Context, t: &PanelTheme, rect: Rect) -> Shape {
        let radius = CornerRadius::from(t.px(WINDOW_RADIUS));
        let layer = |fill: Color32| RectShape::filled(rect, radius, fill);
        let [edge, fill] = raised(t, rect, radius, t.base);
        let mut shapes = vec![shadow(t, 12.0, 48.0, 140).as_shape(rect, radius).into()];
        shapes.extend([edge, fill]);
        if let Some(art) = self.art {
            // Only during the cross-fade is there a previous cover.
            let previous = art.previous.filter(|_| art.fade < 1.0).map(|a| (a, 1.0));
            let covers = previous
                .into_iter()
                .chain(art.current.map(|a| (a, art.fade)));
            shapes.extend(covers.flat_map(|(art, opacity)| cover(t, art, opacity, rect)));
            shapes.push(layer(with_alpha(t.base, t.tint())).into());
        }
        let foot = layer(with_alpha(t.foot, FOOT));
        shapes.push(foot.with_texture(ramp(ctx), RAMP_DOWN).into());
        let (grain, uv) = backdrop::grain_texture(ctx, rect);
        shapes.push(layer(Color32::WHITE).with_texture(grain, uv).into());
        Shape::Vec(shapes)
    }
}

/// The left side of a window over `rect`, on its base: a level above it, with a little of the cover
/// showing through.
pub fn side(t: &PanelTheme, rect: Rect) -> Shape {
    let radius = t.px(WINDOW_RADIUS).round() as u8;
    let radius = CornerRadius {
        nw: radius,
        sw: radius,
        ..CornerRadius::ZERO
    };
    RectShape::filled(rect, radius, with_alpha(t.recess, SIDE)).into()
}

/// The strip across the bottom of a window over `rect`, right of its [`side`] and level with it.
pub fn strip(t: &PanelTheme, rect: Rect) -> Shape {
    let radius = CornerRadius {
        se: t.px(WINDOW_RADIUS).round() as u8,
        ..CornerRadius::ZERO
    };
    RectShape::filled(rect, radius, with_alpha(t.recess, SIDE)).into()
}

/// The cover `art` in the base over `rect`, below its tint, with `opacity` over what is there: its
/// colour field, too soft to show a shape behind text.
fn cover(t: &PanelTheme, art: &ArtTextures, opacity: f32, rect: Rect) -> [Shape; 2] {
    let radius = CornerRadius::from(t.px(WINDOW_RADIUS));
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

/// What the colours of a cover are multiplied by in dark panels. Bright covers are darkened more,
/// so that the cards still stand out from the base, and none gets brighter than
/// [`BRIGHTEST_TEXEL`].
fn dimming(art: &ArtTextures) -> f32 {
    let mean = (COVER_BRIGHTNESS / art.brightness.max(COVER_BRIGHTNESS)).powf(1.0 / 2.2);
    DARK_DIM * mean.min(art.field_tone.dim)
}

/// Opacity of a cover in light panels: less for a dark one, which would leave the base muddy.
fn strength(art: &ArtTextures) -> f32 {
    let share = (art.brightness / LIGHT_COVER).min(1.0);
    lerp(DARK_COVER, 1.0, share.sqrt())
}

/// The part of an image of size `image` that fills an area of size `target` without being
/// distorted.
pub(super) fn crop(image: Vec2, target: Vec2) -> Rect {
    let cover = cover_rect(image, Rect::from_min_size(Pos2::ZERO, target));
    Rect::from_center_size(FULL_UV.center(), target / cover.size())
}

/// White, transparent in the upper texel and opaque in the lower one; [`RAMP_DOWN`] and
/// [`RAMP_UP`] are the parts to paint, tinted, as a gradient.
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

/// The fill of a main action, of a switch that is on and of the play button: a gradient of two
/// accent tones over a shadow in the accent's hue. `lit` brings it out under the pointer.
pub fn fill_accent(
    painter: &Painter,
    t: &PanelTheme,
    rect: Rect,
    radius: impl Into<CornerRadius>,
    lit: f32,
) {
    let radius = radius.into();
    let [top, bottom] = t.accent_tones.map(|tone| t.lit_accent(tone, lit));
    let shadow = Shadow {
        color: with_alpha(t.accent, 0.3),
        ..shadow(t, 4.0, 14.0, 0)
    };
    painter.add(shadow.as_shape(rect, radius));
    painter.rect_filled(rect, radius, bottom);
    let gradient = RectShape::filled(rect, radius, top);
    painter.add(gradient.with_texture(ramp(painter.ctx()), RAMP_UP));
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};

    use super::super::super::panel_theme::BRIGHTEST_TEXEL;
    use super::super::super::scheme::{contrast, luminance, mix};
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
        let t = PanelTheme::new(material.scheme().as_ref(), light, WINDOW);
        let rect = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(1184.0, 614.0));
        let Shape::Vec(shapes) = material.base(ctx, &t, rect) else {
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
                assert!(without.scheme().is_none(), "{name}");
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
        let scheme = Material::new(shown, true).scheme();
        assert_eq!(scheme.map(|s| s.primary), Some(red.scheme.primary));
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

    #[test]
    fn texts_are_readable_on_the_side_and_the_strip_of_a_window() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0));
        for color in [RED, BLUE, [0; 3], [255; 3], [250, 220, 40]] {
            let scheme = Scheme::from_art(Color32::from_rgb(color[0], color[1], color[2]));
            for (light, texels) in [(false, [0, BRIGHTEST_TEXEL]), (true, [0, 255])] {
                let t = PanelTheme::new(Some(&scheme), light, WINDOW);
                let Shape::Rect(side) = side(&t, rect) else {
                    panic!("the side is one shape");
                };
                let Shape::Rect(strip) = strip(&t, rect) else {
                    panic!("the strip is one shape");
                };
                assert_eq!(side.fill, strip.fill);
                for texel in texels {
                    let top = mix(t.base, Color32::from_gray(texel), t.tint());
                    for base in [top, mix(t.foot, top, FOOT)] {
                        let surface = base.blend(side.fill);
                        for (role, min) in [
                            (t.heading, 9.0),
                            (t.text, 7.0),
                            (t.body, 4.5),
                            (t.accent, 4.5),
                            (t.muted, 3.5),
                            (t.disabled_text(), 3.0),
                        ] {
                            let ratio = contrast(role, surface);
                            assert!(ratio >= min, "{color:?} light {light} {ratio}");
                        }
                    }
                }
            }
        }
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
}
