//! The pages of the app window: what the sidebar has for each, and the drawing of those that are
//! shown in the window. The others are dialogs of their own.

pub mod about;
pub mod display;
pub mod now_playing;
pub mod shortcuts;

use egui::Key;
use encore::lyrics::LyricsState;

use super::kit::Icon;
use super::ArtView;
use crate::app::settings::{Change, Settings};
use crate::art::Thumb;
use crate::config::Config;
use crate::layout::Layout;
use crate::player::{Command, PlayerState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    NowPlaying,
    Display,
    Lyrics,
    Export,
    Shortcuts,
    About,
}

impl Page {
    /// Every page, in the order of the sidebar.
    pub const ALL: [Self; 6] = [
        Self::NowPlaying,
        Self::Display,
        Self::Lyrics,
        Self::Export,
        Self::Shortcuts,
        Self::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::NowPlaying => "Now playing",
            Self::Display => "Display",
            Self::Lyrics => "Lyrics",
            Self::Export => "Export",
            Self::Shortcuts => "Shortcuts",
            Self::About => "About",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::NowPlaying => Icon::Song,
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
            Self::Lyrics | Self::Export if !song => Some("Nothing is playing"),
            _ => None,
        }
    }

    /// Whether the window makes way for the display while it shows the page, which is about what
    /// can be seen there.
    pub fn docks(self) -> bool {
        self == Self::Display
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
    /// Change a setting of the display.
    Set(Change),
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
    /// Cover of a queued song, possibly not of the next one yet.
    pub next_cover: Option<&'a Thumb>,
}
