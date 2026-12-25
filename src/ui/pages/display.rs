//! The Display page: how the now playing display looks. It returns what is chosen, which the app
//! applies like the key for the same setting.

use egui::{Label, Ui};

use crate::app::settings::{Change, Settings};
use crate::config::WindowTheme;
use crate::layout::Layout as Style;
use crate::ui::fonts::{Entry, Status};
use crate::ui::kit::{
    beside_icons, muted, section, section_gaps, section_height, settings as rows, small_font,
    switch_row, text_width, words, words_height, Icon, Setting, Word, COLUMN_GAP, GAP_S,
};
use crate::ui::panel_theme::PanelTheme;
use crate::ui::{blend, encore_classic};

const THEMES: [(WindowTheme, &str); 3] = [
    (WindowTheme::Dark, "Dark"),
    (WindowTheme::Light, "Light"),
    (WindowTheme::Cover, "Follow cover"),
];

/// Most characters of a font's name.
const NAME: usize = 32;
/// What there is to say below a single font.
const MORE_FONTS: &str = "List more under display_fonts in the config file";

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
            setting: Setting::on_page(icon, label, hint),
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

    fn show(&self, ui: &mut Ui, t: &PanelTheme) -> Option<Change> {
        let setting = self.setting.blocked(self.blocked.as_deref());
        let on = self.on && self.blocked.is_none();
        let clicked = switch_row(ui, t, &setting, on).clicked();
        clicked.then_some(self.change)
    }
}

/// What is below the heading of a section.
enum Body {
    /// Options of which one is chosen, the change that each one makes, and a line below them.
    Choice(Vec<Word>, fn(usize) -> Change, Option<&'static str>),
    Toggles(Vec<Toggle>),
}

/// Settings that belong together.
struct Section {
    icon: Icon,
    title: &'static str,
    body: Body,
}

impl Section {
    /// Height of the section in a column `width` wide.
    fn height(&self, ui: &Ui, t: &PanelTheme, width: f32) -> f32 {
        let body = match &self.body {
            Body::Choice(options, _, note) => {
                let room = text_width(t, width);
                let note = note.map_or(0.0, |note| {
                    let painter = ui.painter();
                    let note = painter.layout(note.to_owned(), small_font(t), t.muted, room);
                    t.px(GAP_S) + note.size().y
                });
                words_height(ui, t, options, room) + note
            }
            Body::Toggles(toggles) => toggles.iter().map(|row| row.setting.height(t)).sum(),
        };
        section_height(t) + body
    }

    fn show(&self, ui: &mut Ui, t: &PanelTheme) -> Option<Change> {
        section(ui, t, self.icon, self.title);
        match &self.body {
            Body::Choice(options, change, note) => beside_icons(ui, t, |ui| {
                let shown = words(ui, t, options, false);
                if let Some(note) = note {
                    ui.add_space(t.px(GAP_S));
                    let note = muted(t, note, small_font(t));
                    ui.add(Label::new(note).selectable(false).wrap());
                }
                let clicked = shown.iter().position(|option| option.clicked());
                clicked.filter(|i| !options[*i].on).map(change)
            }),
            Body::Toggles(toggles) => rows(ui, |ui| {
                let changes = toggles.iter().map(|toggle| toggle.show(ui, t));
                // Every row is drawn, whichever is clicked.
                changes.fold(None, Option::or)
            }),
        }
    }
}

fn layouts(settings: &Settings) -> Section {
    let options = Style::all().map(|style| Word::new(style.name, style == settings.layout));
    let change = |i| Change::Layout(Style::all().nth(i).unwrap_or_default());
    Section {
        icon: Icon::Style,
        title: "Layout",
        body: Body::Choice(options.collect(), change, None),
    }
}

/// The name of a font, cut off when it is long.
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

fn fonts(settings: &Settings) -> Section {
    let option = |font: Entry<'_>| {
        let enabled = font.status != Status::Failed;
        let text = font_name(&font);
        let tip = if !enabled {
            Some(format!("{} was not found on this computer", font.name))
        } else {
            (!text.starts_with(font.name)).then(|| font.name.to_owned())
        };
        Word {
            enabled,
            tip,
            ..Word::new(text, font.selected)
        }
    };
    let options: Vec<Word> = settings.fonts.entries().map(option).collect();
    let note = (options.len() == 1).then_some(MORE_FONTS);
    Section {
        icon: Icon::Font,
        title: "Display font",
        body: Body::Choice(options, Change::Font, note),
    }
}

fn themes(settings: &Settings) -> Section {
    let options = THEMES.map(|(theme, name)| Word::new(name, theme == settings.window_theme));
    Section {
        icon: Icon::Theme,
        title: "Window theme",
        body: Body::Choice(options.into(), |i| Change::WindowTheme(THEMES[i].0), None),
    }
}

fn picture(settings: &Settings) -> Section {
    let layout = settings.layout;
    let motion = if layout.writes_lyrics {
        ("Moving handwriting", "Lines are written out, drawings move")
    } else {
        ("Moving backdrop", "Moves the artist's picture too")
    };
    let toggles = vec![
        Toggle::new(
            Icon::AlbumColours,
            "Album colours",
            "From the cover, for this window too",
            settings.tint,
            Change::Tint,
        ),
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
        .blocked(!layout.artist_image, || {
            format!("{} shows the album cover", layout.name)
        }),
    ];
    Section {
        icon: Icon::Picture,
        title: "Picture",
        body: Body::Toggles(toggles),
    }
}

fn on_display(settings: &Settings) -> Section {
    let toggles = vec![
        Toggle::new(
            Icon::Clock,
            "Date and clock",
            "The same in every layout",
            settings.clock,
            Change::Clock,
        ),
        Toggle::new(
            Icon::SkipButtons,
            "Skip buttons",
            "Beside the progress bar",
            settings.skip_buttons,
            Change::SkipButtons,
        )
        .blocked(settings.layout.id != encore_classic::LAYOUT.id, || {
            format!("Only {} has them", encore_classic::LAYOUT.name)
        }),
        Toggle::new(
            Icon::Cursor,
            "Mouse cursor",
            "Off hides it once this window closes",
            settings.cursor,
            Change::Cursor,
        ),
    ];
    Section {
        icon: Icon::Display,
        title: "On the display",
        body: Body::Toggles(toggles),
    }
}

/// Draws `sections` one below the other with `gap` between them.
fn column(ui: &mut Ui, t: &PanelTheme, sections: &[Section], gap: f32) -> Option<Change> {
    let mut change = None;
    for (i, section) in sections.iter().enumerate() {
        if i > 0 {
            ui.add_space(gap);
        }
        change = change.or(section.show(ui, t));
    }
    change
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
    let left = [layouts(settings), fonts(settings)];
    let right = [themes(settings), picture(settings), on_display(settings)];
    ui.spacing_mut().item_spacing.y = 0.0;
    let heights = |ui: &Ui, sections: &[Section], width: f32| -> Vec<f32> {
        let heights = sections.iter().map(|section| section.height(ui, t, width));
        heights.collect()
    };
    if columns == 1 {
        let width = ui.available_width();
        let all = [heights(ui, &left, width), heights(ui, &right, width)].concat();
        let [gap] = section_gaps(t, height, [&all]);
        let first = column(ui, t, &left, gap);
        ui.add_space(gap);
        return first.or(column(ui, t, &right, gap));
    }
    ui.spacing_mut().item_spacing.x = t.px(COLUMN_GAP);
    ui.columns_const(|[ui_left, ui_right]| {
        let width = ui_left.available_width();
        let sizes = [&left[..], &right[..]].map(|part| heights(ui_left, part, width));
        let gaps = section_gaps(t, height, [&sizes[0], &sizes[1]]);
        let change = column(ui_left, t, &left, gaps[0]);
        change.or(column(ui_right, t, &right, gaps[1]))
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
        let sections = [layouts, super::fonts, themes, picture, on_display];
        let sections = sections.map(|of| of(&settings));
        for section in sections {
            // The page and this section are both about the display.
            if section.title != "On the display" {
                icons.push(section.icon);
            }
            if let Body::Toggles(toggles) = section.body {
                icons.extend(toggles.iter().map(|toggle| toggle.setting.icon));
            }
        }
        icons.extend([Icon::Fullscreen, Icon::LeaveFullscreen, Icon::Quit]);
        icons.extend([Icon::Play, Icon::Pause, Icon::Previous, Icon::Next]);
        icons.extend([Icon::Shuffle, Icon::Repeat, Icon::Volume, Icon::Muted]);
        for (i, icon) in icons.iter().enumerate() {
            assert!(!icons[..i].contains(icon), "{icon:?}");
        }
    }
}
