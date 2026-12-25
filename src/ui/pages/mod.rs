//! The pages of the app window: what the sidebar has for each, and the drawing of those that are
//! shown in the window. The lyrics are a dialog of their own.

pub mod about;
pub mod display;
pub mod export;
pub mod home;
pub mod shortcuts;

use egui::Key;
use encore::lyrics::LyricsState;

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

    /// Why the page cannot be opened, or `None` when it can; `song` tells whether the player has
    /// one.
    pub fn blocked(self, song: bool) -> Option<&'static str> {
        match self {
            Self::Lyrics if !song => Some("Nothing is playing"),
            _ => None,
        }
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
