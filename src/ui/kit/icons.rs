//! The panels' icons and how they are drawn: as vectors, from the path data of the marks.
//!
//! The icons are from the Solar icon set
//! (<https://github.com/480-Design/Solar-Icon-Set>) by 480 Design, licensed under
//! CC BY 4.0 (<https://creativecommons.org/licenses/by/4.0/>): the style Broken, and Bold for the
//! transport. Changes: circles are written as curves, the sharp corners of lines are slightly
//! rounded, the lines of the minus and the plus have no gap, and icons are drawn in the colours of
//! the interface, moved by up to half a pixel to where their lines are sharp.

use std::f32::consts::TAU;
use std::sync::OnceLock;

use egui::epaint::Mesh;
use egui::{Color32, Painter, Pos2, Rect, Shape, Vec2};

/// Units along the side of an icon's box.
const GRID: f32 = 24.0;
/// Thickness of the lines in units, and the least in points, which keeps small icons clear.
const STROKE: f32 = 1.5;
const MIN_STROKE: f32 = 1.0;
/// Radius of the corners of lines, in units.
const JOINT: f32 = 0.8;
/// The turn, in radians, from which on two parts of a line meet in a corner.
const CORNER: f32 = 0.5;
/// Pieces of a curve for each full turn, of a rounded corner and of a round end.
const TURN_STEPS: f32 = 64.0;
const CORNER_STEPS: usize = 6;
const END_STEPS: usize = 4;
/// Points of a line that are closer than this, in units, are one.
const SAME: f32 = 0.01;
/// How far a line may lean and still be drawn on whole pixels.
const LEVEL: f32 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    // Pages, besides the lyrics.
    /// A house.
    Home,
    /// A screen.
    Display,
    /// An arrow out of a tray.
    Export,
    /// A keyboard.
    Shortcuts,
    About,
    // Actions.
    Fullscreen,
    LeaveFullscreen,
    Quit,
    Menu,
    Cross,
    Minus,
    Plus,
    /// An arrow onto a line: fill a field.
    Fill,
    Copy,
    Trash,
    Timer,
    /// A page of lines.
    Lyrics,
    // Playback, the first four as filled shapes.
    Play,
    Pause,
    Previous,
    Next,
    /// A note.
    Song,
    Shuffle,
    Repeat,
    /// A speaker, and one that is crossed out.
    Volume,
    Muted,
    // Settings.
    /// A moon.
    Theme,
    Clock,
    /// The next-song button as an outline.
    SkipButtons,
    /// The mouse cursor.
    Cursor,
    Style,
    Size,
    Alignment,
    Flow,
    Writing,
    Motion,
    ArtistBackground,
    AlbumColours,
    GeniusNotes,
    /// The sound of a clip, as a wave.
    Audio,
    Quality,
    Stretch,
    // Keys.
    /// A window with a bar at its top.
    Window,
    /// Arrows to the left and to the right.
    PreviousLayout,
    NextLayout,
    /// A turn back and one forward around a 5.
    SeekBack,
    SeekForward,
    /// Arrows onto a line at the left and at the right.
    MarkStart,
    MarkEnd,
    /// A microphone: the lyrics on the display.
    Singing,
    Font,
    // Sections, and what is chosen.
    /// A picture of hills.
    Picture,
    /// A cogwheel.
    Setup,
    Check,
}

impl Icon {
    pub const ALL: [Icon; 54] = [
        Icon::Home,
        Icon::Display,
        Icon::Export,
        Icon::Shortcuts,
        Icon::About,
        Icon::Fullscreen,
        Icon::LeaveFullscreen,
        Icon::Quit,
        Icon::Menu,
        Icon::Cross,
        Icon::Minus,
        Icon::Plus,
        Icon::Fill,
        Icon::Copy,
        Icon::Trash,
        Icon::Timer,
        Icon::Lyrics,
        Icon::Play,
        Icon::Pause,
        Icon::Previous,
        Icon::Next,
        Icon::Song,
        Icon::Shuffle,
        Icon::Repeat,
        Icon::Volume,
        Icon::Muted,
        Icon::Theme,
        Icon::Clock,
        Icon::SkipButtons,
        Icon::Cursor,
        Icon::Style,
        Icon::Size,
        Icon::Alignment,
        Icon::Flow,
        Icon::Writing,
        Icon::Motion,
        Icon::ArtistBackground,
        Icon::AlbumColours,
        Icon::GeniusNotes,
        Icon::Audio,
        Icon::Quality,
        Icon::Stretch,
        Icon::Window,
        Icon::PreviousLayout,
        Icon::NextLayout,
        Icon::SeekBack,
        Icon::SeekForward,
        Icon::MarkStart,
        Icon::MarkEnd,
        Icon::Singing,
        Icon::Font,
        Icon::Picture,
        Icon::Setup,
        Icon::Check,
    ];

    /// The path data of the icon, on a grid of [`GRID`], and whether it is filled instead of drawn
    /// as lines.
    fn data(self) -> (&'static str, bool) {
        let filled = matches!(self, Icon::Play | Icon::Pause | Icon::Previous | Icon::Next);
        let path = match self {
            Icon::Home => "M12 15L12 18M22 12.2039V13.725C22 17.6258 22 19.5763 20.8284 20.7881C19.6569 22 17.7712 22 14 22H10C6.22876 22 4.34315 22 3.17157 20.7881C2 19.5763 2 17.6258 2 13.725V12.2039C2 9.91549 2 8.77128 2.5192 7.82274C3.0384 6.87421 3.98695 6.28551 5.88403 5.10813L7.88403 3.86687C9.88939 2.62229 10.8921 2 12 2C13.1079 2 14.1106 2.62229 16.116 3.86687L18.116 5.10812C20.0131 6.28551 20.9616 6.87421 21.4808 7.82274",
            Icon::Display => "M5 2.25201C4.2255 2.4206 3.64118 2.70197 3.17157 3.17157C2 4.34315 2 6.22876 2 10V11C2 13.8284 2 15.2426 2.87868 16.1213C3.75736 17 5.17157 17 8 17H16C18.8284 17 20.2426 17 21.1213 16.1213C22 15.2426 22 13.8284 22 11V10C22 6.22876 22 4.34315 20.8284 3.17157C19.6569 2 17.7712 2 14 2H10C9.65081 2 9.31779 2 9 2.00093M16 22H8M12 17L12 22M12 13H2M22 13H16",
            Icon::Export => "M12 20C7.58172 20 4 16.4183 4 12M20 12C20 14.5264 18.8289 16.7793 17 18.2454M12 14L12 4M9 7L12 4L15 7",
            Icon::Shortcuts => "M16 5C18.8284 5 20.2426 5 21.1213 5.87868C22 6.75736 22 8.17157 22 11V13C22 15.8284 22 17.2426 21.1213 18.1213C20.2426 19 18.8284 19 16 19H8C5.17157 19 3.75736 19 2.87868 18.1213C2 17.2426 2 15.8284 2 13V11C2 8.17157 2 6.75736 2.87868 5.87868C3.75736 5 5.17157 5 8 5H12M7 16H17M6 9H6.0001M9 9H9.0001M12 9H12.0001M15 9H15.0001M18 9H18.0001M18 12H18.0001M15 12H15.0001M12 12H12.0001M9 12H9.0001M6 12H6.0001",
            Icon::About => "M12 17V11M7 3.33782C8.47087 2.48697 10.1786 2 12 2C17.5228 2 22 6.47715 22 12C22 17.5228 17.5228 22 12 22C6.47715 22 2 17.5228 2 12C2 10.1786 2.48697 8.47087 3.33782 7M12 8H12.0001",
            Icon::Fullscreen => "M10 22C6.22876 22 4.34315 22 3.17157 20.8284C2 19.6569 2 17.7712 2 14M10 2C6.22876 2 4.34315 2 3.17157 3.17157C2.92939 3.41375 2.73727 3.68645 2.58487 4M2 10C2 9.26451 2 8.60074 2.00869 8M14 2C17.7712 2 19.6569 2 20.8284 3.17157C22 4.34315 22 6.22876 22 10M14 22C17.7712 22 19.6569 22 20.8284 20.8284C21.0706 20.5862 21.2627 20.3136 21.4151 20M22 14C22 14.7355 22 15.3993 21.9913 16",
            Icon::LeaveFullscreen => "M2 14C5.77124 14 7.65685 14 8.82843 15.1716C10 16.3431 10 18.2288 10 22M10 2C10 5.77124 10 7.65685 8.82843 8.82843M2 10C3.16976 10 4.15811 10 5 9.96504M14 22C14 18.2288 14 16.3431 15.1716 15.1716M22 14C20.8302 14 19.8419 14 19 14.035M22 10C18.2288 10 16.3431 10 15.1716 8.82843C14 7.65685 14 5.77124 14 2",
            Icon::Quit => "M15 12L2 12M5.5 15L2 12L5.5 9M9.00195 7C9.01406 4.82497 9.11051 3.64706 9.87889 2.87868C10.7576 2 12.1718 2 15.0002 2L16.0002 2C18.8286 2 20.2429 2 21.1215 2.87868C22.0002 3.75736 22.0002 5.17157 22.0002 8L22.0002 16C22.0002 18.8284 22.0002 20.2426 21.1215 21.1213C20.3531 21.8897 19.1752 21.9862 17 21.9983M9.00195 17C9.01406 19.175 9.11051 20.3529 9.87889 21.1213C10.5202 21.7626 11.4467 21.9359 13 21.9827",
            Icon::Menu => "M4 7L7 7M11 7L20 7M20 17H17M13 17L4 17M4 12H7L20 12",
            Icon::Cross => "M19.0068 5L15.5068 8.5M12.0068 12L5.00684 19M19 19L5 5",
            Icon::Minus => "M4 12H20",
            Icon::Plus => "M4 12H20M12 4V20",
            Icon::Fill => "M12 3L12 16M16 11.625L12 16L8 11.625M4 21L8 21M12 21L20 21",
            Icon::Copy => "M20.9983 10C20.9862 7.82497 20.8897 6.64706 20.1213 5.87868C19.2426 5 17.8284 5 15 5H12C9.17157 5 7.75736 5 6.87868 5.87868C6 6.75736 6 8.17157 6 11V16C6 18.8284 6 20.2426 6.87868 21.1213C7.75736 22 9.17157 22 12 22H15C17.8284 22 19.2426 22 20.1213 21.1213C21 20.2426 21 18.8284 21 16V15M3 10V16C3 17.6569 4.34315 19 6 19M18 5C18 3.34315 16.6569 2 15 2H11C7.22876 2 5.34315 2 4.17157 3.17157C3.51839 3.82475 3.22937 4.69989 3.10149 6",
            Icon::Trash => "M9.1709 4C9.58273 2.83481 10.694 2 12.0002 2C13.3064 2 14.4177 2.83481 14.8295 4M20.5001 6H3.5M5.1665 8.5L5.62644 15.3991C5.80344 18.054 5.89194 19.3815 6.75694 20.1907C7.62195 21 8.95235 21 11.6132 21H12.3865C15.0473 21 16.3777 21 17.2427 20.1907C18.1077 19.3815 18.1962 18.054 18.3732 15.3991M18.6332 11.5L18.8332 8.5M9.5 11L10 16M14.5 11L14 16",
            Icon::Timer => "M12 13V9M10 2H14M7.5 5.20404C8.82378 4.43827 10.3607 4 12 4C16.9706 4 21 8.02944 21 13C21 17.9706 16.9706 22 12 22C7.02944 22 3 17.9706 3 13C3 11.3607 3.43827 9.82378 4.20404 8.5",
            Icon::Lyrics => "M8 12H9M12 12H16M16 8H15M12 8H8M8 16H13M3 14V10C3 6.22876 3 4.34315 4.17157 3.17157C5.34315 2 7.22876 2 11 2H13C16.7712 2 18.6569 2 19.8284 3.17157C20.4816 3.82476 20.7706 4.69989 20.8985 6M21 10V14C21 17.7712 21 19.6569 19.8284 20.8284C18.6569 22 16.7712 22 13 22H11C7.22876 22 5.34315 22 4.17157 20.8284C3.51839 20.1752 3.22937 19.3001 3.10149 18",
            Icon::Play => "M20.4086 9.35258C22.5305 10.5065 22.5305 13.4935 20.4086 14.6474L7.59662 21.6145C5.53435 22.736 3 21.2763 3 18.9671L3 5.0329C3 2.72368 5.53435 1.26402 7.59661 2.38548L20.4086 9.35258Z",
            Icon::Pause => "M2 6C2 4.11438 2 3.17157 2.58579 2.58579C3.17157 2 4.11438 2 6 2C7.88562 2 8.82843 2 9.41421 2.58579C10 3.17157 10 4.11438 10 6V18C10 19.8856 10 20.8284 9.41421 21.4142C8.82843 22 7.88562 22 6 22C4.11438 22 3.17157 22 2.58579 21.4142C2 20.8284 2 19.8856 2 18V6ZM14 6C14 4.11438 14 3.17157 14.5858 2.58579C15.1716 2 16.1144 2 18 2C19.8856 2 20.8284 2 21.4142 2.58579C22 3.17157 22 4.11438 22 6V18C22 19.8856 22 20.8284 21.4142 21.4142C20.8284 22 19.8856 22 18 22C16.1144 22 15.1716 22 14.5858 21.4142C14 20.8284 14 19.8856 14 18V6Z",
            Icon::Previous => "M8.09015 14.6474C6.30328 13.4935 6.30328 10.5065 8.09015 9.35258L18.8792 2.38548C20.6158 1.26402 22.75 2.72368 22.75 5.0329V18.9671C22.75 21.2763 20.6158 22.736 18.8792 21.6145L8.09015 14.6474ZM2 5C2 4.58579 2.33579 4.25 2.75 4.25C3.16421 4.25 3.5 4.58579 3.5 5V19C3.5 19.4142 3.16421 19.75 2.75 19.75C2.33579 19.75 2 19.4142 2 19V5Z",
            Icon::Next => "M16.6598 14.6474C18.4467 13.4935 18.4467 10.5065 16.6598 9.35258L5.87083 2.38548C4.13419 1.26402 2 2.72368 2 5.0329V18.9671C2 21.2763 4.13419 22.736 5.87083 21.6145L16.6598 14.6474ZM22.75 5C22.75 4.58579 22.4142 4.25 22 4.25C21.5858 4.25 21.25 4.58579 21.25 5V19C21.25 19.4142 21.5858 19.75 22 19.75C22.4142 19.75 22.75 19.4142 22.75 19V5Z",
            Icon::Song => "M13 12V7V2M13 18C13 20.2092 11.2092 22 9 22C6.7908 22 5 20.2092 5 18C5 15.7908 6.7908 14 9 14C11.2092 14 13 15.7908 13 18ZM19 8C15.6863 8 13 5.31371 13 2",
            Icon::Shuffle => "M2 17H5.60286M22 7H18.3971C16.7379 7 15.9082 7 15.2205 7.3894C14.5327 7.7788 14.1059 8.49021 13.2522 9.91303L10.7478 14.087L10.7478 14.087C10.0958 15.1737 9.69278 15.8454 9.23234 16.2756M20 5L22 7L20 9M2 7H6.66762C7.28299 7 7.59068 7 7.8746 7.05526C8.51417 7.17975 9.09582 7.50908 9.53163 7.99346C9.72509 8.20848 9.88339 8.47232 10.2 9M22 17H17.3324C16.717 17 16.4093 17 16.1254 16.9447C15.4858 16.8202 14.9042 16.4909 14.4684 16.0065C14.2749 15.7915 14.1166 15.5277 13.8 15M20 19L22 17L20 15",
            Icon::Repeat => "M9.5 19H9.00028C6.62153 19 4.51981 17.8135 3.25478 16M9 3L11 5H9C5.13401 5 2 8.13401 2 12M15 21L13 19H15C18.866 19 22 15.866 22 12M14.5 5H15C17.3787 5 19.4804 6.18652 20.7453 8",
            Icon::Volume => "M20 6C20 6 21.5 7.8 21.5 12C21.5 16.2 20 18 20 18M18 9C18 9 18.5 9.9 18.5 12C18.5 14.1 18 15 18 15M1.95912 8.57679C2.24531 8.04563 2.79288 7.53042 3.34046 7.27707C3.93979 6.99979 4.62675 6.99979 6.00066 6.99979C6.51273 6.99979 6.76877 6.99979 7.01678 6.95791C7.26196 6.9165 7.50104 6.84478 7.72853 6.74438C7.95863 6.64283 8.17239 6.50189 8.59989 6.22002L8.5999 6.22002L8.81883 6.07566C11.3618 4.39898 12.6333 3.56063 13.7006 3.92487C13.9053 3.9947 14.1034 4.09551 14.2803 4.21984C15.203 4.86829 15.2731 6.37699 15.4133 9.3944C15.4652 10.5117 15.5006 11.4679 15.5006 11.9998C15.5006 12.5317 15.4652 13.4879 15.4133 14.6052C15.2731 17.6226 15.203 19.1313 14.2803 19.7797C14.1034 19.9041 13.9053 20.0049 13.7006 20.0747C12.6333 20.4389 11.3618 19.6006 8.81883 17.9239L8.5999 17.7796L8.59988 17.7795C8.17239 17.4977 7.95863 17.3567 7.72853 17.2552C7.50104 17.1548 7.26196 17.0831 7.01678 17.0417C6.76877 16.9998 6.51273 16.9998 6.00066 16.9998C4.62675 16.9998 3.93979 16.9998 3.34046 16.7225C2.79288 16.4692 2.24531 15.9539 1.95912 15.4228C1.64589 14.8414 1.60905 14.237 1.53537 13.0282C1.52445 12.849 1.51574 12.6722 1.50977 12.4998",
            Icon::Muted => "M20 6C20 6 21.5 7.8 21.5 12C21.5 14.5044 20.9667 16.1555 20.536 17.0804M18 9C18 9 18.5 9.9 18.5 12C18.5 13.3879 18.2816 14.2517 18.1335 14.6779M1.95898 8.57672C2.24518 8.04552 2.79278 7.53032 3.34038 7.27702C3.93968 6.99972 4.62668 6.99972 6.00058 6.99972C6.47768 6.99972 6.73258 6.99972 6.96578 6.96582M9.24805 5.79269C11.5082 4.30589 12.6948 3.58169 13.7003 3.92489C13.905 3.99469 14.1031 4.09549 14.28 4.21979C15.2027 4.86829 15.2728 6.37699 15.413 9.39439C15.4649 10.5117 15.5003 11.4679 15.5003 11.9998C15.5003 12.0145 15.5003 12.0296 15.5002 12.0449M15.3768 15.377C15.2538 17.885 15.1207 19.1893 14.2803 19.7799C14.1034 19.9043 13.9053 20.0051 13.7006 20.0749C12.6333 20.4391 11.3618 19.6008 8.81877 17.9241L8.59987 17.7798V17.7797C8.17237 17.4979 7.95857 17.3569 7.72847 17.2554C7.50097 17.155 7.26197 17.0833 7.01677 17.0419C6.76877 17 6.51267 17 6.00067 17C4.62677 17 3.93977 17 3.34047 16.7227C2.79287 16.4694 2.24527 15.9541 1.95907 15.423C1.64587 14.8416 1.60907 14.2372 1.53537 13.0284C1.52447 12.8492 1.51567 12.6724 1.50977 12.5M2 2L22 22",
            Icon::Theme => "M7 20.6622C8.47087 21.513 10.1786 22 12 22C17.5228 22 22 17.5228 22 12C22 11.5373 21.3065 11.4608 21.0672 11.8568C19.9289 13.7406 17.8615 15 15.5 15C11.9101 15 9 12.0899 9 8.5C9 6.13845 10.2594 4.07105 12.1432 2.93276C12.5392 2.69347 12.4627 2 12 2C6.47715 2 2 6.47715 2 12C2 13.8214 2.48697 15.5291 3.33782 17",
            Icon::Clock => "M12 8V12L14.5 14.5M7 3.33782C8.47087 2.48697 10.1786 2 12 2C17.5228 2 22 6.47715 22 12C22 17.5228 17.5228 22 12 22C6.47715 22 2 17.5228 2 12C2 10.1786 2.48697 8.47087 3.33782 7",
            Icon::SkipButtons => "M2 11V18.9671C2 21.2763 4.13419 22.736 5.87083 21.6145L16.6598 14.6474C18.4467 13.4935 18.4467 10.5065 16.6598 9.35258L5.87084 2.38548C4.13419 1.26402 2 2.72368 2 5.03289V7M22 5V12M22 16V19",
            Icon::Cursor => "M9 4.94198C6.47561 4.02693 5.129 3.65381 4.39141 4.39141C3.55146 5.23136 4.15187 6.86106 5.3527 10.1205L7.3603 15.5696C7.96225 17.2035 8.26322 18.0204 8.92489 18.1658C9.58656 18.3111 10.2022 17.6955 11.4334 16.4643L12.6361 15.2616L16.5744 19.1999L16.5744 19.1999C16.9822 19.6077 17.186 19.8116 17.4135 19.9058C17.7168 20.0314 18.0575 20.0314 18.3608 19.9058C18.5882 19.8116 18.7921 19.6077 19.1999 19.1999C19.6077 18.7921 19.8116 18.5882 19.9058 18.3608C20.0314 18.0575 20.0314 17.7168 19.9058 17.4135C19.8116 17.186 19.6077 16.9821 19.1999 16.5744L15.2616 12.6361L16.4643 11.4334C17.6955 10.2022 18.3111 9.58656 18.1658 8.92489C18.0204 8.26322 17.2035 7.96225 15.5696 7.3603L13 6.41359",
            Icon::Style => "M2 9.5H22M9 21.9799L9 9.50007M2 12C2 7.28596 2 4.92893 3.46447 3.46447C4.92893 2 7.28595 2 12 2C16.714 2 19.0711 2 20.5355 3.46447C22 4.92893 22 7.28596 22 12C22 16.714 22 19.0711 20.5355 20.5355C19.0711 22 16.714 22 12 22C7.28595 22 4.92893 22 3.46447 20.5355C2.49073 19.5618 2.16444 18.1934 2.0551 16",
            Icon::Size => "M22 19H13C9.22876 19 7.34315 19 6.17157 17.8284C5.51839 17.1752 5.22937 16.3001 5.10149 15M5 11V2M8 5H11C14.7712 5 16.6569 5 17.8284 6.17157C18.4816 6.82475 18.7706 7.69989 18.8985 9M2 5H5M19 19V22M19 13V16",
            Icon::Alignment => "M5 6H19M10 10H19M5 14H9.6M13 14H19M10 18H19",
            Icon::Flow => "M4 8H13M6 13H13M8 18H13M17 20V4L20 8",
            Icon::Writing => "M14.3601 4.07866L15.2869 3.15178C16.8226 1.61607 19.3125 1.61607 20.8482 3.15178C22.3839 4.68748 22.3839 7.17735 20.8482 8.71306L19.9213 9.63993M14.3601 4.07866C14.3601 4.07866 14.4759 6.04828 16.2138 7.78618C17.9517 9.52407 19.9213 9.63993 19.9213 9.63993M14.3601 4.07866L12 6.43872M8.5 9.93872L5.83882 12.5999L5.83881 12.5999C5.26166 13.1771 4.97308 13.4656 4.7249 13.7838C4.43213 14.1592 4.18114 14.5653 3.97634 14.995C3.80273 15.3593 3.67368 15.7465 3.41556 16.5208L2.32181 19.8021L2.05445 20.6042C1.92743 20.9852 2.0266 21.4053 2.31063 21.6894C2.59466 21.9734 3.01478 22.0726 3.39584 21.9456L4.19792 21.6782L7.47918 20.5844L7.47919 20.5844C8.25353 20.3263 8.6407 20.1973 9.00498 20.0237C9.43469 19.8189 9.84082 19.5679 10.2162 19.2751C10.5344 19.0269 10.8229 18.7383 11.4001 18.1612L11.4001 18.1612L11.5613 18L14.6607 14.9006L19.9213 9.63993M4.19792 21.6782L2.32181 19.8021",
            Icon::Motion => "M12 19C9.49345 19 7.91806 17.6547 6.86651 16.3888C6.42721 15.8599 5.58617 15.867 5.20168 16.4323C4.50078 17.4629 3.68402 18.4127 2 18.7859M22 18.7859C20.4123 18.4341 19.5955 17.5697 18.9199 16.6083C18.4965 16.0059 17.5655 16.0425 17.1055 16.6208C16.6953 17.1365 16.2063 17.6119 15.6148 18M12 9C14.5065 9 16.0819 7.65471 17.1335 6.38877C17.5728 5.85991 18.4138 5.86697 18.7983 6.43233C19.4992 7.46288 20.316 8.41274 22 8.78594M2 8.78594C3.58767 8.4341 4.40448 7.56969 5.08009 6.60834C5.50345 6.00591 6.43454 6.04252 6.89447 6.62076C7.30467 7.13646 7.79373 7.6119 8.38519 8M22 13.7859C20.4123 13.4341 19.5955 12.5697 18.9199 11.6083C18.4965 11.0059 17.5655 11.0425 17.1055 11.6208C16.0541 12.9427 14.4844 14 12 14C9.49345 14 7.91806 12.6547 6.86651 11.3888C6.42721 10.8599 5.58617 10.867 5.20168 11.4323C4.50078 12.4629 3.68402 13.4127 2 13.7859",
            Icon::ArtistBackground => "M16 6C16 8.2092 14.2092 10 12 10C9.7908 10 8 8.2092 8 6C8 3.7908 9.7908 2 12 2C14.2092 2 16 3.7908 16 6ZM15 20.6151C14.0907 20.8619 13.0736 21 12 21C8.13401 21 5 19.2091 5 17C5 14.7909 8.13401 13 12 13C15.866 13 19 14.7909 19 17C19 17.3453 18.9234 17.6804 18.7795 18",
            Icon::AlbumColours => "M2 8V6C2 3.79086 3.79086 2 6 2C8.20914 2 10 3.79086 10 6V18C10 20.2091 8.20914 22 6 22C3.79086 22 2 20.2091 2 18V12M10 8.24268L13.3137 4.92902C14.8758 3.36692 17.4084 3.36692 18.9705 4.92902C20.5326 6.49112 20.5326 9.02378 18.9705 10.5859L9.3064 20.25M6 22L13 22M15.5547 14H18C20.2091 14 22 15.7909 22 18C22 20.2091 20.2091 22 18 22H17M7 18C7 18.5523 6.55228 19 6 19C5.44772 19 5 18.5523 5 18C5 17.4477 5.44772 17 6 17C6.55228 17 7 17.4477 7 18Z",
            Icon::GeniusNotes => "M8 9H16M8 12.5H13.5M2 10.5C2 7.22657 2 5.58985 2.7368 4.38751C3.14908 3.71473 3.71473 3.14908 4.38751 2.7368C5.58985 2 7.22657 2 10.5 2H13.5C16.7734 2 18.4101 2 19.6125 2.7368C20.2853 3.14908 20.8509 3.71473 21.2632 4.38751C22 5.58985 22 7.22657 22 10.5V11.5C22 13.8297 22 14.9946 21.6194 15.9134C21.1119 17.1386 20.1386 18.1119 18.9134 18.6194C18.2531 18.8929 17.4658 18.9698 16.2104 18.9915C15.36 19.0061 14.9349 19.0134 14.5972 19.2098C14.2595 19.4062 14.0492 19.7614 13.6288 20.4718L13.0867 21.3877C12.6035 22.204 11.3965 22.204 10.9133 21.3877L10.3712 20.4718C9.95073 19.7614 9.74049 19.4063 9.40279 19.2098C9.06509 19.0134 8.63992 19.0061 7.78958 18.9915C6.53422 18.9698 5.74689 18.8929 5.08658 18.6194C3.86144 18.1119 2.88807 17.1386 2.3806 15.9134",
            Icon::Audio => "M12 4L12 20M16 7L16 9M16 13L16 17M8 17L8 15M8 11L8 7M20 11L20 13M4 11L4 13",
            Icon::Quality => "M9.5 14C11.1569 14 12.5 15.3431 12.5 17C12.5 18.6568 11.1569 20 9.5 20C7.84315 20 6.5 18.6568 6.5 17C6.5 15.3431 7.84315 14 9.5 14ZM14.5 3.99998C12.8431 3.99998 11.5 5.34312 11.5 6.99998C11.5 8.65683 12.8431 9.99998 14.5 9.99998C16.1569 9.99998 17.5 8.65683 17.5 6.99998C17.5 5.34312 16.1569 3.99998 14.5 3.99998ZM11.0001 7.00001L6.0001 7M3.00002 7.00001L2 7.00001M13 17L18 17M21.0001 17L22.0001 17M2 17H6M22 7H18",
            Icon::Stretch => "M3 2V22M21 10V22M21 2V6M8 15V16C8 17.8856 8 18.8284 8.58579 19.4142C9.17157 20 10.1144 20 12 20C13.8856 20 14.8284 20 15.4142 19.4142C16 18.8284 16 17.8856 16 16V16V8C16 6.11439 16 5.17157 15.4142 4.58579C14.8284 4 13.8856 4 12 4C10.1144 4 9.17157 4 8.58579 4.58579C8 5.17157 8 6.11438 8 8V11",
            Icon::Window => "M2 9.5H22M9 21L9 10M2 12C2 7.28596 2 4.92893 3.46447 3.46447C4.92893 2 7.28595 2 12 2C16.714 2 19.0711 2 20.5355 3.46447C22 4.92893 22 7.28596 22 12C22 16.714 22 19.0711 20.5355 20.5355C19.0711 22 16.714 22 12 22C7.28595 22 4.92893 22 3.46447 20.5355C2.49073 19.5618 2.16444 18.1934 2.0551 16M12 6H12.0001M9 6H9.0001M6 6H6.0001",
            Icon::PreviousLayout => "M10 18L4 12L10 6M4 12H14.5M20 12H17.5",
            Icon::NextLayout => "M14 18L20 12L14 6M20 12H9.5M4 12H6.5",
            Icon::SeekBack => "M14 4.5L12 2C17.5228 2 22 6.47715 22 12C22 17.5228 17.5228 22 12 22C8.7288 22 5.82446 20.4293 4 18.001M8 2.83209C6.87754 3.32251 5.86251 4.01303 5 4.85857C3.14864 6.67349 2 9.20261 2 12C2 12.6849 2.06886 13.3538 2.20004 14M14 8.5H11.3604C11.1452 8.5 10.9541 8.63772 10.886 8.84189L10.2194 10.8419C10.1114 11.1657 10.3524 11.5 10.6937 11.5H12C13.1046 11.5 14 12.3954 14 13.5C14 14.6046 13.1046 15.5 12 15.5H10",
            Icon::SeekForward => "M10 4.5L12 2C6.47715 2 2 6.47715 2 12C2 12.6849 2.06886 13.3538 2.20004 14M16 2.83209C19.5318 4.3752 22 7.89936 22 12C22 17.5228 17.5228 22 12 22C8.72852 22 5.82443 20.4287 4 18M14 8.5H11.3604C11.1452 8.5 10.9541 8.63772 10.886 8.84189L10.2194 10.8419C10.1114 11.1657 10.3524 11.5 10.6937 11.5H12C13.1046 11.5 14 12.3954 14 13.5C14 14.6046 13.1046 15.5 12 15.5H10",
            Icon::MarkStart => "M21 12L8 12M12.375 16L8 12L12.375 8M3 4L3 8M3 12L3 20",
            Icon::MarkEnd => "M3 12L16 12M11.625 8L16 12L11.625 16M21 20L21 16M21 12L21 4",
            Icon::Singing => "M7 8C7 5.23858 9.23858 3 12 3C14.7614 3 17 5.23858 17 8V11C17 13.7614 14.7614 16 12 16C9.23858 16 7 13.7614 7 11V8ZM11 8H13M10 11L14 11M20 10V11C20 14.012 18.3354 16.6353 15.876 18M4 10V11C4 15.4183 7.58172 19 12 19M12 19V22",
            Icon::Font => "M12 7H10C9.05719 7 8.58579 7 8.29289 7.32544C8 7.65087 8 8.17466 8 9.22222V9.75M12 7H14C14.9428 7 15.4142 7 15.7071 7.32544C16 7.65087 16 8.17466 16 9.22222V9.75M12 7V17M12 17H9.5M12 17H15M22 12C22 16.714 22 19.0711 20.5355 20.5355C19.0711 22 16.714 22 12 22C7.28595 22 4.92893 22 3.46447 20.5355C2 19.0711 2 16.714 2 12C2 7.28595 2 4.92893 3.46447 3.46447C4.92893 2 7.28595 2 12 2C16.714 2 19.0711 2 20.5355 3.46447C21.5093 4.43821 21.8356 5.80655 21.9449 8",
            Icon::Picture => "M18 8C18 9.1046 17.1046 10 16 10C14.8954 10 14 9.1046 14 8C14 6.8954 14.8954 6 16 6C17.1046 6 18 6.8954 18 8ZM5 13.307L5.81051 12.5542C6.73658 11.6941 8.18321 11.7424 9.04988 12.6623L11.6974 15.4727C12.2356 16.0439 13.1166 16.1209 13.7457 15.6516C14.6522 14.9753 15.9144 15.0522 16.7322 15.8334L19 18M22 12C22 16.714 22 19.0711 20.5355 20.5355C19.0711 22 16.714 22 12 22C7.28595 22 4.92893 22 3.46447 20.5355C2 19.0711 2 16.714 2 12C2 7.28595 2 4.92893 3.46447 3.46447C4.92893 2 7.28595 2 12 2C16.714 2 19.0711 2 20.5355 3.46447C21.5093 4.43821 21.8356 5.80655 21.9449 8",
            Icon::Setup => "M7.84308 20.1979L7.8431 20.1979C9.8718 21.3993 10.8862 22 12 22C13.1138 22 14.1282 21.3993 16.1569 20.1979L16.8431 19.7915L16.8431 19.7915C18.8718 18.5901 19.8862 17.9894 20.4431 17C21 16.0106 21 14.8092 21 12.4063M20.8147 8C20.7326 7.62759 20.6141 7.3038 20.4431 7C19.8862 6.01057 18.8718 5.40987 16.8431 4.20846L16.8431 4.20846L16.1569 3.80211C14.1282 2.6007 13.1138 2 12 2C10.8862 2 9.8718 2.6007 7.84308 3.80211L7.15692 4.20846C5.1282 5.40987 4.11384 6.01057 3.55692 7C3 7.98943 3 9.19084 3 11.5937V12.4063C3 14.8092 3 16.0106 3.55692 17C3.78326 17.4021 4.08516 17.74 4.5 18.0802M15 12C15 13.6569 13.6569 15 12 15C10.3431 15 9 13.6569 9 12C9 10.3431 10.3431 9 12 9C13.6569 9 15 10.3431 15 12Z",
            Icon::Check => "M14 12L9 17L5 13M16.5 9.5L19 7",
        };
        (path, filled)
    }

    fn drawing(self) -> &'static Drawing {
        static DRAWINGS: OnceLock<Vec<Drawing>> = OnceLock::new();
        let drawings = DRAWINGS.get_or_init(|| {
            let drawings = Icon::ALL.iter().map(|icon| {
                let (path, filled) = icon.data();
                Drawing::new(path, GRID, filled)
            });
            drawings.collect()
        });
        &drawings[self as usize]
    }

    /// Paints the icon in `color` on the square `rect`.
    pub fn paint(self, painter: &Painter, rect: Rect, color: Color32) {
        self.drawing().paint(painter, rect, color);
    }
}

/// A mark made of lines or of filled shapes, ready to be drawn at any size.
#[derive(Debug, Default)]
pub(super) struct Drawing {
    lines: Vec<Line>,
    shapes: Vec<Filled>,
    /// The upright and the level lines.
    levels: [Vec<Level>; 2],
}

/// A line that runs along an axis, or an edge that does: its place on the other axis, and its
/// length, in shares of the box.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Level {
    at: f32,
    length: f32,
}

/// Where a line is cut across: the way it goes there, how far the cut is moved along that, and half
/// the length of the cut, both in halves of the line's thickness.
#[derive(Clone, Copy, Debug)]
struct Cut {
    at: Vec2,
    way: Vec2,
    along: f32,
    half: f32,
}

#[derive(Debug)]
struct Line {
    cuts: Vec<Cut>,
    closed: bool,
}

/// A shape with any outline, cut into triangles.
#[derive(Debug)]
struct Filled {
    /// The corners of the outline, each with the way out of the shape, which is as long as it takes
    /// to move the edges at both sides by one.
    corners: Vec<(Vec2, Vec2)>,
    triangles: Vec<[u32; 3]>,
}

impl Drawing {
    /// The mark that `path` describes as SVG path data on a square of `grid` units, `filled` or as
    /// lines. Path data that cannot be read gives an empty one.
    pub(super) fn new(path: &str, grid: f32, filled: bool) -> Self {
        let Some(parts) = parse(path) else {
            return Self::default();
        };
        let mut drawing = Self::default();
        // Places from here on are relative to the middle of the box, in shares of it.
        let place = |p: Vec2| p / grid - Vec2::splat(0.5);
        for Part { points, closed } in parts {
            let points = if filled {
                points
            } else {
                rounded(&points, closed)
            };
            let points: Vec<Vec2> = points.into_iter().map(place).collect();
            drawing.level(&points, closed || filled);
            if filled {
                drawing.shapes.push(Filled::new(points));
            } else {
                drawing.lines.push(Line::new(&points, closed));
            }
        }
        drawing
    }

    fn level(&mut self, points: &[Vec2], closed: bool) {
        for (a, b) in sides(points, closed) {
            let side = (b - a).abs();
            for axis in 0..2 {
                if side[axis] <= LEVEL * side[1 - axis] {
                    self.levels[axis].push(Level {
                        at: (a[axis] + b[axis]) / 2.0,
                        length: side[1 - axis],
                    });
                }
            }
        }
    }

    /// How thick the lines are in a box `side` points wide, or 0 for filled shapes.
    fn thickness(&self, side: f32) -> f32 {
        if self.lines.is_empty() {
            0.0
        } else {
            (STROKE / GRID * side).max(MIN_STROKE)
        }
    }

    /// Where the middle of the mark goes in `rect`: on the middle of a pixel or between two, as most
    /// of its upright and level lines are sharper.
    pub(super) fn middle(&self, rect: Rect, pixels_per_point: f32) -> Pos2 {
        let side = rect.width();
        let width = self.thickness(side) * pixels_per_point;
        let middle = rect.center().to_vec2() * pixels_per_point;
        let mut at = Vec2::ZERO;
        for axis in 0..2 {
            let blur = |shift: f32| -> f32 {
                let levels = self.levels[axis].iter();
                let off = levels.map(|level| {
                    let at = level.at * side * pixels_per_point + shift;
                    level.length * off_pixels(at, width)
                });
                off.sum()
            };
            let shift = if blur(0.0) <= blur(0.5) { 0.0 } else { 0.5 };
            at[axis] = (middle[axis] - shift).round() + shift;
        }
        (at / pixels_per_point).to_pos2()
    }

    /// Paints the mark in `color` on the square `rect`.
    pub(super) fn paint(&self, painter: &Painter, rect: Rect, color: Color32) {
        let middle = self.middle(rect, painter.pixels_per_point());
        self.paint_around(painter, middle, rect.width(), color, 0.0);
    }

    /// Paints the mark in `color`, `side` points wide around `middle`. Filled shapes are larger by
    /// `more` pixels on all sides, which hides the seam below one that is laid over their edge.
    pub(super) fn paint_around(
        &self,
        painter: &Painter,
        middle: Pos2,
        side: f32,
        color: Color32,
        more: f32,
    ) {
        // The soft edge is one pixel wide.
        let pixel = 1.0 / painter.pixels_per_point();
        let mut mesh = Mesh::default();
        for line in &self.lines {
            line.add(&mut mesh, middle, side, self.thickness(side), pixel, color);
        }
        for shape in &self.shapes {
            shape.add(&mut mesh, middle, side, more * pixel, pixel, color);
        }
        painter.add(Shape::mesh(mesh));
    }
}

#[cfg(test)]
impl Drawing {
    /// How many filled shapes there are, or `None` if one of them is not all covered by triangles.
    pub(super) fn whole_shapes(&self) -> Option<usize> {
        let whole = |shape: &Filled| shape.triangles.len() + 2 == shape.corners.len();
        self.shapes.iter().all(whole).then_some(self.shapes.len())
    }
}

/// How far a line `width` pixels thick, with its middle at `at`, is from covering whole pixels.
fn off_pixels(at: f32, width: f32) -> f32 {
    // Lines of an odd number of pixels have their middle on that of a pixel.
    let whole = (width + 0.25).floor();
    let at = at - 0.5 * (whole % 2.0);
    (at - at.round()).abs()
}

/// The sides from point to point, with the one back to the first if it is `closed`.
fn sides(points: &[Vec2], closed: bool) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
    let back = points.last().zip(points.first()).filter(|_| closed);
    let sides = points.windows(2).map(|side| (side[0], side[1]));
    sides.chain(back.map(|(last, first)| (*last, *first)))
}

impl Line {
    fn new(points: &[Vec2], closed: bool) -> Self {
        let n = points.len();
        let mut cuts = vec![];
        let round = |i: usize| (i as f32 / END_STEPS as f32 * TAU / 4.0).sin_cos();
        let way = |from: usize, to: usize| (points[to] - points[from]).normalized();
        if !closed && n > 1 {
            for i in (1..=END_STEPS).rev() {
                let (along, half) = round(i);
                cuts.push(Cut {
                    at: points[0],
                    way: way(0, 1),
                    along: -along,
                    half,
                });
            }
        }
        for (i, &at) in points.iter().enumerate().filter(|_| n > 1) {
            let before = (closed || i > 0).then(|| way((i + n - 1) % n, i));
            let after = (closed || i + 1 < n).then(|| way(i, (i + 1) % n));
            let ways = [before.or(after), after.or(before)].map(Option::unwrap_or_default);
            let way = (ways[0] + ways[1]).normalized();
            cuts.push(Cut {
                at,
                way,
                along: 0.0,
                // Longer in a bend, so that the line keeps its width.
                half: 1.0 / ways[0].dot(way).max(0.5),
            });
        }
        if !closed && n > 1 {
            for i in 1..=END_STEPS {
                let (along, half) = round(i);
                cuts.push(Cut {
                    at: points[n - 1],
                    way: way(n - 2, n - 1),
                    along,
                    half,
                });
            }
        }
        Self { cuts, closed }
    }

    /// Adds the line to `mesh`, with its ends: laid over it, they would show as dots where the soft
    /// edges add up.
    fn add(
        &self,
        mesh: &mut Mesh,
        middle: Pos2,
        side: f32,
        thickness: f32,
        pixel: f32,
        color: Color32,
    ) {
        let first = mesh.vertices.len() as u32;
        let (inner, outer) = ((thickness - pixel) / 2.0, (thickness + pixel) / 2.0);
        for cut in &self.cuts {
            for (across, radius, color) in [
                (-cut.half, outer, Color32::TRANSPARENT),
                (-cut.half, inner, color),
                (cut.half, inner, color),
                (cut.half, outer, Color32::TRANSPARENT),
            ] {
                let to = (cut.way * cut.along + cut.way.rot90() * across) * radius.max(0.0);
                mesh.colored_vertex(middle + cut.at * side + to, color);
            }
        }
        let n = self.cuts.len() as u32;
        let last = if self.closed { n } else { n.saturating_sub(1) };
        for i in 0..last {
            let (from, to) = (first + 4 * i, first + 4 * ((i + 1) % n));
            for k in 0..3 {
                mesh.add_triangle(from + k, from + k + 1, to + k);
                mesh.add_triangle(from + k + 1, to + k, to + k + 1);
            }
        }
    }
}

impl Filled {
    fn new(points: Vec<Vec2>) -> Self {
        let triangles = triangles(&points);
        // Clockwise as it is seen, with y pointing down, where the area is positive.
        let area: f32 = sides(&points, true).map(|(a, b)| cross(a, b)).sum();
        let out = if area > 0.0 { 1.0 } else { -1.0 };
        let n = points.len();
        let corner = |i: usize| {
            let at = points[i];
            let normal = |from: Vec2, to: Vec2| (to - from).normalized().rot90() * out;
            let before = normal(points[(i + n - 1) % n], at);
            let after = normal(at, points[(i + 1) % n]);
            let way = (before + after).normalized();
            (at, way / before.dot(way).max(0.5))
        };
        Self {
            corners: (0..n).map(corner).collect(),
            triangles,
        }
    }

    /// Adds the shape to `mesh`, larger by `more` points on all sides.
    fn add(&self, mesh: &mut Mesh, middle: Pos2, side: f32, more: f32, pixel: f32, color: Color32) {
        let first = mesh.vertices.len() as u32;
        for &(at, out) in &self.corners {
            let edge = middle + at * side + out * more;
            mesh.colored_vertex(edge - out * (pixel / 2.0), color);
            mesh.colored_vertex(edge + out * (pixel / 2.0), Color32::TRANSPARENT);
        }
        for [a, b, c] in &self.triangles {
            mesh.add_triangle(first + 2 * a, first + 2 * b, first + 2 * c);
        }
        let n = self.corners.len() as u32;
        for i in 0..n {
            let (from, to) = (first + 2 * i, first + 2 * ((i + 1) % n));
            mesh.add_triangle(from, from + 1, to);
            mesh.add_triangle(from + 1, to, to + 1);
        }
    }
}

fn cross(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

/// Cuts the polygon `points` into triangles, one corner after the other. egui fills only convex
/// ones.
fn triangles(points: &[Vec2]) -> Vec<[u32; 3]> {
    let area: f32 = sides(points, true).map(|(a, b)| cross(a, b)).sum();
    let sign = area.signum();
    let turn =
        |a: usize, b: usize, c: usize| sign * cross(points[b] - points[a], points[c] - points[b]);
    let mut left: Vec<usize> = (0..points.len()).collect();
    let mut triangles = vec![];
    while left.len() >= 3 {
        let n = left.len();
        let around = |i: usize| [left[(i + n - 1) % n], left[i], left[(i + 1) % n]];
        let free = |&i: &usize| {
            let [a, b, c] = around(i);
            let inside =
                |p: usize| turn(a, b, p) >= 0.0 && turn(b, c, p) >= 0.0 && turn(c, a, p) >= 0.0;
            turn(a, b, c) >= 0.0 && !left.iter().any(|&p| ![a, b, c].contains(&p) && inside(p))
        };
        // An outline that crosses itself has none at some point.
        let Some(i) = (0..n).find(free) else {
            break;
        };
        triangles.push(around(i).map(|i| i as u32));
        left.remove(i);
    }
    triangles
}

/// One piece of a path, from where the pen is put down.
#[derive(Debug, PartialEq)]
struct Part {
    points: Vec<Vec2>,
    closed: bool,
}

/// Reads the path data `path`, with curves as many short lines. It knows the commands `M`, `L`,
/// `H`, `V`, `C` and `Z`, with places on the grid and numbers set apart by spaces or commas, and
/// returns `None` for anything else.
fn parse(path: &str) -> Option<Vec<Part>> {
    let mut parts: Vec<Part> = vec![];
    let mut rest = path.trim_start();
    while let Some(command) = rest.chars().next() {
        rest = &rest[command.len_utf8()..];
        let end = rest.find(|c: char| c.is_alphabetic()).unwrap_or(rest.len());
        let (numbers, after) = rest.split_at(end);
        rest = after;
        let numbers = numbers.split([' ', ',']).filter(|n| !n.is_empty());
        let numbers: Vec<f32> = numbers.map(|n| n.parse().ok()).collect::<Option<_>>()?;
        let count = match command {
            'M' | 'L' => 2,
            'H' | 'V' => 1,
            'C' => 6,
            'Z' => {
                let part = parts.last_mut().filter(|_| numbers.is_empty())?;
                part.closed = true;
                continue;
            }
            _ => return None,
        };
        if numbers.is_empty() || !numbers.len().is_multiple_of(count) {
            return None;
        }
        for (i, to) in numbers.chunks_exact(count).enumerate() {
            if command == 'M' && i == 0 {
                parts.push(Part {
                    points: vec![Vec2::new(to[0], to[1])],
                    closed: false,
                });
                continue;
            }
            // A path begins with `M`, and so does what follows a closed part.
            let part = parts.last_mut().filter(|part| !part.closed)?;
            let from = *part.points.last()?;
            match *to {
                [x] if command == 'H' => part.points.push(Vec2::new(x, from.y)),
                [y] => part.points.push(Vec2::new(from.x, y)),
                [x, y] => part.points.push(Vec2::new(x, y)),
                [a, b, c, d, x, y] => {
                    let bend = [from, Vec2::new(a, b), Vec2::new(c, d), Vec2::new(x, y)];
                    part.points.extend(curve(bend));
                }
                _ => return None,
            }
        }
    }
    parts.iter_mut().for_each(Part::thin);
    Some(parts)
}

impl Part {
    /// Leaves out points that are on the one before, as a side without a length has no way. One of
    /// two stays with them, as a dot is a line that is hardly there.
    fn thin(&mut self) {
        let last = self.points.last().copied();
        let mut kept: Vec<Vec2> = vec![];
        for &point in &self.points {
            if kept.last().is_none_or(|k| (point - *k).length() > SAME) {
                kept.push(point);
            }
        }
        if self.closed && kept.len() > 1 && (kept[kept.len() - 1] - kept[0]).length() <= SAME {
            kept.pop();
        }
        if kept.len() == 1 {
            kept.extend(last.filter(|last| *last != kept[0]));
        }
        self.points = kept;
    }
}

/// Points on the curve with these ends and handles, without its start, the closer the more it bends.
fn curve([a, b, c, d]: [Vec2; 4]) -> impl Iterator<Item = Vec2> {
    let bend = |a: Vec2, b: Vec2| cross(a, b).atan2(a.dot(b)).abs();
    let turn = bend(b - a, c - b) + bend(c - b, d - c);
    let steps = (turn / TAU * TURN_STEPS).ceil() as usize + 2;
    (1..=steps).map(move |i| {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        a * (u * u * u) + b * (3.0 * u * u * t) + c * (3.0 * u * t * t) + d * (t * t * t)
    })
}

/// `points` with its corners rounded by up to [`JOINT`].
fn rounded(points: &[Vec2], closed: bool) -> Vec<Vec2> {
    let n = points.len();
    let mut round = vec![];
    for (i, &point) in points.iter().enumerate() {
        let ends = i == 0 || i + 1 == n;
        let [before, after] = [points[(i + n - 1) % n] - point, points[(i + 1) % n] - point];
        let turn = cross(-before, after).atan2((-before).dot(after)).abs();
        if n < 3 || (ends && !closed) || turn < CORNER {
            round.push(point);
            continue;
        }
        let towards = |side: Vec2| point + side.normalized() * JOINT.min(side.length() / 2.0);
        let (from, to) = (towards(before), towards(after));
        round.extend((0..=CORNER_STEPS).map(|i| {
            let t = i as f32 / CORNER_STEPS as f32;
            let (a, b) = (from + (point - from) * t, point + (to - point) * t);
            a + (b - a) * t
        }));
    }
    round
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::Arc;

    use egui::{Context, RawInput};

    use super::*;

    /// What `draw` paints on a screen with so many pixels to a point.
    pub fn meshes(pixels: f32, mut draw: impl FnMut(&Painter)) -> Vec<Mesh> {
        let ctx = Context::default();
        let mut input = RawInput::default();
        let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.native_pixels_per_point = Some(pixels);
        let mut output = ctx.run_ui(input, |ui| {
            assert_eq!(ui.pixels_per_point(), pixels);
            draw(ui.painter());
        });
        output.textures_delta.clear();
        let drawn = output.shapes.into_iter().map(|clipped| clipped.shape);
        drawn
            .filter_map(|shape| match shape {
                Shape::Mesh(mesh) => Some(Arc::unwrap_or_clone(mesh)),
                _ => None,
            })
            .collect()
    }

    fn read(path: &str) -> Vec<(Vec<[f32; 2]>, bool)> {
        let parts = parse(path).unwrap_or_else(|| panic!("{path}"));
        let points = |part: Part| part.points.into_iter().map(|p| [p.x, p.y]).collect();
        let parts = parts.into_iter();
        parts
            .map(|part| (part.closed, part))
            .map(|(closed, part)| (points(part), closed))
            .collect()
    }

    #[test]
    fn path_data_is_read_with_every_command_that_the_icons_use() {
        let line = |points: &[[f32; 2]]| vec![(points.to_vec(), false)];
        assert_eq!(read(""), vec![]);
        assert_eq!(read("M4 12L12 13"), line(&[[4.0, 12.0], [12.0, 13.0]]));
        assert_eq!(read(" M 4,12 L 12 , 13 "), read("M4 12L12 13"));
        assert_eq!(
            read("M4 12L12 13 1.5 0.25"),
            line(&[[4.0, 12.0], [12.0, 13.0], [1.5, 0.25]])
        );
        assert_eq!(read("M4 12 12 13"), read("M4 12L12 13"));
        assert_eq!(
            read("M4 12H9V2"),
            line(&[[4.0, 12.0], [9.0, 12.0], [9.0, 2.0]])
        );
        let triangle = vec![[4.0, 4.0], [8.0, 4.0], [8.0, 9.0]];
        assert_eq!(read("M4 4H8V9Z"), vec![(triangle.clone(), true)]);
        // The way back to the start is there once.
        assert_eq!(read("M4 4H8V9L4 4Z"), vec![(triangle, true)]);
        let two = [read("M1 2H3"), read("M5 6V7")].concat();
        assert_eq!(read("M1 2H3M5 6V7"), two);
        // A dot is a line of hardly any length, and two points at one place are one.
        assert_eq!(read("M6 9H6.0001")[0].0.len(), 2);
        assert_eq!(read("M4 12L8 12L8 12.0001L12 13")[0].0.len(), 3);

        // A quarter of a circle, all of it on the circle.
        let quarter = &read("M12 2C17.5228 2 22 6.47715 22 12")[0].0;
        assert!(quarter.len() > 16, "{}", quarter.len());
        assert_eq!(
            (quarter[0], quarter[quarter.len() - 1]),
            ([12.0, 2.0], [22.0, 12.0])
        );
        for [x, y] in quarter {
            assert!(((x - 12.0).hypot(y - 12.0) - 10.0).abs() < 0.01, "{x} {y}");
        }
        let used: String = Icon::ALL.iter().map(|icon| icon.data().0).collect();
        let mut used: Vec<char> = used.chars().filter(|c| c.is_alphabetic()).collect();
        used.sort_unstable();
        used.dedup();
        assert_eq!(used, ['C', 'H', 'L', 'M', 'V', 'Z']);
    }

    #[test]
    fn broken_path_data_is_no_mark() {
        for path in [
            "L4 4",
            "Z",
            "4 4",
            "M",
            "M4",
            "M4 4L",
            "M4 4L1",
            "M4 4L1 2 3",
            "M4 4H",
            "M4 4C1 2 3 4 5",
            "M4 4Z1",
            "M4 4ZL5 5",
            "M4 4A1 1 0 0 0 2 2",
            "m4 4",
            "M4 4l1 1",
            "M4 four",
            "M1.2.3 4L5 5",
            "M4 4L1e3 5",
            "M4 4LNaN 5",
            "M4 4L5;5",
            "é",
            "M4 4é",
        ] {
            assert_eq!(parse(path), None, "{path}");
            let drawing = Drawing::new(path, GRID, false);
            assert!(
                drawing.lines.is_empty() && drawing.shapes.is_empty(),
                "{path}"
            );
        }
        // A point alone draws nothing.
        for filled in [true, false] {
            let place = Rect::from_min_size(Pos2::ZERO, Vec2::splat(24.0));
            let point = Drawing::new("M4 4", GRID, filled);
            let drawn = meshes(1.0, |p| point.paint(p, place, Color32::WHITE));
            assert!(drawn.iter().all(|mesh| mesh.calc_bounds().area() <= 4.0));
            assert!(drawn
                .iter()
                .all(|mesh| mesh.vertices.iter().all(|v| !v.pos.any_nan())));
        }
    }

    #[test]
    fn every_icon_has_a_drawing_of_its_own() {
        for (i, icon) in Icon::ALL.into_iter().enumerate() {
            assert_eq!(icon as usize, i, "{icon:?}");
            let same = Icon::ALL
                .into_iter()
                .filter(|o| o.data().0 == icon.data().0);
            assert_eq!(same.count(), 1, "{icon:?}");
        }
    }

    #[test]
    fn less_and_more_have_no_gaps() {
        let across = vec![[4.0, 12.0], [20.0, 12.0]];
        let down = vec![[12.0, 4.0], [12.0, 20.0]];
        assert_eq!(read(Icon::Minus.data().0), [(across.clone(), false)]);
        assert_eq!(read(Icon::Plus.data().0), [(across, false), (down, false)]);
    }

    #[test]
    fn every_icon_fills_its_box_and_stays_inside() {
        for pixels in [1.0, 1.33, 2.0] {
            for side in [16.0, 18.0, 20.0, 24.0, 48.0] {
                // On a pixel and between two.
                for corner in [40.0, 40.4] {
                    let place = Rect::from_min_size(Pos2::new(corner, corner), Vec2::splat(side));
                    for icon in Icon::ALL {
                        let drawn = meshes(pixels, |p| icon.paint(p, place, Color32::WHITE));
                        let name = format!("{icon:?} {side} at {pixels}");
                        let [mesh] = &drawn[..] else {
                            panic!("{name}: {} meshes", drawn.len());
                        };
                        assert!(mesh.is_valid(), "{name}");
                        let bounds = mesh.calc_bounds();
                        // It can be moved by half a pixel.
                        let room = place.expand(0.501 / pixels);
                        assert!(room.contains_rect(bounds), "{name} {bounds:?}");
                        let longest = bounds.size().max_elem() / side;
                        assert!(longest > 0.6, "{name} {longest}");
                        let off = bounds.center() - place.center();
                        assert!(off.length() < 0.13 * side, "{name} {off:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn straight_lines_are_on_whole_pixels() {
        // Lines of one pixel have their middle on that of a pixel, those of two between two.
        for (at, width, off) in [
            (3.5, 1.0, 0.0),
            (3.0, 1.0, 0.5),
            (3.0, 2.0, 0.0),
            (3.5, 2.25, 0.5),
            (-7.5, 1.125, 0.0),
            // The edge of a filled shape.
            (3.0, 0.0, 0.0),
            (3.5, 0.0, 0.5),
        ] {
            assert_eq!(off_pixels(at, width), off, "{at} {width}");
        }
        // The frames of these icons are 20 units wide: 15 pixels at 18 points, and 30 on a screen
        // with twice as many.
        for icon in [Icon::Fullscreen, Icon::Shortcuts] {
            for (pixels, corner) in [(1.0, 10.0), (1.0, 10.3), (2.0, 10.0), (2.0, 10.4)] {
                let place = Rect::from_min_size(Pos2::new(corner, corner), Vec2::splat(18.0));
                let middle = icon.drawing().middle(place, pixels);
                let moved = (middle - place.center()).abs().max_elem() * pixels;
                assert!(moved <= 0.501, "{icon:?} {moved}");
                let left = (middle.x - 7.5) * pixels;
                let width = 18.0 * STROKE / GRID * pixels;
                assert!(off_pixels(left, width) < 0.01, "{icon:?} {pixels} {left}");
            }
        }
    }

    /// The area of the polygon `points`, and that of its triangles.
    fn areas(points: &[Vec2]) -> [f32; 2] {
        let area = |points: &[Vec2]| -> f32 {
            sides(points, true).map(|(a, b)| cross(a, b)).sum::<f32>() / 2.0
        };
        let parts = triangles(points);
        let parts = parts
            .iter()
            .map(|t| area(&t.map(|i| points[i as usize])).abs());
        [area(points).abs(), parts.sum()]
    }

    #[test]
    fn concave_shapes_are_cut_into_triangles_that_cover_them_once() {
        let corner = [
            [0.0, 0.0],
            [6.0, 0.0],
            [6.0, 2.0],
            [2.0, 2.0],
            [2.0, 6.0],
            [0.0, 6.0],
        ];
        let mut corner = corner.map(Vec2::from).to_vec();
        assert_eq!(areas(&corner), [20.0, 20.0]);
        assert_eq!(triangles(&corner).len(), 4);
        corner.reverse();
        assert_eq!(areas(&corner), [20.0, 20.0]);
        assert!(triangles(&corner[..2]).is_empty());
        for icon in [Icon::Play, Icon::Pause, Icon::Previous, Icon::Next] {
            for part in parse(icon.data().0).expect("a path") {
                let [whole, parts] = areas(&part.points);
                assert!((whole - parts).abs() < 0.01, "{icon:?} {whole} {parts}");
            }
        }
    }

    #[test]
    fn a_filled_shape_has_its_soft_edge_half_outside() {
        for path in ["M4 4H20V20H4Z", "M4 4V20H20V4Z"] {
            let square = Drawing::new(path, GRID, true);
            for (more, outside) in [(0.0, 0.5), (0.5, 1.0)] {
                let middle = Pos2::new(40.0, 40.0);
                let drawn = meshes(1.0, |p| {
                    square.paint_around(p, middle, GRID, Color32::WHITE, more);
                });
                let bounds = drawn[0].calc_bounds();
                let half = 8.0 + outside;
                assert!(
                    (bounds.width() / 2.0 - half).abs() < 0.001,
                    "{path} {bounds:?}"
                );
                let solid = drawn[0]
                    .vertices
                    .iter()
                    .filter(|v| v.color == Color32::WHITE);
                let reach = solid.map(|v| (v.pos - middle).abs().max_elem());
                let reach = reach.fold(0.0, f32::max);
                assert!((reach - (half - 1.0)).abs() < 0.001, "{path} {reach}");
            }
        }
    }
}
