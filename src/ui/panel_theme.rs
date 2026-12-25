//! Colours and scale of the panels drawn over the layouts (the app window, the clip export panel,
//! the lyrics manager, the notifications): glass with an almost opaque tint in the hue of the cover, and
//! faint steps of lightness on it, dark or light, with the cover's colour as the accent. Without a
//! cover, or with album colours off, they are neutral grey.

use std::time::Instant;

use egui::emath::GuiRounding;
use egui::{Color32, Context, CornerRadius, Shadow, Stroke, Style, Vec2, Visuals};

use super::scheme::{contrast, ensure_contrast, from_hsl, luminance, mix, to_hsl, Scheme};
use super::widgets::lerp;
use super::{with_alpha, ArtView};
use crate::art::ART_FADE;
use crate::config::WindowTheme;

/// Opacity of the gradient to the foot's colour at the bottom of the base.
pub const FOOT: f32 = 0.2;

/// The brightest grey that shows through the tint of dark panels, and the darkest one through that of
/// light ones.
pub const BRIGHTEST_TEXEL: u8 = 150;
pub const DARKEST_TEXEL: u8 = 160;

/// Opacity of the tint. The light of the display is only just felt through it, and the faint steps
/// on it stay visible.
const TINT: f32 = 0.86;

/// Contrast of a step with what it lies on, over a middle tone, so faint that the two look like one
/// surface at first.
const STEP_CONTRAST: f32 = 1.085;
/// The most opacity of the white that a step is made of, of 255.
const MOST_STEP: u8 = 128;

/// What sets dark and light panels apart. Lightness and saturation are those of HSL.
struct Mode {
    /// Lightness of the tint at the top and at the foot of a panel.
    base: f32,
    foot: f32,
    /// Saturation of both, and of other dark tones, for a cover full of colour.
    base_saturation: f32,
    foot_saturation: f32,
    saturation: f32,
    /// The darkest and the lightest grey of what is behind the tint.
    texels: [u8; 2],
    /// Weight of the heading colour in each text role, the rest being the card.
    text: f32,
    body: f32,
    muted: f32,
    outline: f32,
    /// Lightness of the accent for a grey cover and for one full of colour, and its saturation for
    /// the latter.
    accent: [f32; 2],
    accent_saturation: f32,
    /// Contrast of the accent, a fill under text and a colour of its own.
    accent_contrast: f32,
    warning: Color32,
}

const DARK: Mode = Mode {
    base: 0.145,
    foot: 0.12,
    base_saturation: 0.38,
    foot_saturation: 0.6,
    saturation: 0.48,
    texels: [0, BRIGHTEST_TEXEL],
    text: 0.9,
    body: 0.79,
    muted: 0.55,
    outline: 0.74,
    accent: [0.92, 0.68],
    accent_saturation: 0.85,
    accent_contrast: 6.0,
    warning: Color32::from_rgb(240, 190, 100),
};

const LIGHT: Mode = Mode {
    base: 0.9,
    foot: 0.88,
    base_saturation: 0.5,
    foot_saturation: 0.7,
    saturation: 0.6,
    texels: [DARKEST_TEXEL, 255],
    text: 0.92,
    body: 0.82,
    muted: 0.66,
    outline: 0.7,
    accent: [0.2, 0.42],
    accent_saturation: 0.85,
    accent_contrast: 4.5,
    warning: Color32::from_rgb(170, 84, 0),
};

/// Saturation of a cover's primary colour from which on the panels show its hue clearly. Much less
/// is the tinge of a grey cover, which stays grey.
const VIVID_KNEE: f32 = 0.11;
/// Saturation of a cover's primary colour from which on it counts as full of colour.
const VIVID_FULL: f32 = 0.5;
/// Saturation of a cover's leading colour from which on the panels take its hue, and the share of
/// it that the accent has at least, for a cover whose average is dull.
const LEAD_SATURATION: f32 = 0.18;
const LEAD_SHARE: f32 = 0.3;

/// WCAG contrast ratios each role keeps against every surface it can be on.
const HEADING_CONTRAST: f32 = 9.0;
const TEXT_CONTRAST: f32 = 7.0;
const BODY_CONTRAST: f32 = 4.5;
/// Hints and separators.
const MUTED_CONTRAST: f32 = 3.5;
const OUTLINE_CONTRAST: f32 = 3.0;
const ON_ACCENT_CONTRAST: f32 = 4.5;
/// Text of a control that cannot be used, against the control's fill.
const DISABLED_CONTRAST: f32 = 3.0;

/// How much of a step the fill of a disabled control is in dark panels, and the opacity of the heading
/// colour that it is in light ones.
const DISABLED_STEP: f32 = 0.5;
const DISABLED_WEIGHT: f32 = 0.08;
/// Opacity of the heading colour when the control is selected or a primary button, in dark and in light
/// panels.
const DISABLED_ON_WEIGHT: [f32; 2] = [0.07, 0.14];
/// Weight of the accent in a selection, the rest being the panel, in dark and in light panels.
const SELECTED_WEIGHT: [f32; 2] = [0.12, 0.13];
/// Weight of the accent in a control under the pointer that is filled with a level, in dark and in
/// light panels.
const LIT_WEIGHT: [f32; 2] = [0.05, 0.1];
/// Weight of white in the accent under the pointer, and of black in it while it is pressed.
const LIT_ACCENT_WEIGHT: f32 = 0.12;
/// The steps of lightness in which the tint of dark panels gets darker for the texts on them, and
/// how many there are at most.
const LEVEL_STEP: f32 = 0.002;
const LEVEL_STEPS: u8 = 25;
/// The steps in which the accent of light panels gets darker for the white text on it.
const ACCENT_STEP: f32 = 0.03;
/// Opacity of the edge around what rests on a panel.
const STEP_EDGE: f32 = 0.06;
/// Lightness of the scrim.
const SCRIM_LIGHTNESS: f32 = 0.05;
/// Weight of white in the top edge of a surface, in dark and in light panels.
const EDGE_WEIGHT: [f32; 2] = [0.08, 0.7];

/// The window size that the panels' sizes are given for, and the most they grow by.
const REFERENCE: Vec2 = Vec2::new(1920.0, 1080.0);
const MAX_SCALE: f32 = 2.0;

/// Colour roles shared by every panel, all opaque but for `step`; other translucent layers come from
/// [`PanelTheme::layer`] and [`PanelTheme::wash`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelTheme {
    /// Dims the layout behind a panel; each panel applies its own opacity.
    pub scrim: Color32,
    /// The tint of a window's glass at its top and at its foot.
    pub base: Color32,
    pub foot: Color32,
    /// The translucent fill of what rests on a panel, or on something that does: it is a faint step
    /// lighter than what it lies on, wherever that is.
    pub step: Color32,
    /// What the glass looks like over a middle tone with one step on it, and with two: the fill of
    /// what floats by itself, such as notifications, and of what floats above that. What rests on a
    /// panel has the translucent `step` instead, as the glass is not the same everywhere.
    pub card: Color32,
    pub control: Color32,
    /// Fill of what is selected in a list: a search result, the current lyrics, a clip's lines.
    pub selected: Color32,
    /// Titles, headings and values.
    pub heading: Color32,
    /// Key caps, icons and other text that is not a heading.
    pub text: Color32,
    /// Descriptions and labels.
    pub body: Color32,
    /// Hints, separators and other quiet text.
    pub muted: Color32,
    /// Key cap borders.
    pub outline: Color32,
    /// Selected chips, slider fills and handles, and text of the current item.
    pub accent: Color32,
    /// Text and icons on `accent`.
    pub on_accent: Color32,
    /// Warnings, such as a range that cannot be exported.
    pub warning: Color32,
    /// 0 for dark panels, 1 for light ones, and between them during a blend.
    pub light: f32,
    /// Factor from the sizes of a 1920×1080 window to those of the current one; applied by
    /// [`PanelTheme::px`].
    pub scale: f32,
}

impl Default for PanelTheme {
    /// The dark neutral look at the scale of a 1920×1080 window.
    fn default() -> Self {
        Self::new(None, false, REFERENCE)
    }
}

impl PanelTheme {
    /// The `light` or dark theme for a `cover` with this scheme and this leading colour, or the
    /// neutral one without a cover, in a window of size `window`. The hue is that of the leading
    /// colour, as the average of a cover of several colours is a colour it does not have, and so is
    /// the saturation of the tint: an average can be grey where the cover is full of colour.
    pub fn new(cover: Option<(&Scheme, Color32)>, light: bool, window: Vec2) -> Self {
        let (mode, mode_light) = if light { (&LIGHT, 1.0) } else { (&DARK, 0.0) };
        let [average_hue, s, _] = cover.map_or([0.0; 3], |(scheme, _)| to_hsl(scheme.primary));
        let lead = cover.and_then(|(_, lead)| lead_hue(lead));
        let (h, accent_s) = lead.map_or((average_hue, s), |[hue, saturation]| {
            (hue, s.max(LEAD_SHARE * saturation))
        });
        let vivid = vividness(s);
        let level = |lightness, saturation: f32| from_hsl([h, vivid * saturation, lightness]);
        let tint_vivid = cover
            .filter(|_| lead.is_some())
            .map_or(vivid, |(_, lead)| vividness(tinge(lead)));
        let [darkest, lightest] = mode.texels.map(u16::from);
        let middle = Color32::from_gray(((darkest + lightest) / 2) as u8);
        let steps =
            |under: Color32, step: Color32| [under.blend(step), under.blend(step).blend(step)];
        // No accent takes a control under the pointer further than this.
        let lit = |control| mix(glare(mode_light), control, LIT_WEIGHT[usize::from(light)]);
        // Every surface that text can be on with this tint.
        let surfaces = |[base, foot]: [Color32; 2]| {
            let step = step_on(mix(base, middle, TINT));
            base_range(base, foot, mode)
                .into_iter()
                .flat_map(move |under| {
                    let [one, two] = steps(under, step);
                    [under, one, two, lit(two)]
                })
        };
        let by_luminance = |a: &Color32, b: &Color32| luminance(*a).total_cmp(&luminance(*b));
        // Text is lighter than every surface of dark panels and darker than every one of light
        // ones, so what reads on the nearest surface reads on all.
        let nearest = |tints| {
            let surfaces = surfaces(tints);
            let nearest = if light {
                surfaces.min_by(by_luminance)
            } else {
                surfaces.max_by(by_luminance)
            };
            nearest.unwrap_or(Color32::GRAY)
        };
        // Yellows and greens are so bright for their lightness that headings, which can be no more
        // than white, read only on a slightly darker tint.
        let tints = |step: u8| {
            let darker = LEVEL_STEP * f32::from(step);
            [
                (mode.base, mode.base_saturation),
                (mode.foot, mode.foot_saturation),
            ]
            .map(|(lightness, s)| from_hsl([h, tint_vivid * s, lightness - darker]))
        };
        let mut tinted = tints(0);
        for step in 1..=LEVEL_STEPS {
            if light || contrast(Color32::WHITE, nearest(tinted)) >= HEADING_CONTRAST {
                break;
            }
            tinted = tints(step);
        }
        let [base, foot] = tinted;
        let nearest = nearest(tinted);
        let panel = mix(base, middle, TINT);
        let step = step_on(panel);
        let [card, control] = steps(panel, step);

        let on_dark = cover.map_or(Color32::WHITE, |(scheme, _)| match lead {
            Some([hue, _]) => {
                let [_, saturation, lightness] = to_hsl(scheme.text);
                from_hsl([hue, saturation, lightness])
            }
            None => scheme.text,
        });
        let heading = if light { level(0.13, 0.5) } else { on_dark };
        let heading = ensure_contrast(heading, nearest, HEADING_CONTRAST);
        let role = |weight, min| ensure_contrast(mix(heading, card, weight), nearest, min);

        // The accent keeps more colour than the text for a muted cover.
        let accent_vivid = vividness(accent_s);
        let rich = accent_vivid.powf(0.7);
        let [grey, colourful] = mode.accent;
        let accent = [
            h,
            rich * mode.accent_saturation,
            lerp(grey, colourful, accent_vivid),
        ];
        let mut accent = ensure_contrast(from_hsl(accent), nearest, mode.accent_contrast);
        while light && contrast(Color32::WHITE, lit_accent(accent, 1.0)) < ON_ACCENT_CONTRAST {
            accent = mix(Color32::BLACK, accent, ACCENT_STEP);
        }
        let ink = if light {
            Color32::WHITE
        } else {
            level(0.1, 0.6)
        };
        let on_accent = if light {
            ink
        } else {
            ensure_contrast(ink, lit_accent(accent, -1.0), ON_ACCENT_CONTRAST)
        };
        Self {
            scrim: level(SCRIM_LIGHTNESS, DARK.saturation),
            base,
            foot,
            step,
            card,
            control,
            selected: mix(accent, panel, SELECTED_WEIGHT[usize::from(light)]),
            heading,
            text: role(mode.text, TEXT_CONTRAST),
            body: role(mode.body, BODY_CONTRAST),
            muted: role(mode.muted, MUTED_CONTRAST),
            outline: role(mode.outline, OUTLINE_CONTRAST),
            accent,
            on_accent,
            warning: ensure_contrast(mode.warning, nearest, BODY_CONTRAST),
            light: mode_light,
            scale: scale_for(window),
        }
    }

    /// Blend from `self` to `other` by `t`, at the scale of `other`.
    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let f = |a: Color32, b: Color32| mix(b, a, t.clamp(0.0, 1.0));
        Self {
            scrim: f(self.scrim, other.scrim),
            base: f(self.base, other.base),
            foot: f(self.foot, other.foot),
            step: self.step.lerp_to_gamma(other.step, t.clamp(0.0, 1.0)),
            card: f(self.card, other.card),
            control: f(self.control, other.control),
            selected: f(self.selected, other.selected),
            heading: f(self.heading, other.heading),
            text: f(self.text, other.text),
            body: f(self.body, other.body),
            muted: f(self.muted, other.muted),
            outline: f(self.outline, other.outline),
            accent: f(self.accent, other.accent),
            on_accent: f(self.on_accent, other.on_accent),
            warning: f(self.warning, other.warning),
            light: lerp(self.light, other.light, t.clamp(0.0, 1.0)),
            scale: other.scale,
        }
    }

    /// `v`, a size in a 1920×1080 window, in the current one, on the grid that egui lays out on:
    /// controls that fill a line exactly stay on it.
    pub fn px(&self, v: f32) -> f32 {
        (v * self.scale).round_ui()
    }

    /// A translucent layer of the heading colour at `alpha` of 255: hover states and tracks.
    pub fn layer(&self, alpha: u8) -> Color32 {
        with_alpha(self.heading, f32::from(alpha) / 255.0)
    }

    /// A translucent layer of `accent` at `alpha` of 255, for selections.
    pub fn wash(&self, alpha: u8) -> Color32 {
        with_alpha(self.accent, f32::from(alpha) / 255.0)
    }

    /// Opacity of the base's colour over what is behind it.
    pub fn tint(&self) -> f32 {
        TINT
    }

    /// The even fainter edge around such a surface.
    pub fn step_edge(&self) -> Color32 {
        with_alpha(self.accent, STEP_EDGE)
    }

    /// The step `lit` up by a pointer over it, towards the accent.
    pub fn lit_step(&self, lit: f32) -> Color32 {
        let [dark, light] = LIT_WEIGHT;
        let weight = lerp(dark, light, self.light) * lit;
        self.step.blend(with_alpha(self.accent, weight))
    }

    /// The darkest and the lightest tone that the glass lets through, from 0 to 1.
    pub fn tones(&self) -> [f32; 2] {
        let tone = |i: usize| {
            let [dark, light] = [&DARK, &LIGHT].map(|mode| f32::from(mode.texels[i]) / 255.0);
            lerp(dark, light, self.light)
        };
        [tone(0), tone(1)]
    }

    /// The lighter top edge of a surface filled with `fill`.
    pub fn edge(&self, fill: Color32) -> Color32 {
        let [dark, light] = EDGE_WEIGHT;
        mix(Color32::WHITE, fill, lerp(dark, light, self.light))
    }

    /// `fill`, one of the levels, `lit` up by a pointer over it, towards the accent.
    pub fn lit(&self, fill: Color32, lit: f32) -> Color32 {
        let [dark, light] = LIT_WEIGHT;
        mix(self.accent, fill, lerp(dark, light, self.light) * lit)
    }

    /// The accent `lit` up by a pointer over it, a little lighter at 1, or pressed, a little darker
    /// at -1.
    pub fn lit_accent(&self, lit: f32) -> Color32 {
        lit_accent(self.accent, lit)
    }

    /// Track of a switch that is off, `lit` up by a pointer over it.
    pub fn switch_track(&self, lit: f32) -> Color32 {
        let weight = lerp(0.18, 0.4, self.light) + 0.08 * lit;
        mix(self.heading, self.card, weight)
    }

    /// Knob of a switch that is off, light on its track.
    pub fn switch_knob(&self) -> Color32 {
        self.heading.lerp_to_gamma(self.control, self.light)
    }

    /// Colour of hints and other quiet text on a level, or on a selection, which needs more.
    pub fn quiet(&self, selected: bool) -> Color32 {
        if selected {
            self.body
        } else {
            self.muted
        }
    }

    /// Translucent, neutral fill of a control that cannot be used, fainter than that of those that
    /// can; `on` when it is selected or a primary button.
    pub fn disabled_fill(&self, on: bool) -> Color32 {
        let heading = |weight| with_alpha(self.heading, weight);
        let [dark, light] = if on {
            DISABLED_ON_WEIGHT.map(heading)
        } else {
            let dark = self.step.gamma_multiply(DISABLED_STEP);
            [dark, heading(DISABLED_WEIGHT)]
        };
        dark.lerp_to_gamma(light, self.light)
    }

    /// Text and icons of a control that cannot be used, readable on both of its fills.
    pub fn disabled_text(&self) -> Color32 {
        let fill = self.card.blend(self.disabled_fill(true));
        ensure_contrast(self.muted, fill, DISABLED_CONTRAST)
    }

    /// Sets egui's widget colours, text selection and tooltip colours from the theme, for
    /// panels built from egui widgets.
    pub fn apply(&self, visuals: &mut Visuals) {
        visuals.override_text_color = None;
        visuals.window_fill = self.control;
        visuals.panel_fill = self.card;
        visuals.window_stroke = Stroke::NONE;
        visuals.popup_shadow = Shadow {
            offset: [0, self.px(4.0).round() as i8],
            blur: self.px(16.0).round() as u8,
            spread: 0,
            color: Color32::from_black_alpha(90),
        };
        visuals.faint_bg_color = self.layer(7);
        visuals.extreme_bg_color = self.step;
        visuals.text_edit_bg_color = Some(self.step);
        visuals.code_bg_color = self.layer(16);
        visuals.hyperlink_color = self.accent;
        visuals.warn_fg_color = self.warning;
        visuals.error_fg_color = self.warning;
        visuals.selection.bg_fill = self.wash(90);
        visuals.selection.stroke = Stroke::new(1.0, self.heading);
        visuals.text_cursor.stroke = Stroke::new(2.0, self.accent);

        let w = &mut visuals.widgets;
        w.noninteractive.bg_fill = self.card;
        w.noninteractive.weak_bg_fill = self.card;
        w.noninteractive.bg_stroke = Stroke::new(1.0, self.layer(16));
        w.noninteractive.fg_stroke = Stroke::new(1.0, self.body);
        w.inactive.bg_fill = self.layer(28);
        w.inactive.weak_bg_fill = self.layer(16);
        w.inactive.bg_stroke = Stroke::new(1.0, self.layer(30));
        w.inactive.fg_stroke = Stroke::new(1.0, self.text);
        w.hovered.bg_fill = self.wash(48);
        w.hovered.weak_bg_fill = self.wash(30);
        w.hovered.bg_stroke = Stroke::new(1.0, self.outline);
        w.hovered.fg_stroke = Stroke::new(1.5, self.heading);
        w.active.bg_fill = self.wash(70);
        w.active.weak_bg_fill = self.wash(50);
        w.active.bg_stroke = Stroke::new(1.0, self.accent);
        w.active.fg_stroke = Stroke::new(2.0, self.heading);
        w.open = w.hovered;
    }

    /// Scales the sizes that egui takes from its style: the text of tooltips, their frames, the
    /// room between widgets and the scroll bars.
    fn scale_style(&self, style: &mut Style) {
        let px = |v: &mut f32| *v = self.px(*v);
        for font in style.text_styles.values_mut() {
            px(&mut font.size);
        }
        let spacing = &mut style.spacing;
        spacing.item_spacing *= self.scale;
        spacing.interact_size *= self.scale;
        spacing.menu_margin *= self.scale;
        px(&mut spacing.tooltip_width);
        let scroll = &mut spacing.scroll;
        for v in [
            &mut scroll.bar_width,
            &mut scroll.handle_min_length,
            &mut scroll.bar_inner_margin,
            &mut scroll.bar_outer_margin,
            &mut scroll.floating_width,
            &mut scroll.floating_allocated_width,
        ] {
            px(v);
        }
        let radius = f32::from(style.visuals.menu_corner_radius.nw);
        style.visuals.menu_corner_radius = CornerRadius::from(self.px(radius));
    }

    /// Runs `add` with the global style themed and scaled, then restores it: popups and tooltips
    /// take the global style, so this themes them along with everything `add` draws, while the
    /// rest of the frame keeps its own look. `add` must not open another scope, which would
    /// scale the style again.
    pub fn scope<R>(&self, ctx: &Context, add: impl FnOnce() -> R) -> R {
        let saved = ctx.global_style();
        ctx.global_style_mut(|style| {
            self.apply(&mut style.visuals);
            self.scale_style(style);
        });
        let result = add();
        ctx.set_global_style(saved);
        result
    }
}

/// What a pointer over a control brings its fill closer to, in panels as `light` as this: white in
/// dark ones and black in light ones.
fn glare(light: f32) -> Color32 {
    Color32::WHITE.lerp_to_gamma(Color32::BLACK, light)
}

/// The white that is a step on a panel that looks like `panel`: the faintest that is far enough from
/// it, if there is one.
fn step_on(panel: Color32) -> Color32 {
    let enough = STEP_CONTRAST * (luminance(panel) + 0.05) - 0.05;
    let steps = (1..=MOST_STEP).map(|alpha| with_alpha(Color32::WHITE, f32::from(alpha) / 255.0));
    let mut steps = steps.skip_while(|step| luminance(panel.blend(*step)) < enough);
    steps.next().unwrap_or(with_alpha(Color32::WHITE, 0.5))
}

fn lit_accent(accent: Color32, lit: f32) -> Color32 {
    let towards = if lit < 0.0 {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    mix(towards, accent, LIT_ACCENT_WEIGHT * lit.abs())
}

/// Hue and saturation of `lead`, a cover's leading colour, unless it is a grey.
fn lead_hue(lead: Color32) -> Option<[f32; 2]> {
    let [hue, saturation, _] = to_hsl(lead);
    let tinged = tinge(lead) >= LEAD_SATURATION;
    (tinged && saturation >= LEAD_SATURATION).then_some([hue, saturation])
}

/// How far `color` is from a grey, from 0 to 1. The saturation of HSL is high for the faintest tinge
/// of white, this one is not.
fn tinge(color: Color32) -> f32 {
    let [r, g, b, _] = color.to_array().map(f32::from);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    (most - least) / most.max(1.0)
}

/// How saturated the panels are for a cover whose primary colour has the saturation `s`: from 0
/// for a grey one to 1 for one full of colour, rising steeply around [`VIVID_KNEE`].
fn vividness(s: f32) -> f32 {
    let curve = |s: f32| s * s / (s * s + VIVID_KNEE * VIVID_KNEE);
    (curve(s) / curve(VIVID_FULL)).min(1.0)
}

/// The colours that a base tinted with `base` and `foot` ranges between, over any display.
fn base_range(base: Color32, foot: Color32, mode: &Mode) -> [Color32; 4] {
    let tinted = |texel| mix(base, Color32::from_gray(texel), TINT);
    let [dark, light] = mode.texels.map(tinted);
    [dark, light, mix(foot, dark, FOOT), mix(foot, light, FOOT)]
}

/// Whether panels are light under the setting `theme` while the display shows `art`: with
/// [`WindowTheme::Cover`], when the current cover is bright enough for dark text.
pub fn is_light(theme: WindowTheme, art: &ArtView) -> bool {
    match theme {
        WindowTheme::Dark => false,
        WindowTheme::Light => true,
        WindowTheme::Cover => art.current.is_some_and(|art| art.field_tone.light),
    }
}

/// The setting that the environment variable `name` holds, for snapshots.
#[cfg(test)]
pub fn theme_named(name: &str) -> WindowTheme {
    let get = |key: &str| (key == "ENCORE_WINDOW_THEME").then(|| std::env::var(name).ok())?;
    crate::config::Config::from_lookup(get).window_theme
}

/// Whether the panels are light or dark, and the blend between the two after that changes.
#[derive(Clone, Copy, Debug)]
pub struct ThemeSwitch {
    light: bool,
    /// The theme shown when `light` last changed, and when it did.
    switched: Option<(PanelTheme, Instant)>,
}

impl ThemeSwitch {
    pub fn new(light: bool) -> Self {
        Self {
            light,
            switched: None,
        }
    }

    /// The theme to show `now` for panels that are to be `light`, where `of` gives the light or
    /// the dark theme. When `light` changes, every colour blends from the one shown until then
    /// over [`ART_FADE`], the time in which a new cover fades in.
    pub fn theme(
        &mut self,
        light: bool,
        now: Instant,
        of: impl Fn(bool) -> PanelTheme,
    ) -> PanelTheme {
        if light != self.light {
            let shown = self.blended(of(self.light), now);
            self.light = light;
            self.switched = Some((shown, now));
        }
        self.blended(of(light), now)
    }

    /// The theme shown before the last switch and how far the blend from it has got, in
    /// `0.0..1.0`; `None` once it is over.
    pub fn blend(&self, now: Instant) -> Option<(PanelTheme, f32)> {
        let (from, at) = self.switched?;
        let t = now.saturating_duration_since(at).as_secs_f32() / ART_FADE.as_secs_f32();
        (t < 1.0).then_some((from, t))
    }

    fn blended(&self, theme: PanelTheme, now: Instant) -> PanelTheme {
        match self.blend(now) {
            Some((from, t)) => from.lerp(&theme, t),
            None => theme,
        }
    }
}

/// How much larger than in a 1920×1080 window the panels are in one of size `window`. They never
/// shrink: a smaller window gives them less room instead.
fn scale_for(window: Vec2) -> f32 {
    (window / REFERENCE).min_elem().clamp(1.0, MAX_SCALE)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::art::ArtTextures;

    const COVERS: [Color32; 8] = [
        Color32::from_rgb(0, 0, 0),
        Color32::from_rgb(255, 255, 255),
        Color32::from_rgb(220, 40, 60),
        Color32::from_rgb(230, 120, 150),
        Color32::from_rgb(30, 60, 200),
        Color32::from_rgb(250, 220, 40),
        Color32::from_rgb(120, 110, 100),
        Color32::from_rgb(40, 200, 120),
    ];

    /// The theme for a cover of this average and this leading colour.
    fn of(average: Color32, lead: Color32, light: bool) -> PanelTheme {
        PanelTheme::new(Some((&Scheme::from_art(average), lead)), light, REFERENCE)
    }

    /// The dark and the light theme for every cover, for covers of every hue, also with a leading
    /// colour of another hue than their average, and the neutral ones.
    fn themes() -> Vec<(String, PanelTheme)> {
        let hues = (0..24).flat_map(|h| {
            let hue = 15.0 * h as f32;
            [(0.25, 0.3), (0.6, 0.5), (1.0, 0.5), (1.0, 0.8)].map(|(s, l)| from_hsl([hue, s, l]))
        });
        let turned = |c: Color32| {
            [0.0, 90.0, 180.0].map(|turn| {
                let [h, s, l] = to_hsl(c);
                (c, from_hsl([h + turn, s, l]))
            })
        };
        let grey = Color32::from_gray(120);
        let marks = (0..24).map(|h| (grey, from_hsl([15.0 * h as f32, 0.9, 0.5])));
        let covers = COVERS.into_iter().chain(hues).flat_map(turned).chain(marks);
        let mut themes = vec![];
        for light in [false, true] {
            for (average, lead) in covers.clone() {
                let name = format!("light {light} {average:?} {lead:?}");
                themes.push((name, of(average, lead, light)));
            }
            let neutral = PanelTheme::new(None, light, REFERENCE);
            themes.push((format!("light {light} neutral"), neutral));
        }
        themes
    }

    /// Every surface that text can be on: the glass over the darkest and the lightest tone that it lets
    /// through, with up to two steps on it, and what floats.
    fn surfaces(t: &PanelTheme) -> Vec<Color32> {
        let mut surfaces = vec![t.card, t.control, t.lit(t.control, 1.0)];
        for tone in t.tones() {
            let tone = Color32::from_gray((255.0 * tone).round() as u8);
            let top = mix(t.base, tone, t.tint());
            for under in [top, mix(t.foot, top, FOOT)] {
                let one = under.blend(t.step);
                let two = one.blend(t.step);
                surfaces.extend([under, one, two, one.blend(t.lit_step(1.0))]);
            }
        }
        surfaces
    }

    #[test]
    fn roles_stay_readable_on_every_surface_for_any_cover() {
        for (name, t) in themes() {
            let accent = if t.light > 0.0 { 4.5 } else { 6.0 };
            for surface in surfaces(&t) {
                for (role, min) in [
                    (t.heading, 9.0),
                    (t.text, 7.0),
                    (t.body, 4.5),
                    (t.muted, 3.5),
                    (t.outline, 3.0),
                    (t.accent, accent),
                    (t.warning, 4.5),
                ] {
                    let ratio = contrast(role, surface);
                    assert!(ratio >= min, "{name}: {role:?} on {surface:?} {ratio}");
                }
            }
            for lit in [-1.0, 0.0, 1.0] {
                let ratio = contrast(t.on_accent, t.lit_accent(lit));
                assert!(ratio >= 4.5, "{name}: {lit} {ratio}");
            }
        }
    }

    #[test]
    fn a_selection_is_tinted_and_readable_for_any_cover() {
        for (name, t) in themes() {
            for lit in [0.0, 1.0] {
                let fill = t.lit(t.selected, lit);
                for (role, min) in [
                    (t.heading, 7.0),
                    (t.body, 4.5),
                    (t.quiet(true), 4.5),
                    (t.accent, 3.5),
                    (t.warning, 3.0),
                ] {
                    let ratio = contrast(role, fill);
                    assert!(ratio >= min, "{name}: {role:?} on {fill:?} {ratio}");
                }
            }
            // It is seen at once, unlike a step.
            let panel = mix(t.base, middle(&t), t.tint());
            let step = contrast(t.selected, panel);
            assert!((1.18..=1.45).contains(&step), "{name} {step}");
        }
    }

    /// The tone that glass is taken to lie over where only one can be.
    fn middle(t: &PanelTheme) -> Color32 {
        let [darkest, lightest] = t.tones();
        Color32::from_gray((127.5 * (darkest + lightest)) as u8)
    }

    /// The rule for every surface that rests on another: one has to look to see that they are two.
    #[test]
    fn a_step_is_faint_and_lighter_wherever_it_lies() {
        for (name, t) in themes() {
            let [darkest, lightest] = t.tones();
            for tone in [darkest, (darkest + lightest) / 2.0, lightest] {
                let grey = Color32::from_gray((255.0 * tone).round() as u8);
                let top = mix(t.base, grey, t.tint());
                // What is nearly white leaves less room for a step, and so does another step.
                let [first, second] = if tone == 1.0 {
                    [1.04, 1.02]
                } else {
                    [1.05, 1.035]
                };
                for under in [top, mix(t.foot, top, FOOT)] {
                    let one = under.blend(t.step);
                    let two = one.blend(t.step);
                    for (under, over, least) in [(under, one, first), (one, two, second)] {
                        assert!(luminance(over) > luminance(under), "{name}");
                        let step = contrast(over, under);
                        assert!((least..=1.12).contains(&step), "{name} {tone} {step}");
                    }
                }
            }
            let light = t.light > 0.0;
            for level in [t.base, t.foot, t.card, t.control] {
                assert_eq!(to_hsl(level)[2] > 0.5, light, "{name}");
            }
        }
    }

    #[test]
    fn the_tint_is_never_grey_over_a_colourful_cover() {
        // The average of a beach is nearly grey, its leading colour is that of sand.
        let average = Color32::from_rgb(196, 192, 186);
        let sand = Color32::from_rgb(240, 215, 160);
        for light in [false, true] {
            let t = of(average, sand, light);
            for tint in [t.base, t.foot] {
                let [hue, saturation, _] = to_hsl(tint);
                assert!((hue - 41.0).abs() < 6.0, "{light} {hue}");
                assert!(saturation > 0.3, "{light} {saturation}");
            }
        }
    }

    #[test]
    fn neutral_without_a_cover() {
        for light in [false, true] {
            let t = PanelTheme::new(None, light, REFERENCE);
            for c in [
                t.base, t.foot, t.card, t.control, t.selected, t.accent, t.muted,
            ] {
                assert!(c.r() == c.g() && c.g() == c.b(), "{c:?}");
            }
        }
    }

    #[test]
    fn disabled_controls_stay_readable_for_any_cover() {
        for (name, t) in themes() {
            let text = t.disabled_text();
            for on in [false, true] {
                let fill = t.card.blend(t.disabled_fill(on));
                assert!(contrast(text, fill) >= 3.0, "{name}: {text:?} on {fill:?}");
                // Over any display the text can still be made out.
                for tone in t.tones() {
                    let tone = Color32::from_gray((255.0 * tone).round() as u8);
                    let card = mix(t.base, tone, t.tint()).blend(t.step);
                    let ratio = contrast(text, card.blend(t.disabled_fill(on)));
                    assert!(ratio >= 2.7, "{name}: {text:?} {ratio}");
                }
            }
            assert!(contrast(text, t.card) >= 3.0, "{name}: {text:?}");
            // Quieter than what can be used.
            assert!(contrast(text, t.card) < contrast(t.body, t.card), "{name}");
        }
    }

    /// Disabled controls stand out less from the card than the ones that can be used, and a choice
    /// still shows.
    #[test]
    fn disabled_fills_keep_their_order_for_any_cover() {
        for (name, t) in themes() {
            let lightness = |c: Color32| to_hsl(c)[2];
            let fill = |on| t.card.blend(t.disabled_fill(on));
            let [off, on] = [false, true].map(|on| lightness(fill(on)));
            let (card, control) = (lightness(t.card), lightness(t.control));
            let order = if t.light > 0.0 {
                [on, off, card, control]
            } else {
                [card, off, control, on]
            };
            for pair in order.windows(2) {
                assert!(pair[1] - pair[0] > 0.004, "{name} {order:?}");
            }
            assert!((on - off).abs() > 0.03, "{name} {on} {off}");
            assert!(
                t.light > 0.0 || on - control < 0.04,
                "{name} {on} {control}"
            );
            // The track of a switch that is off.
            let from_card = |c| contrast(c, t.card);
            let usable = from_card(t.switch_track(0.0));
            assert!(from_card(fill(false)) < usable, "{name}");
            assert!(from_card(fill(true)) < from_card(t.accent), "{name}");
        }
    }

    #[test]
    fn sizes_grow_with_the_window_up_to_twice() {
        for (window, scale) in [
            ([640.0, 480.0], 1.0),
            ([1920.0, 1080.0], 1.0),
            ([2560.0, 1440.0], 4.0 / 3.0),
            ([7680.0, 4320.0], 2.0),
            // The tighter side counts.
            ([3840.0, 1080.0], 1.0),
            ([1920.0, 2160.0], 1.0),
        ] {
            for cover in [Some((&Scheme::default(), Color32::RED)), None] {
                let t = PanelTheme::new(cover, false, window.into());
                assert!((t.scale - scale).abs() < 1e-4, "{window:?} {}", t.scale);
                assert!((t.px(30.0) - 30.0 * scale).abs() < 1e-3, "{window:?}");
            }
        }
    }

    #[test]
    fn a_scope_scales_the_style_once() {
        let ctx = Context::default();
        let size = || {
            let style = ctx.global_style();
            let body = &style.text_styles[&egui::TextStyle::Body];
            (body.size, style.spacing.tooltip_width)
        };
        let before = size();
        let theme = PanelTheme::new(None, false, 2.0 * REFERENCE);
        let twice = (2.0 * before.0, 2.0 * before.1);
        assert_eq!(theme.scope(&ctx, size), twice);
        assert_eq!(theme.scope(&ctx, size), twice);
        assert_eq!(size(), before);
        assert_eq!(PanelTheme::default().scope(&ctx, size), before);
    }

    #[test]
    fn surfaces_and_accent_take_the_cover_hue() {
        for light in [false, true] {
            let [red, blue] = [[220, 40, 60], [30, 60, 200]].map(|[r, g, b]| {
                let color = Color32::from_rgb(r, g, b);
                of(color, color, light)
            });
            for (a, b) in [
                (red.base, blue.base),
                (red.foot, blue.foot),
                (red.card, blue.card),
                (red.control, blue.control),
                (red.accent, blue.accent),
            ] {
                assert!(a.r() > a.b(), "{a:?}");
                assert!(b.b() > b.r(), "{b:?}");
            }
        }
    }

    #[test]
    fn follows_the_cross_fade() {
        let [a, b] = [Color32::RED, Color32::BLUE].map(|c| of(c, c, false));
        assert_eq!(a.lerp(&b, 0.0), a);
        assert_eq!(a.lerp(&b, 1.0), b);
    }

    #[test]
    fn a_change_of_theme_blends_once() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let of = |light| PanelTheme::new(None, light, REFERENCE);
        let mut switch = ThemeSwitch::new(false);
        // Songs that keep the theme start no blend.
        for ms in [0, 100, 200] {
            assert_eq!(switch.theme(false, at(ms), of), of(false));
            assert!(switch.blend(at(ms)).is_none());
        }
        assert_eq!(switch.theme(true, at(1000), of), of(false));
        let half = switch.theme(true, at(1200), of);
        assert_eq!(half, of(false).lerp(&of(true), 0.5));
        assert!((half.light - 0.5).abs() < 1e-3);
        // The same theme in the frames after it neither prolongs nor repeats the blend.
        for ms in [1400, 1500, 9000] {
            assert_eq!(switch.theme(true, at(ms), of), of(true));
            assert!(switch.blend(at(ms)).is_none());
        }
        // A change during a blend goes on from the colours shown.
        switch.theme(false, at(10_000), of);
        let shown = switch.theme(false, at(10_200), of);
        assert_eq!(switch.theme(true, at(10_200), of), shown);
        assert_eq!(switch.theme(true, at(10_600), of), of(true));
    }

    fn cover(gray: u8) -> ArtTextures {
        let cover = image::RgbImage::from_pixel(16, 16, image::Rgb([gray; 3]));
        let images = crate::art::cover_images(cover.into(), None);
        crate::art::upload(&Context::default(), "song", images)
    }

    fn view(current: &ArtTextures) -> ArtView<'_> {
        ArtView {
            current: Some(current),
            fade: 1.0,
            ..Default::default()
        }
    }

    #[test]
    fn the_cover_setting_is_light_for_bright_covers_only() {
        let (bright, dark) = (cover(235), cover(30));
        let none = ArtView::default();
        for (art, by_cover) in [(view(&bright), true), (view(&dark), false), (none, false)] {
            assert_eq!(is_light(WindowTheme::Cover, &art), by_cover);
            assert!(is_light(WindowTheme::Light, &art));
            assert!(!is_light(WindowTheme::Dark, &art));
        }
    }

    #[test]
    fn songs_start_a_blend_only_when_they_change_the_theme() {
        let (dark, darker, bright) = (cover(60), cover(20), cover(235));
        let start = Instant::now();
        // Every song plays for five seconds, a frame every 100 ms.
        let blends = |setting, songs: &[&ArtTextures]| {
            let mut switch = ThemeSwitch::new(false);
            let mut starts = 0;
            for frame in 0..50 * songs.len() {
                let now = start + Duration::from_millis(100 * frame as u64);
                let light = is_light(setting, &view(songs[frame / 50]));
                let ran = switch.blend(now).is_some();
                switch.theme(light, now, |light| PanelTheme::new(None, light, REFERENCE));
                starts += usize::from(!ran && switch.blend(now).is_some());
            }
            starts
        };
        let by_cover = WindowTheme::Cover;
        assert_eq!(blends(by_cover, &[&dark, &darker, &dark]), 0);
        assert_eq!(blends(by_cover, &[&dark, &bright, &bright]), 1);
        assert_eq!(blends(by_cover, &[&dark, &bright, &darker]), 2);
        assert_eq!(blends(WindowTheme::Dark, &[&dark, &bright, &dark]), 0);
    }

    #[test]
    fn scope_restores_the_global_style() {
        let ctx = Context::default();
        let before = ctx.global_style();
        let theme = of(Color32::RED, Color32::RED, false);
        let inside = theme.scope(&ctx, || ctx.global_style().visuals.hyperlink_color);
        assert_eq!(inside, theme.accent);
        assert_eq!(*ctx.global_style(), *before);
    }
}
