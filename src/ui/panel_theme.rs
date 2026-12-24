//! Colours and scale of the panels drawn over the layouts (the app window, the clip export panel,
//! the lyrics manager, the notifications): opaque surfaces in a few steps of lightness, tinted with
//! the cover's hue, dark or light, with the cover's colour as the accent. Without a cover, or with
//! album colours off, they are neutral grey.

use std::ops::RangeInclusive;
use std::time::Instant;

use egui::emath::GuiRounding;
use egui::{Color32, Context, CornerRadius, Shadow, Stroke, Style, Vec2, Visuals};

use super::scheme::{contrast, ensure_contrast, from_hsl, luminance, mix, to_hsl, Scheme};
use super::widgets::lerp;
use super::{with_alpha, ArtView};
use crate::art::ART_FADE;
use crate::config::WindowTheme;

/// Opacity of the gradient to the foot's colour at the bottom of the base.
pub const FOOT: f32 = 0.5;

/// The brightest grey that a cover's texture reads as under the tint of dark panels.
pub const BRIGHTEST_TEXEL: u8 = 100;

/// What sets dark and light panels apart. Lightness and saturation are those of HSL.
struct Mode {
    /// Lightness of the levels: the base at its top and at its foot, the lists and text boxes let
    /// into a card, the cards, and the controls on them.
    base: f32,
    foot: f32,
    recess: f32,
    card: f32,
    control: f32,
    /// Saturation of the base at its top, of its foot and of the other levels, for a cover full of
    /// colour.
    base_saturation: f32,
    foot_saturation: f32,
    saturation: f32,
    /// Opacity of the base's colour over the cover, and the darkest and the lightest grey that the
    /// cover's texture can have under it.
    tint: f32,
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
    /// How much lighter the other end of the accent's gradient is, or darker.
    accent_step: f32,
    warning: Color32,
}

const DARK: Mode = Mode {
    base: 0.085,
    foot: 0.1,
    recess: 0.115,
    card: 0.16,
    control: 0.19,
    base_saturation: 0.55,
    foot_saturation: 0.85,
    saturation: 0.48,
    tint: 0.62,
    texels: [0, BRIGHTEST_TEXEL],
    text: 0.9,
    body: 0.79,
    muted: 0.55,
    outline: 0.74,
    accent: [0.92, 0.68],
    accent_saturation: 0.85,
    accent_contrast: 6.0,
    accent_step: 0.07,
    warning: Color32::from_rgb(240, 190, 100),
};

const LIGHT: Mode = Mode {
    base: 0.91,
    foot: 0.89,
    recess: 0.93,
    card: 0.955,
    control: 0.985,
    base_saturation: 0.35,
    foot_saturation: 0.75,
    saturation: 0.6,
    tint: 0.84,
    texels: [0, 255],
    text: 0.92,
    body: 0.82,
    muted: 0.66,
    outline: 0.7,
    accent: [0.2, 0.42],
    accent_saturation: 0.85,
    accent_contrast: 4.5,
    accent_step: -0.07,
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
/// How far the hues of the accent's two tones are apart, in degrees.
const ACCENT_TURN: f32 = 14.0;
/// The hues from orange to yellow, and the turn of the lighter tone for them: towards red, since
/// further on it would be a lemon yellow.
const WARM_HUES: RangeInclusive<f32> = 20.0..=70.0;
const WARM_TURN: f32 = -10.0;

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

/// How far the fill of a disabled control is from the card to the controls that can be used, in dark
/// panels, and the weight of the heading colour in it in light ones, the rest being the card.
const DISABLED_STEP: f32 = 0.5;
const DISABLED_WEIGHT: f32 = 0.08;
/// Weight of the heading colour when the control is selected or a primary button, in dark and in
/// light panels.
const DISABLED_ON_WEIGHT: [f32; 2] = [0.07, 0.14];
/// Weight of the accent in a selection in dark panels, the rest being the controls' level.
const SELECTED_WEIGHT: f32 = 0.09;
/// Lightness of a selection in light panels, and its saturation for a cover full of colour: level
/// with the base, and more of the cover's hue than any other level has.
const SELECTED_LIGHTNESS: f32 = 0.9;
const SELECTED_SATURATION: f32 = 0.8;
/// Weights in a control under the pointer: of the accent in one filled with a level, in dark and in
/// light panels, and of [`glare`] in one filled with the accent.
const LIT_WEIGHT: [f32; 2] = [0.05, 0.12];
const LIT_ACCENT_WEIGHT: f32 = 0.12;
/// The steps of lightness in which the cards and controls of dark panels get darker for the texts
/// on them, and how many there are at most.
const LEVEL_STEP: f32 = 0.002;
const LEVEL_STEPS: u8 = 8;
/// Weight of white in the top edge of a surface, in dark and in light panels.
const EDGE_WEIGHT: [f32; 2] = [0.08, 0.7];

/// The window size that the panels' sizes are given for, and the most they grow by.
const REFERENCE: Vec2 = Vec2::new(1920.0, 1080.0);
const MAX_SCALE: f32 = 2.0;

/// Colour roles shared by every panel, all opaque; translucent layers come from
/// [`PanelTheme::layer`] and [`PanelTheme::wash`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelTheme {
    /// Dims the layout behind a panel; each panel applies its own opacity.
    pub scrim: Color32,
    /// The levels from the lowest up: the tint of a window's base at its top and at its foot, the
    /// lists and text boxes let into a card, the cards and notifications, and the controls.
    pub base: Color32,
    pub foot: Color32,
    pub recess: Color32,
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
    /// The accent's gradient from top to bottom; one of the two is `accent`.
    pub accent_tones: [Color32; 2],
    /// Text and icons on `accent` and its gradient.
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
    /// colour, as the average of a cover of several colours is a colour it does not have; the
    /// levels are as saturated as the average.
    pub fn new(cover: Option<(&Scheme, Color32)>, light: bool, window: Vec2) -> Self {
        let (mode, mode_light) = if light { (&LIGHT, 1.0) } else { (&DARK, 0.0) };
        let [average_hue, s, _] = cover.map_or([0.0; 3], |(scheme, _)| to_hsl(scheme.primary));
        let lead = cover.and_then(|(_, lead)| lead_hue(lead));
        let (h, accent_s) = lead.map_or((average_hue, s), |[hue, saturation]| {
            (hue, s.max(LEAD_SHARE * saturation))
        });
        let vivid = vividness(s);
        let level = |lightness, saturation: f32| from_hsl([h, vivid * saturation, lightness]);
        let base = level(mode.base, mode.base_saturation);
        let foot = level(mode.foot, mode.foot_saturation);
        let recess = level(mode.recess, mode.saturation);
        // No accent takes a control under the pointer further than this.
        let lit = |control| mix(glare(mode_light), control, LIT_WEIGHT[usize::from(light)]);
        // Yellows and greens are so bright for their lightness that headings, which can be no more
        // than white, read only on slightly darker controls. The cards keep their distance.
        let raised = |step: u8| {
            let darker = LEVEL_STEP * f32::from(step);
            [mode.card, mode.control].map(|l| level(l - darker, mode.saturation))
        };
        let [mut card, mut control] = raised(0);
        for step in 1..=LEVEL_STEPS {
            if light || contrast(Color32::WHITE, lit(control)) >= HEADING_CONTRAST {
                break;
            }
            [card, control] = raised(step);
        }

        let on_dark = cover.map_or(Color32::WHITE, |(scheme, _)| match lead {
            Some([hue, _]) => {
                let [_, saturation, lightness] = to_hsl(scheme.text);
                from_hsl([hue, saturation, lightness])
            }
            None => scheme.text,
        });
        let heading = if light { level(0.13, 0.5) } else { on_dark };
        // Text is lighter than every surface of dark panels and darker than every one of light
        // ones, so what reads on the nearest surface reads on all.
        let mut surfaces = base_range(base, foot, mode).to_vec();
        surfaces.extend([recess, card, control, lit(control)]);
        let by_luminance = |a: &Color32, b: &Color32| luminance(*a).total_cmp(&luminance(*b));
        let nearest = if light {
            surfaces.into_iter().min_by(by_luminance)
        } else {
            surfaces.into_iter().max_by(by_luminance)
        };
        let nearest = nearest.unwrap_or(card);
        let heading = ensure_contrast(heading, nearest, HEADING_CONTRAST);
        let role = |weight, min| ensure_contrast(mix(heading, card, weight), nearest, min);

        // The accent and selections keep more colour than the levels for a muted cover.
        let accent_vivid = vividness(accent_s);
        let rich = accent_vivid.powf(0.7);
        let [grey, colourful] = mode.accent;
        let accent = [
            h,
            rich * mode.accent_saturation,
            lerp(grey, colourful, accent_vivid),
        ];
        let accent = from_hsl(accent);
        let accent = ensure_contrast(accent, nearest, mode.accent_contrast);
        let selected = if light {
            from_hsl([h, rich * SELECTED_SATURATION, SELECTED_LIGHTNESS])
        } else {
            mix(accent, control, SELECTED_WEIGHT)
        };
        let [ah, asat, al] = to_hsl(accent);
        let turn = if !light && WARM_HUES.contains(&ah) {
            WARM_TURN
        } else {
            ACCENT_TURN * mode.accent_step.signum()
        };
        let step = from_hsl([ah + turn, asat, (al + mode.accent_step).clamp(0.0, 1.0)]);
        let step = ensure_contrast(step, nearest, mode.accent_contrast);
        // The lighter tone is at the top.
        let accent_tones = if light {
            [accent, step]
        } else {
            [step, accent]
        };
        let ink = if light {
            Color32::WHITE
        } else {
            level(0.1, 0.6)
        };
        let on_accent = ensure_contrast(ink, accent, ON_ACCENT_CONTRAST);
        Self {
            scrim: mix(level(DARK.card, DARK.saturation), Color32::BLACK, 0.3),
            base,
            foot,
            recess,
            card,
            control,
            selected,
            heading,
            text: role(mode.text, TEXT_CONTRAST),
            body: role(mode.body, BODY_CONTRAST),
            muted: role(mode.muted, MUTED_CONTRAST),
            outline: role(mode.outline, OUTLINE_CONTRAST),
            accent,
            accent_tones,
            on_accent,
            warning: ensure_contrast(mode.warning, nearest, BODY_CONTRAST),
            light: mode_light,
            scale: scale_for(window),
        }
    }

    /// Blend from `self` to `other` by `t`, at the scale of `other`.
    pub fn lerp(&self, other: &Self, t: f32) -> Self {
        let f = |a: Color32, b: Color32| mix(b, a, t.clamp(0.0, 1.0));
        let [top, bottom] = self.accent_tones;
        let [other_top, other_bottom] = other.accent_tones;
        Self {
            scrim: f(self.scrim, other.scrim),
            base: f(self.base, other.base),
            foot: f(self.foot, other.foot),
            recess: f(self.recess, other.recess),
            card: f(self.card, other.card),
            control: f(self.control, other.control),
            selected: f(self.selected, other.selected),
            heading: f(self.heading, other.heading),
            text: f(self.text, other.text),
            body: f(self.body, other.body),
            muted: f(self.muted, other.muted),
            outline: f(self.outline, other.outline),
            accent: f(self.accent, other.accent),
            accent_tones: [f(top, other_top), f(bottom, other_bottom)],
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

    /// Opacity of the base's colour over the cover.
    pub fn tint(&self) -> f32 {
        lerp(DARK.tint, LIGHT.tint, self.light)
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

    /// `tone`, the accent or an end of its gradient, `lit` up by a pointer over it: away from the
    /// colour of the text on it.
    pub fn lit_accent(&self, tone: Color32, lit: f32) -> Color32 {
        mix(glare(self.light), tone, LIT_ACCENT_WEIGHT * lit)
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

    /// Opaque, neutral fill of a control that cannot be used, closer to the card than those that
    /// can; `on` when it is selected or a primary button.
    pub fn disabled_fill(&self, on: bool) -> Color32 {
        let towards = |color, weight| mix(color, self.card, weight);
        let [dark, light] = if on {
            DISABLED_ON_WEIGHT.map(|weight| towards(self.heading, weight))
        } else {
            let dark = towards(self.control, DISABLED_STEP);
            [dark, towards(self.heading, DISABLED_WEIGHT)]
        };
        dark.lerp_to_gamma(light, self.light)
    }

    /// Text and icons of a control that cannot be used, readable on both of its fills.
    pub fn disabled_text(&self) -> Color32 {
        ensure_contrast(self.muted, self.disabled_fill(true), DISABLED_CONTRAST)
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
        visuals.extreme_bg_color = self.recess;
        visuals.text_edit_bg_color = Some(self.recess);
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

/// Hue and saturation of `lead`, a cover's leading colour, unless it is a grey.
fn lead_hue(lead: Color32) -> Option<[f32; 2]> {
    let [hue, saturation, _] = to_hsl(lead);
    // The saturation of HSL is high for the faintest tinge of white, this one is not.
    let [r, g, b, _] = lead.to_array().map(f32::from);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let tinged = most - least >= LEAD_SATURATION * most;
    (tinged && saturation >= LEAD_SATURATION).then_some([hue, saturation])
}

/// How saturated the panels are for a cover whose primary colour has the saturation `s`: from 0
/// for a grey one to 1 for one full of colour, rising steeply around [`VIVID_KNEE`].
fn vividness(s: f32) -> f32 {
    let curve = |s: f32| s * s / (s * s + VIVID_KNEE * VIVID_KNEE);
    (curve(s) / curve(VIVID_FULL)).min(1.0)
}

/// The colours that a base tinted with `base` and `foot` ranges between, over any cover.
fn base_range(base: Color32, foot: Color32, mode: &Mode) -> [Color32; 4] {
    let tinted = |texel| mix(base, Color32::from_gray(texel), mode.tint);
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

    /// Every surface that text can be on, the base with the lightest and the darkest texel that
    /// the cover can have under its tint included.
    fn surfaces(t: &PanelTheme) -> Vec<Color32> {
        let texels = if t.light > 0.0 {
            [0, 255]
        } else {
            [0, BRIGHTEST_TEXEL]
        };
        let levels = [t.recess, t.card, t.control, t.lit(t.control, 1.0)];
        let mut surfaces = levels.to_vec();
        for texel in texels {
            let top = mix(t.base, Color32::from_gray(texel), t.tint());
            surfaces.extend([top, mix(t.foot, top, FOOT)]);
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
            assert!(t.accent_tones.contains(&t.accent), "{name}");
            for tone in t.accent_tones {
                for surface in surfaces(&t) {
                    let ratio = contrast(tone, surface);
                    assert!(ratio >= accent, "{name}: {tone:?} on {surface:?} {ratio}");
                }
                for lit in [0.0, 1.0] {
                    let ratio = contrast(t.on_accent, t.lit_accent(tone, lit));
                    assert!(ratio >= 4.5, "{name}: {tone:?} {ratio}");
                }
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
            let [hue, saturation, lightness] = to_hsl(t.selected);
            let [base, recess, card, control] =
                [t.base, t.recess, t.card, t.control].map(|c| to_hsl(c)[2]);
            if t.light == 0.0 {
                assert!(lightness > control + 0.03, "{name} {lightness}");
                continue;
            }
            // Level with the base, which is a little darker at its foot than at its top.
            let foot = to_hsl(mix(t.foot, t.base, FOOT))[2];
            assert!(lightness > foot - 0.005, "{name} {lightness} {foot} {base}");
            assert!(lightness < recess - 0.01 && recess < card, "{name}");
            let [card_hue, card_saturation, _] = to_hsl(t.card);
            // Rounding to 8 bits moves the hue of what is nearly grey.
            if card_saturation > 0.1 {
                assert!(saturation > card_saturation, "{name} {saturation}");
                let turn = (hue - card_hue).abs();
                assert!(turn.min(360.0 - turn) < 12.0, "{name} {hue} {card_hue}");
            }
        }
    }

    #[test]
    fn the_levels_are_a_step_apart() {
        for (name, t) in themes() {
            let levels = [t.base, t.recess, t.card, t.control].map(|c| to_hsl(c)[2]);
            for pair in levels.windows(2) {
                assert!(pair[1] - pair[0] > 0.01, "{name} {levels:?}");
            }
            let light = t.light > 0.0;
            assert!(levels.iter().all(|&l| (l > 0.5) == light), "{name}");
        }
    }

    #[test]
    fn neutral_without_a_cover() {
        for light in [false, true] {
            let t = PanelTheme::new(None, light, REFERENCE);
            for c in [
                t.base, t.foot, t.recess, t.card, t.control, t.selected, t.accent, t.muted,
            ] {
                assert!(c.r() == c.g() && c.g() == c.b(), "{c:?}");
            }
        }
    }

    #[test]
    fn disabled_controls_stay_readable_for_any_cover() {
        for (name, t) in themes() {
            let text = t.disabled_text();
            for fill in [t.disabled_fill(false), t.disabled_fill(true), t.card] {
                assert!(contrast(text, fill) >= 3.0, "{name}: {text:?} on {fill:?}");
            }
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
            let [off, on] = [false, true].map(|on| lightness(t.disabled_fill(on)));
            let (card, control) = (lightness(t.card), lightness(t.control));
            let order = if t.light > 0.0 {
                [on, off, card, control]
            } else {
                [card, off, control, on]
            };
            for pair in order.windows(2) {
                assert!(pair[1] - pair[0] > 0.01, "{name} {order:?}");
            }
            assert!((on - off).abs() > 0.03, "{name} {on} {off}");
            assert!(
                t.light > 0.0 || on - control < 0.035,
                "{name} {on} {control}"
            );
            // The track of a switch that is off.
            let from_card = |c| contrast(c, t.card);
            let usable = from_card(t.switch_track(0.0));
            assert!(from_card(t.disabled_fill(false)) < usable, "{name}");
            assert!(
                from_card(t.disabled_fill(true)) < from_card(t.accent),
                "{name}"
            );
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

    /// Sand and gold get no lemon yellow at their lighter end.
    #[test]
    fn the_lighter_tone_of_a_warm_accent_turns_towards_red() {
        for (hue, warm) in [(30.0, true), (50.0, true), (120.0, false), (210.0, false)] {
            let color = from_hsl([hue, 0.8, 0.5]);
            let [top, bottom] = of(color, color, false).accent_tones.map(|c| to_hsl(c)[0]);
            assert_eq!(top < bottom, warm, "{hue}: {top} {bottom}");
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
