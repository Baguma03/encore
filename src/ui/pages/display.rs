//! The Display page: how the now playing display looks. It returns what is chosen, which the app
//! applies like the key for the same setting.

use egui::{Layout, Ui};

use crate::app::settings::{always_cover, Change, Settings};
use crate::config::WindowTheme;
use crate::layout::Layout as Style;
use crate::ui::fonts::{Entry, Status};
use crate::ui::kit::{
    card, card_with, chip, heading, muted, segmented, segmented_width, setting_row,
    settings as rows, small_font, switch_row, wrapping, Density, Icon, RowsAt, Setting, GAP_L,
    GAP_M,
};
use crate::ui::panel_theme::PanelTheme;
use crate::ui::{blend, encore_classic};

const THEMES: [(WindowTheme, &str); 3] = [
    (WindowTheme::Dark, "Dark"),
    (WindowTheme::Light, "Light"),
    (WindowTheme::Cover, "Follow cover"),
];

/// Height of the page from which on every setting has a line that says more about it.
const FULL: f32 = 640.0;
/// Most characters of a font's name on its chip.
const NAME: usize = 32;

/// A setting that is on or off.
struct Toggle {
    setting: Setting<'static>,
    on: bool,
    /// Why the layout does not follow the setting, or `None` when it does.
    blocked: Option<String>,
    change: Change,
}

impl Toggle {
    fn new(icon: Icon, label: &'static str, hint: &'static str, on: bool, change: Change) -> Self {
        Self {
            setting: Setting::full(icon, label, hint),
            on,
            blocked: None,
            change,
        }
    }

    /// Blocked with `why` when `blocked`.
    fn blocked(self, blocked: bool, why: impl FnOnce() -> String) -> Self {
        Self {
            blocked: blocked.then(why),
            ..self
        }
    }

    fn show(&self, ui: &mut Ui, t: &PanelTheme, density: Density) -> Option<Change> {
        let setting = Setting {
            density,
            ..self.setting.blocked(self.blocked.as_deref())
        };
        let on = self.on && self.blocked.is_none();
        let clicked = switch_row(ui, t, &setting, on).clicked();
        clicked.then_some(self.change)
    }
}

/// The settings that are on or off, those that only some layouts follow first.
fn toggles(settings: &Settings) -> [Toggle; 5] {
    let layout = settings.layout;
    let motion = if layout.writes_lyrics {
        ("Moving handwriting", "Lines are written out, drawings move")
    } else {
        ("Moving backdrop", "Moves the artist's picture too")
    };
    [
        Toggle::new(
            Icon::Motion,
            motion.0,
            motion.1,
            settings.motion,
            Change::Motion,
        )
        .blocked(layout.id == blend::LAYOUT.id, || {
            format!("{} always stands still", layout.name)
        }),
        Toggle::new(
            Icon::ArtistBackground,
            "Artist background",
            "Set for each layout on its own",
            settings.artist_bg(),
            Change::ArtistBackground,
        )
        .blocked(!layout.artist_image, || always_cover(layout)),
        Toggle::new(
            Icon::SkipButtons,
            "Skip buttons",
            "Beside the progress bar",
            settings.skip_buttons,
            Change::SkipButtons,
        )
        .blocked(layout.id != encore_classic::LAYOUT.id, || {
            format!("Only {} has them", encore_classic::LAYOUT.name)
        }),
        Toggle::new(
            Icon::AlbumColours,
            "Album colours",
            "From the cover, for this window too",
            settings.tint,
            Change::Tint,
        ),
        Toggle::new(
            Icon::Clock,
            "Date and clock",
            "The same in every layout",
            settings.clock,
            Change::Clock,
        ),
    ]
}

/// The layout, and what is on and off in it.
fn look(ui: &mut Ui, t: &PanelTheme, settings: &Settings, density: Density) -> Option<Change> {
    card_with(ui, t, RowsAt::Bottom, None, |ui| {
        heading(ui, t, "Layout");
        let styles: Vec<Style> = Style::all().collect();
        let names: Vec<&str> = styles.iter().map(|style| style.name).collect();
        let shown = styles.iter().position(|style| *style == settings.layout);
        let across = Layout::top_down_justified(egui::Align::Min);
        let segments = ui.with_layout(across, |ui| {
            segmented(ui, t, &names, shown.unwrap_or(0), true)
        });
        let clicked = segments.inner.iter().position(|s| s.clicked());
        let layout = clicked.filter(|i| Some(*i) != shown);
        let mut change = layout.map(|i| Change::Layout(styles[i]));
        rows(ui, |ui| {
            for toggle in toggles(settings) {
                change = change.or(toggle.show(ui, t, density));
            }
        });
        change
    })
}

/// The text on the chip of a font.
fn font_name(font: &Entry<'_>) -> String {
    let mut name: String = font.name.chars().take(NAME).collect();
    if name.len() < font.name.len() {
        name.push('…');
    }
    match font.status {
        Status::Loading => format!("{name}, loading…"),
        Status::Ready | Status::Failed => name,
    }
}

fn fonts(ui: &mut Ui, t: &PanelTheme, settings: &Settings, _: Density) -> Option<Change> {
    card(ui, t, None, |ui| {
        heading(ui, t, "Display font");
        let fonts: Vec<Entry<'_>> = settings.fonts.entries().collect();
        let mut change = None;
        wrapping(ui, t, |ui| {
            for (i, font) in fonts.iter().enumerate() {
                let usable = font.status != Status::Failed;
                let name = font_name(font);
                let mut chip = chip(ui, t, &name, font.selected, usable);
                if !usable {
                    let why = format!("{} was not found on this computer", font.name);
                    chip = chip.on_hover_text(why);
                } else if !name.starts_with(font.name) {
                    chip = chip.on_hover_text(font.name);
                }
                if chip.clicked() && !font.selected {
                    change = Some(Change::Font(i));
                }
            }
        });
        if fonts.len() == 1 {
            let more = "List more under display_fonts in the config file";
            ui.label(muted(t, more, small_font(t)));
        }
        change
    })
}

/// What concerns Encore's window as a whole.
fn window(ui: &mut Ui, t: &PanelTheme, settings: &Settings, density: Density) -> Option<Change> {
    card_with(ui, t, RowsAt::Both, None, |ui| {
        rows(ui, |ui| {
            let names = THEMES.map(|(_, name)| name);
            let shown = THEMES
                .iter()
                .position(|(of, _)| *of == settings.window_theme);
            let hint = "For notifications too";
            let setting = Setting {
                density,
                ..Setting::full(Icon::Theme, "Window theme", hint)
            };
            let width = segmented_width(ui, t, &names);
            let segments = setting_row(ui, t, &setting, width, |ui| {
                segmented(ui, t, &names, shown.unwrap_or(0), true)
            });
            let clicked = segments.iter().position(|s| s.clicked());
            let theme = clicked.filter(|i| Some(*i) != shown);
            let cursor = Toggle::new(
                Icon::Cursor,
                "Mouse cursor",
                "Off hides it once this window closes",
                settings.cursor,
                Change::Cursor,
            );
            let cursor = cursor.show(ui, t, density);
            theme.map(|i| Change::WindowTheme(THEMES[i].0)).or(cursor)
        })
    })
}

/// Draws the page in the width that `ui` has and a room `height` high, in `columns` one or two,
/// and returns what is chosen.
pub fn show(
    ui: &mut Ui,
    t: &PanelTheme,
    settings: &Settings,
    height: f32,
    columns: usize,
) -> Option<Change> {
    let density = if height < t.px(FULL) {
        Density::Compact
    } else {
        Density::Full
    };
    ui.spacing_mut().item_spacing.y = t.px(GAP_M);
    if columns == 1 {
        let parts = [look, fonts, window].map(|part| part(ui, t, settings, density));
        return parts.into_iter().flatten().next();
    }
    ui.spacing_mut().item_spacing.x = t.px(GAP_L);
    ui.columns_const(|[left, right]| {
        let look = look(left, t, settings, density);
        let others = [fonts, window].map(|part| part(right, t, settings, density));
        look.or(others.into_iter().flatten().next())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, FontEntry};
    use crate::ui::fonts::{DisplayFonts, TextLook};
    use crate::ui::pages::Page;

    /// The navigation, the controls and this page have no icon in common.
    #[test]
    fn no_icon_stands_for_two_things() {
        let fonts = DisplayFonts::new(&[FontEntry::plain("Figtree")], 0, None, || {});
        let config = Config::from_lookup(|_| None);
        let settings = Settings::new(&config, fonts, TextLook::default());
        let mut icons = Page::ALL.map(Page::icon).to_vec();
        icons.extend(toggles(&settings).map(|toggle| toggle.setting.icon));
        icons.extend([Icon::Theme, Icon::Cursor]);
        icons.extend([Icon::Fullscreen, Icon::LeaveFullscreen, Icon::Quit]);
        icons.extend([Icon::Play, Icon::Pause, Icon::Previous, Icon::Next]);
        icons.extend([Icon::Shuffle, Icon::Repeat, Icon::Volume, Icon::Muted]);
        for (i, icon) in icons.iter().enumerate() {
            assert!(!icons[..i].contains(icon), "{icon:?}");
        }
    }
}
