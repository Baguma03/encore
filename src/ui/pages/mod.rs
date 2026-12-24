//! The pages of the app window: what the sidebar has for each, and the drawing of those that are
//! shown in the window. The others are dialogs of their own.

pub mod about;
pub mod shortcuts;

use egui::Key;
use encore::lyrics::LyricsState;

use super::kit::Icon;
use crate::config::Config;
use crate::layout::Layout;
use crate::player::PlayerState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Lyrics,
    Export,
    Shortcuts,
    About,
}

impl Page {
    /// Every page, in the order of the sidebar.
    pub const ALL: [Self; 4] = [Self::Lyrics, Self::Export, Self::Shortcuts, Self::About];

    pub fn title(self) -> &'static str {
        match self {
            Self::Lyrics => "Lyrics",
            Self::Export => "Export",
            Self::Shortcuts => "Shortcuts",
            Self::About => "About",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Lyrics => Icon::Lyrics,
            Self::Export => Icon::Export,
            Self::Shortcuts => Icon::Shortcuts,
            Self::About => Icon::About,
        }
    }

    /// The page that the number key `key` switches to.
    pub fn numbered(key: Key) -> Option<Self> {
        match key {
            Key::Num3 => Some(Self::Lyrics),
            Key::Num4 => Some(Self::Export),
            Key::Num5 => Some(Self::Shortcuts),
            Key::Num6 => Some(Self::About),
            _ => None,
        }
    }

    /// Why the page cannot be opened, or `None` when it can; `song` tells whether the player has
    /// one.
    pub fn blocked(self, song: bool) -> Option<&'static str> {
        match self {
            Self::Lyrics | Self::Export if !song => Some("Nothing is playing"),
            _ => None,
        }
    }
}

/// What the window and its pages show of the app.
#[derive(Clone, Copy)]
pub struct Env<'a> {
    pub config: &'a Config,
    pub player: &'a PlayerState,
    /// The lyrics of the current song, or `None` with lyrics switched off.
    pub lyrics: Option<&'a LyricsState>,
    pub layout: Layout,
    /// Name of the display font.
    pub font: &'a str,
    pub fullscreen: bool,
    /// The song file that the art shown belongs to.
    pub art_file: Option<&'a str>,
}
