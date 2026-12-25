//! The Display page: how the now playing display looks. It returns what is chosen, which the app
//! applies like the key for the same setting. What is chosen lasts until Encore is closed, unless
//! the button at the foot of the page saves it.

use egui::{Label, Rect, Ui, UiBuilder, Vec2};

use super::export::{part, scrolled};
use super::Choice;
use crate::app::settings::{Change, Settings};
use crate::config::{LyricsAlign, LyricsFlow, LyricsWriting, WindowTheme};
use crate::layout::Layout as Style;
use crate::ui::fonts::{Entry, Status};
use crate::ui::kit::{
    beside_icons, main_button, muted, section, section_gaps, section_height, settings as rows,
    small_font, switch_row, text_width, words, words_height, Icon, Setting, Word, COLUMN_GAP,
    GAP_L, GAP_S, GAP_XL, MAIN_HEIGHT, PAGE_PAD,
};
use crate::ui::panel_theme::PanelTheme;
use crate::ui::{blend, encore_classic};

const THEMES: [(WindowTheme, &str); 3] = [
    (WindowTheme::Dark, "Dark"),
    (WindowTheme::Light, "Light"),
    (WindowTheme::Cover, "Follow cover"),
];

/// The room between two parts of a section, as between two lines of options.
const PART_GAP: f32 = 4.0;
/// Most characters of a font's name.
const NAME: usize = 32;
/// The button that saves the settings, and what else there is to say about it.
const SAVE: &str = "Save as default";
const FOR_ALL_LAYOUTS: &str = "Alignment and artist background are saved for all layouts";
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

impl Body {
    fn height(&self, ui: &Ui, t: &PanelTheme, width: f32) -> f32 {
        match self {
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
        }
    }

    fn show(&self, ui: &mut Ui, t: &PanelTheme) -> Option<Change> {
        match self {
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

/// Settings that belong together.
struct Section {
    icon: Icon,
    title: &'static str,
    /// What is below the heading, from the top.
    parts: Vec<Body>,
}

impl Section {
    /// Height of the section in a column `width` wide.
    fn height(&self, ui: &Ui, t: &PanelTheme, width: f32) -> f32 {
        let parts = self.parts.iter().map(|part| part.height(ui, t, width));
        section_height(t) + parts.sum::<f32>() + t.px(PART_GAP) * (self.parts.len() - 1) as f32
    }

    fn show(&self, ui: &mut Ui, t: &PanelTheme) -> Option<Change> {
        section(ui, t, self.icon, self.title);
        let mut change = None;
        for (i, part) in self.parts.iter().enumerate() {
            if i > 0 {
                ui.add_space(t.px(PART_GAP));
            }
            change = change.or(part.show(ui, t));
        }
        change
    }
}

fn layouts(settings: &Settings) -> Section {
    let options = Style::all().map(|style| Word::new(style.name, style == settings.layout));
    let change = |i| Change::Layout(Style::all().nth(i).unwrap_or_default());
    Section {
        icon: Icon::Style,
        title: "Layout",
        parts: vec![Body::Choice(options.collect(), change, None)],
    }
}

/// Whether the display shows lyrics, and how, as far as the layout has a choice.
fn lyrics(settings: &Settings) -> Section {
    let layout = settings.layout;
    let show = Toggle::new(
        Icon::Singing,
        "Show lyrics",
        "Where the song has any",
        settings.lyrics_enabled,
        Change::Lyrics,
    );
    let mut parts = vec![Body::Toggles(vec![show])];
    if layout.aligns_lyrics {
        let chosen = settings.lyrics_align();
        let option = |align: LyricsAlign| Word::new(align.display_name(), align == chosen);
        let options = LyricsAlign::ALL.map(option).into();
        let change = |i| Change::AlignLyrics(LyricsAlign::ALL[i]);
        parts.push(Body::Choice(options, change, None));
    }
    if layout.flows_lyrics {
        let chosen = settings.lyrics_flow;
        let option = |flow: LyricsFlow| Word::new(flow.display_name(), flow == chosen);
        let options = LyricsFlow::ALL.map(option).into();
        let change = |i| Change::FlowLyrics(LyricsFlow::ALL[i]);
        parts.push(Body::Choice(options, change, None));
    }
    if layout.writes_lyrics {
        let option = |way: LyricsWriting| Word {
            tip: Some(way.description().to_owned()),
            ..Word::new(way.display_name(), way == settings.lyrics_writing)
        };
        let options = LyricsWriting::ALL.map(option).into();
        let change = |i| Change::WriteLyrics(LyricsWriting::ALL[i]);
        parts.push(Body::Choice(options, change, None));
    }
    Section {
        icon: Icon::Alignment,
        title: "Lyrics",
        parts,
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
        parts: vec![Body::Choice(options, Change::Font, note)],
    }
}

fn themes(settings: &Settings) -> Section {
    let options = THEMES.map(|(theme, name)| Word::new(name, theme == settings.window_theme));
    Section {
        icon: Icon::Theme,
        title: "Window theme",
        parts: vec![Body::Choice(
            options.into(),
            |i| Change::WindowTheme(THEMES[i].0),
            None,
        )],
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
        parts: vec![Body::Toggles(toggles)],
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
        parts: vec![Body::Toggles(toggles)],
    }
}

/// Draws the sections of `list` one below the other with `gap` between them.
fn sections(ui: &mut Ui, t: &PanelTheme, list: &[Section], gap: f32) -> Option<Change> {
    let mut change = None;
    for (i, section) in list.iter().enumerate() {
        if i > 0 {
            ui.add_space(gap);
        }
        change = change.or(section.show(ui, t));
    }
    change
}

/// Draws the page over `panel` in `columns`, one or two, and returns what is chosen.
pub fn show(
    ui: &mut Ui,
    t: &PanelTheme,
    settings: &Settings,
    panel: Rect,
    columns: usize,
) -> Option<Choice> {
    let mut ui = part(ui, "display", panel);
    ui.spacing_mut().item_spacing.y = 0.0;
    let left = [layouts(settings), lyrics(settings), fonts(settings)];
    let right = [themes(settings), picture(settings), on_display(settings)];
    let (change, button) = if columns == 1 {
        one_column(&mut ui, t, panel, &left, &right)
    } else {
        two_columns(&mut ui, t, panel, &left, &right)
    };
    let child = UiBuilder::new().id_salt("save").max_rect(button);
    let unsaved = !settings.unsaved().is_empty();
    let save = main_button(&mut ui.new_child(child), t, SAVE, None, unsaved);
    let save = save.on_hover_text(FOR_ALL_LAYOUTS).clicked();
    change
        .map(Choice::Set)
        .or(save.then_some(Choice::SaveDefault))
}

/// The heights of `sections` in a column `width` wide.
fn heights(ui: &Ui, t: &PanelTheme, sections: &[Section], width: f32) -> Vec<f32> {
    let heights = sections.iter().map(|section| section.height(ui, t, width));
    heights.collect()
}

/// All sections in one column, which scroll above the place of the button, and that place.
fn one_column(
    ui: &mut Ui,
    t: &PanelTheme,
    panel: Rect,
    left: &[Section],
    right: &[Section],
) -> (Option<Change>, Rect) {
    let column = panel.shrink2(Vec2::new(t.px(PAGE_PAD), t.px(GAP_XL)));
    let button = column.with_min_y(column.bottom() - t.px(MAIN_HEIGHT));
    let view = panel.with_max_y(button.top() - t.px(GAP_L));
    let all = [left, right].map(|part| heights(ui, t, part, column.width()));
    let [gap] = section_gaps(t, view.height(), [&all.concat()]);
    let mut change = None;
    scrolled(ui, t, view, column.x_range(), |ui| {
        ui.add_space(t.px(PAGE_PAD));
        change = sections(ui, t, left, gap);
        ui.add_space(gap);
        change = change.or(sections(ui, t, right, gap));
        ui.add_space(t.px(GAP_L));
    });
    (change, button)
}

/// The sections in two columns, the right one above the place of the button, and that place. Where
/// the page is too low for them, both scroll above it.
fn two_columns(
    ui: &mut Ui,
    t: &PanelTheme,
    panel: Rect,
    left: &[Section],
    right: &[Section],
) -> (Option<Change>, Rect) {
    let across = panel.shrink2(Vec2::new(t.px(PAGE_PAD), 0.0));
    let width = (across.width() - t.px(COLUMN_GAP)) / 2.0;
    let sizes = [left, right].map(|part| heights(ui, t, part, width));
    let end = |i: usize, gap: f32| {
        let sizes: &Vec<f32> = &sizes[i];
        sizes.iter().sum::<f32>() + gap * (sizes.len() - 1) as f32
    };
    // The gaps with which both columns fit, level with each other if that is possible.
    let fitting = |pad: f32| {
        let room = panel.height() - 2.0 * t.px(pad);
        let above = room - t.px(MAIN_HEIGHT + GAP_XL);
        let level = section_gaps(t, above, [&sizes[0], &sizes[1]]);
        let [first] = section_gaps(t, room, [&sizes[0]]);
        let [second] = section_gaps(t, above, [&sizes[1]]);
        let fits = |gaps: &[f32; 2], left: f32| end(0, gaps[0]) <= left && end(1, gaps[1]) <= above;
        let gaps = Some(level).filter(|gaps| fits(gaps, above));
        gaps.or(Some([first, second]).filter(|gaps| fits(gaps, room)))
    };
    // A low page has less room around it.
    let fit = [PAGE_PAD, GAP_XL].into_iter();
    let fit = fit.filter_map(|pad| Some((pad, fitting(pad)?))).next();
    let pad = fit.map_or(GAP_XL, |(pad, _)| pad);
    let page = across.shrink2(Vec2::new(0.0, t.px(pad)));
    let button = page.with_min_x(page.right() - width);
    let button = button.with_min_y(button.bottom() - t.px(MAIN_HEIGHT));
    let both = |ui: &mut Ui, gaps: [f32; 2]| {
        ui.spacing_mut().item_spacing.x = t.px(COLUMN_GAP);
        ui.columns_const(|[ui_left, ui_right]| {
            let change = sections(ui_left, t, left, gaps[0]);
            change.or(sections(ui_right, t, right, gaps[1]))
        })
    };
    if let Some((_, gaps)) = fit {
        let child = UiBuilder::new().id_salt("settings").max_rect(page);
        return (both(&mut ui.new_child(child), gaps), button);
    }
    let view = panel.with_max_y(button.top() - t.px(GAP_L));
    let gaps = section_gaps(t, view.height(), [&sizes[0], &sizes[1]]);
    let mut change = None;
    scrolled(ui, t, view, page.x_range(), |ui| {
        ui.add_space(t.px(pad));
        change = both(ui, gaps);
        ui.add_space(t.px(GAP_L));
    });
    (change, button)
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
        let sections = [layouts, lyrics, super::fonts, themes, picture, on_display];
        let sections = sections.map(|of| of(&settings));
        for section in sections {
            // The page and this section are both about the display.
            if section.title != "On the display" {
                icons.push(section.icon);
            }
            for part in section.parts {
                if let Body::Toggles(toggles) = part {
                    icons.extend(toggles.iter().map(|toggle| toggle.setting.icon));
                }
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
