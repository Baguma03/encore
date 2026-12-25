//! What the keys do: the presses of a frame, and the action of each, which depends on what is open
//! over the layout. Choices made in the app window end in the same actions.

use egui::{Context, Event, Key, Modifiers, RawInput, ViewportCommand};

use super::settings::Change;
use crate::player::Command;
use crate::ui::pages::Page;
use crate::ui::window::{AppWindow, Choice};

/// What a key press or a choice in the app window does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Fullscreen,
    /// Changes a setting of the display.
    Set(Change),
    TogglePause,
    /// Something that the player is to do.
    Playback(Command),
    /// Sets the player's volume to this many percent.
    Volume(u8),
    /// Plays the song of the queue that has this id.
    PlaySong(u32),
    Quit,
    SeekBack,
    SeekForward,
    Previous,
    Next,
    /// Exports the clip of the Export page.
    Export,
    /// Stops the export that is running.
    CancelExport,
    MarkIn,
    MarkOut,
    OpenLyricsPanel,
    CloseLyricsPanel,
    /// Opens the app window on its last page, or closes it.
    ToggleWindow,
    /// Opens the app window on this page, or switches to it.
    OpenPage(Page),
    CloseWindow,
}

/// A key press: the key and whether Shift was held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    pub key: Key,
    pub shift: bool,
}

#[cfg(test)]
impl Press {
    pub fn key(key: Key) -> Self {
        Self { key, shift: false }
    }

    pub fn shift(key: Key) -> Self {
        Self { key, shift: true }
    }
}

/// What is open over the layout when a key is pressed, and what else its action depends on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Open {
    pub lyrics: bool,
    /// The page that the app window shows, while it is open.
    pub page: Option<Page>,
    /// The lyrics manager's sync view is open; it takes its own keys, Escape included.
    pub syncing: bool,
    /// A text field had the keyboard when the frame began; see [`Keys::typing`].
    pub typing: bool,
    /// The player has a song, which some pages need.
    pub song: bool,
}

impl Open {
    /// The app window or a dialog lies over the layout, which then gets no clicks.
    pub fn covers(&self) -> bool {
        self.page.is_some() || self.lyrics
    }
}

/// Maps a key press to its action.
///
/// - Shift matters only for `y`, `u`, `,` and `.`: Shift+Y opens the lyrics manager, `y` alone
///   toggles the lyrics, Shift+U steps back through the display fonts that `u` cycles forwards, and
///   Shift+, and Shift+. (`<` and `>`) go to the previous and next track while `,` and `.` alone do
///   nothing.
/// - While a text field has the keyboard only F11 acts, so typing never triggers a shortcut; Escape
///   then only leaves the field.
/// - While the lyrics manager is open only closing it and fullscreen work, so keys meant for it
///   never reach playback. It takes ←, → and P (and Alt with them) for its own seeking and
///   play/pause, and in its sync view Escape is left to the view, which goes back to the editor.
/// - While the app window is open Escape closes it, and so does the key of the page it shows. The
///   number keys switch to its pages. Every other key acts as it does without the window, but on
///   the Export page only those of the song and of its marks do: the look of the display is not
///   that of the clip.
/// - The keys of a page that is [blocked](Page::blocked) do nothing.
pub fn key_action(press: Press, open: Open) -> Option<Action> {
    let Press { key, shift } = press;
    if key == Key::F11 {
        return Some(Action::Fullscreen);
    }
    if open.typing {
        return None;
    }
    if open.lyrics {
        return match key {
            Key::Escape if !open.syncing => Some(Action::CloseLyricsPanel),
            Key::Y if shift => Some(Action::CloseLyricsPanel),
            _ => None,
        };
    }
    let page = match key {
        Key::Y if shift => Some(Page::Lyrics),
        Key::E => Some(Page::Export),
        Key::Questionmark => Some(Page::Shortcuts),
        Key::D => Some(Page::About),
        _ => None,
    };
    if page.is_some() && page == open.page {
        return Some(Action::CloseWindow);
    }
    let numbered = open.page.and_then(|_| Page::numbered(key));
    if let Some(page) = page.or(numbered) {
        return page
            .blocked(open.song)
            .is_none()
            .then_some(page_action(page));
    }
    if open.page == Some(Page::Export) && !acts_beside_a_clip(key) {
        return None;
    }
    Some(match key {
        Key::Tab => Action::ToggleWindow,
        Key::Escape if open.page.is_some() => Action::CloseWindow,
        Key::F => Action::Fullscreen,
        Key::C => Action::Set(Change::Cursor),
        Key::Space => Action::TogglePause,
        Key::Escape | Key::Q => Action::Quit,
        Key::L => Action::Set(Change::NextLayout),
        Key::H => Action::Set(Change::PreviousLayout),
        Key::Y => Action::Set(Change::Lyrics),
        Key::T => Action::Set(Change::Clock),
        Key::B => Action::Set(Change::Motion),
        Key::A => Action::Set(Change::ArtistBackground),
        Key::K => Action::Set(Change::Tint),
        Key::S => Action::Set(Change::SkipButtons),
        Key::J => Action::Set(Change::LyricsAlign),
        Key::O => Action::Set(Change::LyricsFlow),
        Key::U if shift => Action::Set(Change::PreviousFont),
        Key::U => Action::Set(Change::NextFont),
        Key::ArrowLeft => Action::SeekBack,
        Key::ArrowRight => Action::SeekForward,
        Key::Comma if shift => Action::Previous,
        Key::Period if shift => Action::Next,
        Key::OpenBracket => Action::MarkIn,
        Key::CloseBracket => Action::MarkOut,
        _ => return None,
    })
}

/// Whether `key` does on the Export page what it does without the window.
fn acts_beside_a_clip(key: Key) -> bool {
    matches!(
        key,
        Key::Tab
            | Key::Escape
            | Key::Space
            | Key::ArrowLeft
            | Key::ArrowRight
            | Key::Comma
            | Key::Period
            | Key::OpenBracket
            | Key::CloseBracket
    )
}

/// What shows `page`: the app window, or the dialog that is there for it.
fn page_action(page: Page) -> Action {
    match page {
        Page::Lyrics => Action::OpenLyricsPanel,
        page => Action::OpenPage(page),
    }
}

/// The action of a choice made in the app window.
pub fn chosen(choice: Choice) -> Action {
    match choice {
        Choice::Page(page) => page_action(page),
        Choice::Fullscreen => Action::Fullscreen,
        Choice::Quit => Action::Quit,
        Choice::Playback(command) => Action::Playback(command),
        Choice::Volume(percent) => Action::Volume(percent),
        Choice::PlaySong(id) => Action::PlaySong(id),
        Choice::Set(change) => Action::Set(change),
        Choice::Export => Action::Export,
        Choice::CancelExport => Action::CancelExport,
        Choice::Close => Action::CloseWindow,
    }
}

/// Opens or closes the app window as `action` says. A dialog that opens takes its place, and it
/// makes room for the display once an export starts.
pub fn steer(window: &mut AppWindow, action: Action) {
    match action {
        Action::ToggleWindow => window.toggle(),
        Action::OpenPage(page) => window.open(page),
        Action::CloseWindow | Action::OpenLyricsPanel | Action::Export => window.close(),
        _ => {}
    }
}

/// What `action` asks of Encore's own window, which is `fullscreen` or not.
pub fn viewport_command(action: Action, fullscreen: bool) -> Option<ViewportCommand> {
    match action {
        Action::Fullscreen => Some(ViewportCommand::Fullscreen(!fullscreen)),
        Action::Quit => Some(ViewportCommand::Close),
        _ => None,
    }
}

/// Reads the keys that have to be read before egui handles a frame's input: egui moves its focus
/// with Tab, and by the time the app runs Escape has taken the focus from a text field.
#[derive(Debug, Default)]
pub struct Keys {
    /// Tab is held. Its repeats are not marked as such yet.
    tab_down: bool,
    typing: bool,
    /// Presses of Tab that no frame has handled.
    tabs: Vec<Press>,
}

impl Keys {
    /// Takes Tab out of `input` and notes whether a text field of `ctx` has the keyboard. Tab
    /// counts as a press unless it is held, comes with Ctrl, Alt or Command, or goes to a text
    /// field.
    pub fn hook(&mut self, ctx: &Context, input: &mut RawInput) {
        self.typing = ctx.text_edit_focused();
        input.events.retain(|event| match event {
            Event::Key {
                key: Key::Tab,
                pressed,
                modifiers,
                ..
            } => {
                let alone = !(modifiers.ctrl || modifiers.alt || modifiers.command);
                if *pressed && !self.tab_down && alone && !self.typing {
                    self.tabs.push(Press {
                        key: Key::Tab,
                        shift: false,
                    });
                }
                self.tab_down = *pressed;
                false
            }
            // The release goes to another window.
            Event::WindowFocused(false) => {
                self.tab_down = false;
                true
            }
            _ => true,
        });
    }

    /// A text field had the keyboard when the frame began. Everything that handles keys goes by
    /// this.
    pub fn typing(&self) -> bool {
        self.typing
    }

    /// The presses of a frame with these `events`, those of Tab included.
    pub fn presses(&mut self, events: &[Event]) -> Vec<Press> {
        let mut all = std::mem::take(&mut self.tabs);
        all.extend(presses(events));
        all
    }
}

/// The key a press stands for. Shift+/ reports as `?` on most systems; this catches the
/// platforms that report the unshifted key instead.
fn pressed_key(key: Key, modifiers: Modifiers) -> Key {
    if key == Key::Slash && modifiers.shift {
        Key::Questionmark
    } else {
        key
    }
}

/// The presses among a frame's `events`. Repeats of a held key are left out. A `<` or `>`
/// typed without a Comma or Period key event in the same frame stands for Shift+, or Shift+.,
/// for keyboard layouts whose `<` and `>` keys egui reports as no key or another one.
fn presses(events: &[Event]) -> Vec<Press> {
    let mut presses: Vec<Press> = events
        .iter()
        .filter_map(|e| match e {
            Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } => Some(Press {
                key: pressed_key(*key, *modifiers),
                shift: modifiers.shift,
            }),
            _ => None,
        })
        .collect();
    // Repeats count here, so holding the key does not repeat the typed character's action.
    let has_key = |wanted: Key| {
        events
            .iter()
            .any(|e| matches!(e, Event::Key { key, pressed: true, .. } if *key == wanted))
    };
    for e in events {
        let key = match e {
            Event::Text(text) if text == "<" => Key::Comma,
            Event::Text(text) if text == ">" => Key::Period,
            _ => continue,
        };
        if !has_key(key) {
            presses.push(Press { key, shift: true });
        }
    }
    presses
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::lyrics_panel;
    use crate::ui::pages::shortcuts::{Input, SHORTCUTS as LISTED};

    /// Nothing is open, and a song is playing.
    const NONE: Open = Open {
        lyrics: false,
        page: None,
        syncing: false,
        typing: false,
        song: true,
    };
    const ABOUT: Open = Open {
        page: Some(Page::About),
        ..NONE
    };
    const SHORTCUTS: Open = Open {
        page: Some(Page::Shortcuts),
        ..NONE
    };
    const HOME: Open = Open {
        page: Some(Page::Home),
        ..NONE
    };
    const DISPLAY: Open = Open {
        page: Some(Page::Display),
        ..NONE
    };
    const EXPORT: Open = Open {
        page: Some(Page::Export),
        ..NONE
    };
    const LYRICS: Open = Open {
        lyrics: true,
        ..NONE
    };

    /// The pages that are not dialogs.
    const OWN_PAGES: [Page; 5] = [
        Page::Home,
        Page::Display,
        Page::Export,
        Page::Shortcuts,
        Page::About,
    ];

    fn act(key: Key, open: Open) -> Option<Action> {
        key_action(Press::key(key), open)
    }

    #[test]
    fn the_lyrics_manager_blocks_app_keys() {
        for key in [
            Key::Space,
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::Q,
            Key::L,
            Key::H,
            Key::Y,
            Key::T,
            Key::B,
            Key::A,
            Key::K,
            Key::S,
            Key::J,
            Key::O,
            Key::U,
            Key::D,
            Key::C,
            Key::F,
            Key::OpenBracket,
            Key::CloseBracket,
        ] {
            assert_eq!(act(key, LYRICS), None, "{key:?}");
            assert!(act(key, NONE).is_some(), "{key:?}");
        }
        for key in [Key::Comma, Key::Period] {
            let press = Press::shift(key);
            assert_eq!(key_action(press, LYRICS), None, "{key:?}");
            assert!(key_action(press, NONE).is_some(), "{key:?}");
        }
    }

    #[test]
    fn arrows_seek_and_shifted_comma_and_period_change_track() {
        assert_eq!(act(Key::ArrowLeft, NONE), Some(Action::SeekBack));
        assert_eq!(act(Key::ArrowRight, NONE), Some(Action::SeekForward));
        assert_eq!(act(Key::ArrowLeft, SHORTCUTS), Some(Action::SeekBack));
        assert_eq!(
            key_action(Press::shift(Key::Comma), NONE),
            Some(Action::Previous)
        );
        assert_eq!(
            key_action(Press::shift(Key::Period), NONE),
            Some(Action::Next)
        );
        assert_eq!(
            key_action(Press::shift(Key::Period), SHORTCUTS),
            Some(Action::Next)
        );
        // Without Shift, , and . do nothing.
        assert_eq!(act(Key::Comma, NONE), None);
        assert_eq!(act(Key::Period, NONE), None);
    }

    #[test]
    fn typed_angle_brackets_stand_for_shifted_comma_and_period() {
        let key = |key, shift, repeat| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: if shift {
                Modifiers::SHIFT
            } else {
                Modifiers::NONE
            },
        };
        let text = |t: &str| Event::Text(t.into());
        // The key event and the text it types make one press.
        assert_eq!(
            presses(&[key(Key::Comma, true, false), text("<")]),
            [Press::shift(Key::Comma)]
        );
        assert_eq!(
            presses(&[key(Key::Period, true, false), text(">")]),
            [Press::shift(Key::Period)]
        );
        // Text alone, for layouts whose < and > keys egui does not report as Comma or Period.
        assert_eq!(presses(&[text("<")]), [Press::shift(Key::Comma)]);
        assert_eq!(presses(&[text(">")]), [Press::shift(Key::Period)]);
        // A held key repeats neither as a key nor as text.
        assert!(presses(&[key(Key::Comma, true, true), text("<")]).is_empty());
        // Other text is no press.
        assert!(presses(&[text(","), text("a")]).is_empty());
        assert_eq!(
            presses(&[key(Key::Slash, true, false), text("?")]),
            [Press::shift(Key::Questionmark)]
        );
    }

    #[test]
    fn escape_and_e_depend_on_the_export_page() {
        assert_eq!(act(Key::Escape, NONE), Some(Action::Quit));
        assert_eq!(act(Key::Escape, EXPORT), Some(Action::CloseWindow));
        let open = Some(Action::OpenPage(Page::Export));
        assert_eq!([act(Key::E, NONE), act(Key::E, HOME)], [open; 2]);
        assert_eq!(act(Key::E, EXPORT), Some(Action::CloseWindow));
        assert_eq!(act(Key::F11, EXPORT), Some(Action::Fullscreen));
        assert_eq!(act(Key::Z, NONE), None);
    }

    #[test]
    fn u_cycles_the_display_font() {
        let shift_u = Press::shift(Key::U);
        assert_eq!(act(Key::U, NONE), Some(Action::Set(Change::NextFont)));
        assert_eq!(
            key_action(shift_u, NONE),
            Some(Action::Set(Change::PreviousFont))
        );
        // It works on the Shortcuts page, like the other display keys.
        assert_eq!(act(Key::U, SHORTCUTS), Some(Action::Set(Change::NextFont)));
        assert_eq!(
            key_action(shift_u, SHORTCUTS),
            Some(Action::Set(Change::PreviousFont))
        );
        // The dialog and the Export page keep it from the layout, and typing never triggers it.
        let typing = Open {
            typing: true,
            ..LYRICS
        };
        let syncing = Open {
            syncing: true,
            ..LYRICS
        };
        for open in [EXPORT, LYRICS, typing, syncing] {
            assert_eq!(act(Key::U, open), None, "{open:?}");
            assert_eq!(key_action(shift_u, open), None, "{open:?}");
        }
    }

    #[test]
    fn shift_y_opens_the_lyrics_manager_and_y_toggles_lyrics() {
        let shift_y = Press::shift(Key::Y);
        assert_eq!(act(Key::Y, NONE), Some(Action::Set(Change::Lyrics)));
        assert_eq!(key_action(shift_y, NONE), Some(Action::OpenLyricsPanel));
        assert_eq!(
            key_action(shift_y, SHORTCUTS),
            Some(Action::OpenLyricsPanel)
        );
        assert_eq!(key_action(shift_y, EXPORT), Some(Action::OpenLyricsPanel));
        assert_eq!(key_action(shift_y, LYRICS), Some(Action::CloseLyricsPanel));
        assert_eq!(act(Key::Y, LYRICS), None);
        // Shift does not matter for the other letters.
        assert_eq!(
            key_action(Press::shift(Key::L), NONE),
            Some(Action::Set(Change::NextLayout))
        );
        assert_eq!(
            key_action(Press::shift(Key::H), NONE),
            Some(Action::Set(Change::PreviousLayout))
        );
    }

    #[test]
    fn lyrics_manager_keys() {
        assert_eq!(act(Key::Escape, LYRICS), Some(Action::CloseLyricsPanel));
        assert_eq!(act(Key::F11, LYRICS), Some(Action::Fullscreen));
        assert_eq!(act(Key::E, LYRICS), None);
        assert_eq!(act(Key::Questionmark, LYRICS), None);
        // Typing in a text field triggers nothing but fullscreen, not even Escape or Shift+Y.
        let typing = Open {
            typing: true,
            ..LYRICS
        };
        for key in [Key::Escape, Key::Space, Key::Q, Key::E, Key::Y] {
            assert_eq!(act(key, typing), None, "{key:?}");
        }
        assert_eq!(act(Key::F11, typing), Some(Action::Fullscreen));
        assert_eq!(key_action(Press::shift(Key::Y), typing), None);
    }

    #[test]
    fn lyrics_manager_takes_its_playback_keys() {
        use lyrics_panel::{playback_key, PlaybackKey};
        let typing = Open {
            typing: true,
            ..LYRICS
        };
        // Neither the app's seeking nor its play / pause act while the panel is open; the
        // panel seeks and plays or pauses instead.
        for key in [Key::ArrowLeft, Key::ArrowRight, Key::P] {
            assert_eq!(act(key, LYRICS), None, "{key:?}");
            assert_eq!(act(key, typing), None, "{key:?}");
            assert!(
                playback_key(key, Modifiers::NONE, false).is_some(),
                "{key:?}"
            );
            assert!(playback_key(key, Modifiers::ALT, true).is_some(), "{key:?}");
            assert_eq!(playback_key(key, Modifiers::NONE, true), None, "{key:?}");
        }
        assert_eq!(
            playback_key(Key::P, Modifiers::NONE, false),
            Some(PlaybackKey::TogglePause)
        );
        assert_eq!(act(Key::Escape, LYRICS), Some(Action::CloseLyricsPanel));
        assert_eq!(act(Key::F11, LYRICS), Some(Action::Fullscreen));
        assert_eq!(
            key_action(Press::shift(Key::Y), LYRICS),
            Some(Action::CloseLyricsPanel)
        );
    }

    #[test]
    fn sync_view_keeps_its_keys() {
        let syncing = Open {
            syncing: true,
            ..LYRICS
        };
        // The view's own keys, Escape included, reach no app action.
        for key in [
            Key::Space,
            Key::Enter,
            Key::Backspace,
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::ArrowUp,
            Key::ArrowDown,
            Key::J,
            Key::K,
            Key::P,
            Key::G,
            Key::Escape,
        ] {
            assert_eq!(act(key, syncing), None, "{key:?}");
            assert!(lyrics_panel::sync_key(key).is_some(), "{key:?}");
        }
        assert_eq!(act(Key::F11, syncing), Some(Action::Fullscreen));
        assert_eq!(
            key_action(Press::shift(Key::Y), syncing),
            Some(Action::CloseLyricsPanel)
        );
        assert_eq!(lyrics_panel::sync_key(Key::Q), None);
    }

    #[test]
    fn question_mark_opens_the_shortcuts_page_and_closes_the_window_on_it() {
        let mut window = AppWindow::default();
        let mut press = |key| {
            let open = Open {
                page: window.page(),
                ..NONE
            };
            steer(&mut window, act(key, open).expect("an action"));
            window.page()
        };
        assert_eq!(press(Key::Questionmark), Some(Page::Shortcuts));
        assert_eq!(press(Key::Questionmark), None);
        // From another page it switches, and back again.
        assert_eq!(press(Key::D), Some(Page::About));
        assert_eq!(press(Key::Questionmark), Some(Page::Shortcuts));
        assert_eq!(press(Key::D), Some(Page::About));
        assert_eq!(press(Key::Num5), Some(Page::Shortcuts));
        assert_eq!(press(Key::Num5), Some(Page::Shortcuts));
        assert_eq!(press(Key::Escape), None);
        // The dialog keeps it to itself.
        assert_eq!(act(Key::Questionmark, LYRICS), None);
    }

    #[test]
    fn tab_reopens_the_page_last_used() {
        let mut window = AppWindow::default();
        let mut press = |key| {
            let open = Open {
                page: window.page(),
                ..NONE
            };
            steer(&mut window, act(key, open).expect("an action"));
            window.page()
        };
        // At first the first one.
        assert_eq!(press(Key::Tab), Some(Page::Home));
        assert_eq!(press(Key::Num5), Some(Page::Shortcuts));
        assert_eq!(press(Key::Tab), None);
        assert_eq!(press(Key::Tab), Some(Page::Shortcuts));
        // However the window closed.
        assert_eq!(press(Key::Escape), None);
        assert_eq!(press(Key::Tab), Some(Page::Shortcuts));
        assert_eq!(press(Key::D), Some(Page::About));
        assert_eq!(press(Key::D), None);
        assert_eq!(press(Key::Tab), Some(Page::About));
        assert_eq!(press(Key::Num2), Some(Page::Display));
        assert_eq!(press(Key::Tab), None);
        assert_eq!(press(Key::Tab), Some(Page::Display));
        assert_eq!(press(Key::Num1), Some(Page::Home));
    }

    #[test]
    fn shift_slash_is_a_question_mark() {
        let shift = Modifiers::SHIFT;
        assert_eq!(pressed_key(Key::Slash, shift), Key::Questionmark);
        assert_eq!(pressed_key(Key::Slash, Modifiers::NONE), Key::Slash);
        assert_eq!(pressed_key(Key::Questionmark, shift), Key::Questionmark);
        assert_eq!(pressed_key(Key::H, shift), Key::H);
    }

    #[test]
    fn the_shortcuts_page_lists_every_key() {
        let inputs: Vec<Input> = LISTED.iter().flat_map(|sc| sc.inputs).copied().collect();
        let states = [NONE, SHORTCUTS, EXPORT, LYRICS, ABOUT];
        for &key in Key::ALL {
            let mapped = states.iter().any(|&open| act(key, open).is_some());
            assert_eq!(mapped, inputs.contains(&Input::Key(key)), "{key:?}");
            // A Shift combination is listed when it does something other than the key alone.
            let shifted = states
                .iter()
                .any(|&open| key_action(Press::shift(key), open) != act(key, open));
            assert_eq!(
                shifted,
                inputs.contains(&Input::Shift(key)),
                "Shift+{key:?}"
            );
        }
    }

    const DIGITS: [Key; 10] = [
        Key::Num0,
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
        Key::Num7,
        Key::Num8,
        Key::Num9,
    ];

    /// Every key that acts without a window, with and without Shift, but `d`, Escape and those of
    /// the pages.
    const ANYWHERE: [(Press, Action); 24] = {
        const fn key(key: Key) -> Press {
            Press { key, shift: false }
        }
        const fn shift(key: Key) -> Press {
            Press { key, shift: true }
        }
        [
            (key(Key::Tab), Action::ToggleWindow),
            (key(Key::F11), Action::Fullscreen),
            (key(Key::Space), Action::TogglePause),
            (shift(Key::Comma), Action::Previous),
            (shift(Key::Period), Action::Next),
            (key(Key::ArrowLeft), Action::SeekBack),
            (key(Key::ArrowRight), Action::SeekForward),
            (key(Key::OpenBracket), Action::MarkIn),
            (key(Key::CloseBracket), Action::MarkOut),
            (key(Key::L), Action::Set(Change::NextLayout)),
            (key(Key::H), Action::Set(Change::PreviousLayout)),
            (key(Key::T), Action::Set(Change::Clock)),
            (key(Key::B), Action::Set(Change::Motion)),
            (key(Key::A), Action::Set(Change::ArtistBackground)),
            (key(Key::K), Action::Set(Change::Tint)),
            (key(Key::S), Action::Set(Change::SkipButtons)),
            (key(Key::J), Action::Set(Change::LyricsAlign)),
            (key(Key::O), Action::Set(Change::LyricsFlow)),
            (key(Key::U), Action::Set(Change::NextFont)),
            (shift(Key::U), Action::Set(Change::PreviousFont)),
            (key(Key::Y), Action::Set(Change::Lyrics)),
            (key(Key::C), Action::Set(Change::Cursor)),
            (key(Key::F), Action::Fullscreen),
            (key(Key::Q), Action::Quit),
        ]
    };

    /// Those of [`ANYWHERE`] that are for the song, its marks and the window.
    fn beside_a_clip() -> Vec<(Press, Action)> {
        let look = |action: &Action| matches!(action, Action::Set(_) | Action::Quit);
        let keys = ANYWHERE.into_iter();
        keys.filter(|(press, action)| !look(action) && press.key != Key::F)
            .collect()
    }

    /// Checks what every key does while `open`: what [`ANYWHERE`] and `own` say, and nothing else.
    fn assert_keys(open: Open, own: &[(Press, Action)]) {
        assert_only(open, &[&ANYWHERE[..], own].concat());
    }

    /// Checks that every key of `table` does what that says while `open`, and no other anything.
    fn assert_only(open: Open, table: &[(Press, Action)]) {
        let table = || table.iter();
        for &(press, action) in table() {
            assert_eq!(key_action(press, open), Some(action), "{press:?}");
        }
        for &key in Key::ALL {
            let listed = |of: Press| table().any(|(press, _)| *press == of);
            if !listed(Press::key(key)) {
                assert_eq!(act(key, open), None, "{key:?}");
                let shifted = Press::shift(key);
                if !listed(shifted) {
                    assert_eq!(key_action(shifted, open), None, "Shift+{key:?}");
                }
            }
        }
    }

    #[test]
    fn keys_with_the_window_closed() {
        let own = [
            (Press::key(Key::Escape), Action::Quit),
            (Press::shift(Key::Y), Action::OpenLyricsPanel),
            (Press::key(Key::E), Action::OpenPage(Page::Export)),
            (
                Press::key(Key::Questionmark),
                Action::OpenPage(Page::Shortcuts),
            ),
            (Press::key(Key::D), Action::OpenPage(Page::About)),
        ];
        assert_keys(NONE, &own);
    }

    #[test]
    fn keys_with_the_window_on_a_page_of_its_own() {
        for (open, page) in [
            (HOME, Page::Home),
            (DISPLAY, Page::Display),
            (EXPORT, Page::Export),
            (SHORTCUTS, Page::Shortcuts),
            (ABOUT, Page::About),
        ] {
            let key = |key, of| {
                let action = if of == page {
                    Action::CloseWindow
                } else {
                    Action::OpenPage(of)
                };
                (Press::key(key), action)
            };
            let own = [
                (Press::key(Key::Escape), Action::CloseWindow),
                (Press::shift(Key::Y), Action::OpenLyricsPanel),
                key(Key::E, Page::Export),
                key(Key::Questionmark, Page::Shortcuts),
                key(Key::D, Page::About),
                (Press::key(Key::Num1), Action::OpenPage(Page::Home)),
                (Press::key(Key::Num2), Action::OpenPage(Page::Display)),
                (Press::key(Key::Num3), Action::OpenLyricsPanel),
                (Press::key(Key::Num4), Action::OpenPage(Page::Export)),
                (Press::key(Key::Num5), Action::OpenPage(Page::Shortcuts)),
                (Press::key(Key::Num6), Action::OpenPage(Page::About)),
            ];
            // This also covers `p` and the numbers without a page.
            if page == Page::Export {
                assert_only(open, &[&beside_a_clip()[..], &own].concat());
            } else {
                assert_keys(open, &own);
            }
        }
    }

    #[test]
    fn only_fullscreen_acts_while_typing() {
        for open in [NONE, HOME, DISPLAY, SHORTCUTS, EXPORT, LYRICS, ABOUT] {
            let typing = Open {
                typing: true,
                ..open
            };
            for &key in Key::ALL {
                for press in [Press::key(key), Press::shift(key)] {
                    let expected = (key == Key::F11).then_some(Action::Fullscreen);
                    assert_eq!(key_action(press, typing), expected, "{press:?} {open:?}");
                }
            }
        }
    }

    #[test]
    fn tab_and_the_numbers_do_nothing_while_a_dialog_is_open() {
        let syncing = Open {
            syncing: true,
            ..LYRICS
        };
        for open in [LYRICS, syncing] {
            for key in DIGITS.into_iter().chain([Key::Tab]) {
                assert_eq!(act(key, open), None, "{key:?} {open:?}");
            }
        }
    }

    #[test]
    fn pages_that_need_a_song_do_nothing_without_one() {
        for open in [NONE, HOME, DISPLAY, EXPORT, ABOUT, SHORTCUTS] {
            let open = Open {
                song: false,
                ..open
            };
            assert_eq!(key_action(Press::shift(Key::Y), open), None);
            assert_eq!(act(Key::Num3, open), None);
            // A clip that is kept can be exported without one.
            assert!(act(Key::E, open).is_some());
            assert!(act(Key::Questionmark, open).is_some());
            assert!(act(Key::D, open).is_some());
            for key in [Key::Num1, Key::Num2, Key::Num4] {
                assert_eq!(act(key, open).is_some(), open.page.is_some(), "{key:?}");
            }
        }
    }

    #[test]
    fn every_listed_key_acts() {
        let states = [NONE, SHORTCUTS, EXPORT, LYRICS, ABOUT];
        for input in LISTED.iter().flat_map(|sc| sc.inputs) {
            let press = match *input {
                Input::Key(key) => Press::key(key),
                Input::Shift(key) => Press::shift(key),
                Input::Click => continue,
            };
            let acts = states.iter().any(|&open| key_action(press, open).is_some());
            assert!(acts, "{press:?}");
        }
    }

    #[test]
    fn a_dialog_takes_the_place_of_the_window() {
        let action = Action::OpenLyricsPanel;
        assert_eq!(chosen(Choice::Page(Page::Lyrics)), action);
        for before in OWN_PAGES {
            let mut window = AppWindow::default();
            window.open(before);
            steer(&mut window, action);
            assert_eq!(window.page(), None);
            // Tab goes back to the page before, not to the dialog.
            steer(&mut window, Action::ToggleWindow);
            assert_eq!(window.page(), Some(before));
        }
    }

    #[test]
    fn the_window_closes_once_an_export_starts_and_stays_when_one_is_cancelled() {
        let mut window = AppWindow::default();
        window.open(Page::Export);
        steer(&mut window, chosen(Choice::CancelExport));
        assert_eq!(window.page(), Some(Page::Export));
        steer(&mut window, chosen(Choice::Export));
        assert_eq!(window.page(), None);
    }

    #[test]
    fn the_window_and_the_dialogs_cover_the_layout() {
        for open in [HOME, DISPLAY, ABOUT, SHORTCUTS, EXPORT, LYRICS] {
            assert!(open.covers(), "{open:?}");
        }
        assert!(!NONE.covers());
    }

    #[test]
    fn choices_open_pages_and_steer_encores_window() {
        let mut window = AppWindow::default();
        for page in OWN_PAGES {
            for _ in 0..2 {
                // Choosing the page that is showing leaves it open.
                steer(&mut window, chosen(Choice::Page(page)));
                assert_eq!(window.page(), Some(page));
            }
            let playback = chosen(Choice::Playback(Command::Next));
            assert_eq!(playback, Action::Playback(Command::Next));
            for action in [
                Action::Fullscreen,
                Action::Set(Change::NextLayout),
                playback,
            ] {
                steer(&mut window, action);
                assert_eq!(window.page(), Some(page), "{action:?}");
            }
            assert_eq!(viewport_command(chosen(Choice::Page(page)), true), None);
        }
        steer(&mut window, chosen(Choice::Close));
        assert_eq!(window.page(), None);

        for fullscreen in [true, false] {
            let asked = |choice| viewport_command(chosen(choice), fullscreen);
            let toggled = ViewportCommand::Fullscreen(!fullscreen);
            assert_eq!(asked(Choice::Fullscreen), Some(toggled));
            assert_eq!(asked(Choice::Quit), Some(ViewportCommand::Close));
            assert_eq!(asked(Choice::Close), None);
        }
    }

    /// An egui context with a text field and a button, the window's state, and the keys between
    /// them as the app has them.
    #[derive(Default)]
    struct Bench {
        ctx: Context,
        keys: Keys,
        window: AppWindow,
        text: String,
    }

    const FIELD: &str = "field";

    impl Bench {
        /// Runs a frame with `events` and returns what its keys do.
        fn frame(&mut self, events: Vec<Event>) -> Vec<Action> {
            let mut input = RawInput {
                events,
                ..Default::default()
            };
            self.keys.hook(&self.ctx, &mut input);
            let mut actions = vec![];
            let mut output = self.ctx.run_ui(input, |ui| {
                for press in ui.input(|i| self.keys.presses(&i.events)) {
                    let open = Open {
                        page: self.window.page(),
                        typing: self.keys.typing(),
                        ..NONE
                    };
                    if let Some(action) = key_action(press, open) {
                        steer(&mut self.window, action);
                        actions.push(action);
                    }
                }
                let field = egui::TextEdit::singleline(&mut self.text);
                ui.add(field.id(egui::Id::unique(FIELD)));
                _ = ui.button("A button");
            });
            output.textures_delta.clear();
            actions
        }

        fn focused(&self) -> Option<egui::Id> {
            self.ctx.memory(|m| m.focused())
        }
    }

    /// Tab going down or up. Before egui has seen an event it never says that it is a repeat.
    fn tab(pressed: bool, modifiers: Modifiers) -> Event {
        Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        }
    }

    const DOWN: fn() -> Event = || tab(true, Modifiers::NONE);
    const UP: fn() -> Event = || tab(false, Modifiers::NONE);

    #[test]
    fn a_held_tab_toggles_the_window_once() {
        let mut b = Bench::default();
        b.frame(vec![]);
        assert_eq!(b.frame(vec![DOWN()]), [Action::ToggleWindow]);
        assert_eq!(b.window.page(), Some(Page::Home));
        for _ in 0..3 {
            assert_eq!(b.frame(vec![DOWN()]), []);
        }
        assert_eq!(b.frame(vec![UP()]), []);
        assert_eq!(b.window.page(), Some(Page::Home));
        // The next press, with its repeats and its release in the same frame.
        let events = vec![DOWN(), DOWN(), UP()];
        assert_eq!(b.frame(events), [Action::ToggleWindow]);
        assert_eq!(b.window.page(), None);
    }

    #[test]
    fn tab_works_again_after_its_release_went_to_another_window() {
        let mut b = Bench::default();
        assert_eq!(b.frame(vec![DOWN()]), [Action::ToggleWindow]);
        assert_eq!(b.frame(vec![Event::WindowFocused(false)]), []);
        assert_eq!(b.frame(vec![Event::WindowFocused(true)]), []);
        assert_eq!(b.frame(vec![DOWN()]), [Action::ToggleWindow]);
        // Getting the focus is no release.
        assert_eq!(b.frame(vec![Event::WindowFocused(true), DOWN()]), []);
    }

    #[test]
    fn tab_with_ctrl_alt_or_command_does_nothing() {
        for modifiers in [Modifiers::CTRL, Modifiers::ALT, Modifiers::COMMAND] {
            let mut b = Bench::default();
            assert_eq!(b.frame(vec![tab(true, modifiers)]), [], "{modifiers:?}");
            // Neither do its repeats once the modifier is let go.
            assert_eq!(b.frame(vec![DOWN()]), [], "{modifiers:?}");
            assert_eq!(b.frame(vec![UP()]), [], "{modifiers:?}");
            assert_eq!(b.frame(vec![DOWN()]), [Action::ToggleWindow]);
        }
        let mut b = Bench::default();
        let shifted = b.frame(vec![tab(true, Modifiers::SHIFT)]);
        assert_eq!(shifted, [Action::ToggleWindow]);
    }

    #[test]
    fn tab_in_a_text_field_does_not_toggle_the_window() {
        let mut b = Bench::default();
        b.frame(vec![]);
        let field = egui::Id::unique(FIELD);
        b.ctx.memory_mut(|m| m.request_focus(field));
        b.frame(vec![]);
        assert_eq!(b.frame(vec![DOWN()]), []);
        assert_eq!(b.frame(vec![UP()]), []);
        // The press is not kept for a later frame either.
        let mut input = RawInput {
            events: vec![DOWN(), UP()],
            ..Default::default()
        };
        b.keys.hook(&b.ctx, &mut input);
        assert_eq!(b.keys.presses(&input.events), []);
        assert_eq!(b.focused(), Some(field));
        assert_eq!(b.text, "");
        // Escape leaves the field and does nothing else; only then do the keys act again.
        let escape = |pressed| Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(b.frame(vec![escape(true), escape(false)]), []);
        assert_eq!(b.focused(), None);
        assert_eq!(b.frame(vec![DOWN()]), [Action::ToggleWindow]);
        assert_eq!(b.frame(vec![escape(true)]), [Action::CloseWindow]);
    }

    #[test]
    fn tab_never_moves_the_focus() {
        let mut b = Bench::default();
        b.frame(vec![]);
        for modifiers in [Modifiers::NONE, Modifiers::SHIFT, Modifiers::CTRL] {
            for _ in 0..3 {
                b.frame(vec![tab(true, modifiers)]);
                b.frame(vec![tab(false, modifiers)]);
                b.frame(vec![]);
                assert_eq!(b.focused(), None, "{modifiers:?}");
            }
        }
    }
}
