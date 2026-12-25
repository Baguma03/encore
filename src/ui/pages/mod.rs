//! The pages of the app window: what the sidebar has for each, and their drawing.

pub mod about;
pub mod display;
pub mod export;
pub mod home;
pub mod lyrics;
pub mod shortcuts;

use egui::Key;
use encore::lyrics::{LyricsProvider, LyricsState};

use super::kit::Icon;
use super::toasts::Progress;
use super::ArtView;
use crate::app::playback::Around;
use crate::app::settings::{Change, Settings};
use crate::art::Cover;
use crate::config::Config;
use crate::layout::Layout;
use crate::player::{Command, PlayerState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    Display,
    Lyrics,
    Export,
    Shortcuts,
    About,
}

impl Page {
    /// Every page, in the order of the sidebar.
    pub const ALL: [Self; 6] = [
        Self::Home,
        Self::Display,
        Self::Lyrics,
        Self::Export,
        Self::Shortcuts,
        Self::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Display => "Display",
            Self::Lyrics => "Lyrics",
            Self::Export => "Export",
            Self::Shortcuts => "Shortcuts",
            Self::About => "About",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Home => Icon::Home,
            Self::Display => Icon::Display,
            Self::Lyrics => Icon::Lyrics,
            Self::Export => Icon::Export,
            Self::Shortcuts => Icon::Shortcuts,
            Self::About => Icon::About,
        }
    }

    /// The page that the number key `key` switches to.
    pub fn numbered(key: Key) -> Option<Self> {
        const NUMBERS: [Key; 6] = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
        ];
        let place = NUMBERS.iter().position(|number| *number == key)?;
        Some(Self::ALL[place])
    }
}

/// What is chosen in the window or on one of its pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Page(Page),
    Fullscreen,
    Quit,
    /// Something that the player is to do.
    Playback(Command),
    /// Set the player's volume to this many percent.
    Volume(u8),
    /// Play the song of the queue that has this id.
    PlaySong(u32),
    /// Change a setting of the display.
    Set(Change),
    /// Export the clip of the Export page.
    Export,
    /// Stop the export that is running.
    CancelExport,
    /// Save the settings of the display in the config file.
    SaveDefault,
    /// Close the window.
    Close,
}

/// What the window and its pages show of the app.
#[derive(Clone, Copy)]
pub struct Env<'a> {
    pub config: &'a Config,
    pub settings: &'a Settings,
    pub player: &'a PlayerState,
    /// The lyrics of the current song, or `None` with lyrics switched off.
    pub lyrics: Option<&'a LyricsState>,
    /// Where the lyrics of any song are from.
    pub provider: &'a LyricsProvider,
    pub layout: Layout,
    /// Name of the display font.
    pub font: &'a str,
    pub fullscreen: bool,
    /// The song file that the art shown belongs to.
    pub art_file: Option<&'a str>,
    pub art: ArtView<'a>,
    /// The songs beside the current one, and the covers loaded for them.
    pub around: &'a Around<'a>,
    pub covers: &'a [Cover],
    /// The running export, while the Export page has it.
    pub progress: Option<&'a Progress>,
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::Page;

    /// The names of the modules of the other pages that `source`, a part of the page `own`, takes
    /// something from.
    fn taken(source: &str, own: &str) -> Vec<String> {
        let pages = Page::ALL.map(|page| page.title().to_lowercase());
        let others: Vec<&String> = pages.iter().filter(|page| *page != own).collect();
        let mut taken = vec![];
        for parent in ["super::", "pages::"] {
            for (at, _) in source.match_indices(parent) {
                let path = &source[at + parent.len()..];
                let names: Vec<&str> = if path.starts_with('{') {
                    let end = path.find(';').unwrap_or(path.len());
                    path[1..end].split([',', '{', '}']).collect()
                } else {
                    vec![path]
                };
                for name in names.into_iter().map(str::trim_start) {
                    let end = name.find(|c: char| !c.is_alphanumeric() && c != '_');
                    let (name, rest) = name.split_at(end.unwrap_or(name.len()));
                    // A function can have the name of a page.
                    if !rest.starts_with('(') && others.iter().any(|page| *page == name) {
                        taken.push(name.to_owned());
                    }
                }
            }
        }
        taken
    }

    fn sources(folder: &Path) -> Vec<PathBuf> {
        let entries = std::fs::read_dir(folder).expect("a folder of sources");
        let paths = entries.map(|entry| entry.expect("an entry").path());
        let sources = paths.flat_map(|path| match path.is_dir() {
            true => sources(&path),
            false => vec![path],
        });
        sources.collect()
    }

    #[test]
    fn no_page_imports_from_another_one() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/pages");
        let mut seen = vec![];
        for path in sources(&folder) {
            let inside = path.strip_prefix(&folder).expect("a path in it");
            let part = inside.components().next().expect("a name");
            let own = Path::new(part.as_os_str()).file_stem().expect("a name");
            let own = own.to_str().expect("a plain name").to_owned();
            if own == "mod" {
                continue;
            }
            let source = std::fs::read_to_string(&path).expect("a source");
            assert_eq!(taken(&source, &own), [""; 0], "{inside:?}");
            seen.push(own);
        }
        for page in Page::ALL.map(|page| page.title().to_lowercase()) {
            assert!(seen.contains(&page), "{page}");
        }
    }

    #[test]
    fn an_import_from_another_page_is_found_however_it_is_written() {
        for source in [
            "use super::export::part;",
            "use super::super::export::{part, scrolled};",
            "use super::{\n    export::part,\n    Choice,\n};",
            "use super::{Choice, export};",
            "use crate::ui::pages::export;",
            "let part = crate::ui::pages::export::part(ui);",
        ] {
            assert_eq!(taken(source, "display"), ["export"], "{source}");
            assert_eq!(taken(source, "export"), [""; 0], "{source}");
        }
        for source in [
            "use super::{Choice, Env};\nuse encore::lyrics::Lyrics;",
            "use crate::export::Aspect;",
            "let sections = super::lyrics(&settings);",
        ] {
            assert_eq!(taken(source, "display"), [""; 0], "{source}");
        }
    }
}
