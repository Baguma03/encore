//! The lyrics manager: searches LRCLIB and KuGou, imports lyrics files, edits and saves a
//! song's manual lyrics, times them line by line, adjusts the timing of the lyrics it shows,
//! and takes the performers of a song's lines from pasted lyrics.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::emath::GuiRounding;
use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat, TextWrapping};
use egui::text_edit::TextEditState;
use egui::{
    Align, Align2, Color32, Event, FontId, Frame, Galley, Id, Key, LayerId, Modal, Modifiers,
    Order, Painter, Pos2, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui,
    Vec2,
};
use encore::file_drop;
use encore::lyrics::lrc::{format_timestamp, parse_lrc};
use encore::lyrics::search::{
    Candidate, LyricsSearcher, SearchOutcome, SearchRequest, SearchState,
};
use encore::lyrics::sync_edit::{insert_stamp, tap_time, Clock, SyncDoc, SyncSession};
use encore::lyrics::{
    read_lyrics_file, Adjustments, Lyrics, LyricsInfo, LyricsProvider, LyricsState, Origin,
    SaveError, Singers, SongKey,
};
use encore::portal::{FilePicker, PickResult};

use super::kit::{
    self, body_font, button, card, card_inset, chip, control_font, heading, hit, hit_at, mono_font,
    muted, settings, small_font, switch_row, title_font, Emphasis, Icon, Material, Setting,
    ACTION_HEIGHT, CARD_RADIUS, CONTROL_HEIGHT, CONTROL_RADIUS, GAP_L, GAP_M, GAP_S, WINDOW_RADIUS,
};
use super::panel_theme::PanelTheme;
use super::scheme::Ink;
use super::shortcuts::paint_key_cap;
use super::toasts::Toast;
use super::widgets::{ease, lerp, paint_seek_bar, seek_input};
use super::{fmt_time, font_bold, with_alpha};
use crate::player::{Command, SongInfo};

/// File types offered by the file dialog and accepted when dropped on the window.
const EXTENSIONS: [&str; 2] = ["lrc", "txt"];
const PATTERNS: [&str; 2] = ["*.lrc", "*.txt"];

const PANEL_WIDTH: f32 = 1040.0;
const MIN_WIDTH: f32 = 300.0;
/// Least room between the panel's contents and both sides of the window together.
const WINDOW_ROOM: f32 = 80.0;
/// Width of the timing view, which moves to the side so the lyrics behind it stay visible.
const TIMING_WIDTH: f32 = 500.0;
/// Width of the sync view, which docks like the timing view.
const SYNC_WIDTH: f32 = 600.0;
/// Panels narrower than this stack the two columns.
const TWO_COLUMNS: f32 = 760.0;
/// Share of the width taken by the results column.
const RESULTS_SHARE: f32 = 0.47;
/// Gap between the docked timing view and the window edge.
const DOCK_EDGE: f32 = 48.0;
const DOCK_TIME: f32 = 0.25;
/// Opacity of the scrim over the layout, and over it while the timing view is docked.
const BACKDROP: f32 = 130.0 / 255.0;
const TIMING_BACKDROP: f32 = 30.0 / 255.0;
/// Height of the column area: this share of the window, within the limits below.
const BODY_SHARE: f32 = 0.6;
const MIN_BODY: f32 = 240.0;
const MAX_BODY: f32 = 600.0;
/// Share of that height for the results and for the editor when the columns are stacked.
const STACKED_SHARE: f32 = 0.45;
/// Least heights of the results card, of the list in it and of the editor's text box.
const MIN_RESULTS: f32 = 120.0;
const MIN_RESULTS_LIST: f32 = 80.0;
const MIN_EDITOR: f32 = 120.0;
/// Room at both sides together of the message in an empty results list, and its spinner.
const MESSAGE_ROOM: f32 = 64.0;
const SPINNER: f32 = 32.0;
/// Lyric lines previewed on a result card.
const PREVIEW_LINES: usize = 2;
/// Gap below each line of text in a card.
const LINE_GAP: f32 = 3.0;
/// Height of the badge that names a result's source.
const BADGE_HEIGHT: f32 = 20.0;

/// Offset nudges, in milliseconds, with their labels.
const OFFSET_STEPS: [(i64, &str); 4] = [
    (-500, "−0.5 s"),
    (-100, "−0.1 s"),
    (100, "+0.1 s"),
    (500, "+0.5 s"),
];
/// Largest offset the nudges reach either way.
const MAX_OFFSET_MS: i64 = 60_000;

/// How far ← and → seek in the sync view.
const SEEK_STEP: Duration = Duration::from_secs(3);
/// How far ← and → and the transport's buttons seek in the other views.
const TRANSPORT_STEP: Duration = Duration::from_secs(5);
/// Seeks stop this far before the end of the song: reaching the end finishes it, the player
/// moves on to the next song and the panel follows, clearing the editor.
const END_GUARD: Duration = Duration::from_secs(1);
/// A seek shows its target until the player reports a position this close to it, or for at
/// most `SEEK_HOLD`.
const SEEK_SETTLE: Duration = Duration::from_millis(400);
const SEEK_HOLD: Duration = Duration::from_secs(1);
/// Thickness of the transport's seek bar, which thickens on hover.
const TRANSPORT_TRACK: f32 = 4.0;
/// Room around the seek bar that takes clicks.
const TRANSPORT_REACH: Vec2 = Vec2::new(6.0, 16.0);
const MIN_TRANSPORT_BAR: f32 = 40.0;
/// Side of the icon on the play button, for the button's radius.
const PLAY_ICON: f32 = 1.05;
/// Clicking a line's time plays from this long before the line, to hear the lead-in.
const LEAD_IN: Duration = Duration::from_secs(1);
/// Step of a line's ± nudges, in milliseconds.
const LINE_NUDGE_MS: i64 = 100;
const SYNC_ROW: f32 = 38.0;
const SYNC_ROW_GAP: f32 = 2.0;
/// Width of a sync row's time column.
const TIME_COLUMN: f32 = 96.0;
/// Size of the playback position above the sync view's list.
const READOUT: f32 = 34.0;
/// The timing view's three lyric lines: their box, the middle of the first, the step to the
/// next and the place of their text.
const LIVE_HEIGHT: f32 = 112.0;
const LIVE_FIRST: f32 = 22.0;
const LIVE_STEP: f32 = 34.0;
const LIVE_TEXT: f32 = 64.0;
/// Width of the timing view's offset.
const OFFSET_WIDTH: f32 = 86.0;
/// Room above and below the sync view's list for its other parts.
const SYNC_CHROME: f32 = 432.0;
const MIN_SYNC_LIST: f32 = 160.0;
const MAX_SYNC_LIST: f32 = 640.0;
/// Gap between the sync view's two rows of key caps.
const SYNC_HINT_GAP: f32 = 4.0;
/// Height of a row of key caps, and the gap after each cap.
const HINT_HEIGHT: f32 = 24.0;
const HINT_CAP_GAP: f32 = 4.0;
/// Shown in place of a line's time while it has none.
const NO_TIME: &str = "--:--.--";

const SAVED_TOAST: Duration = Duration::from_secs(4);
const NOTICE_TOAST: Duration = Duration::from_secs(3);

/// How long the clipboard has to answer a request for the performers, in seconds.
const PASTE_WAIT: f64 = 2.0;
const NO_CLIPBOARD_TEXT: &str = "There is no text on the clipboard";

// ---------------------------------------------------------------------------------------------
// State

/// What the editor was filled from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// The lyrics the display shows.
    Current,
    /// A search result, by index into the latest outcome.
    Result(usize),
    /// The imported lyrics file.
    File,
    /// A search result of an earlier search.
    Kept,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub entry: Entry,
    /// Where the editor's text came from, shown above the editor.
    pub label: String,
}

/// A lyrics file picked in the dialog or dropped on the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Imported {
    pub name: String,
    pub text: String,
}

/// Everything the panel shows that does not come from the lyrics provider, kept apart from
/// drawing so its rules can be tested.
pub struct Draft {
    song: SongInfo,
    key: SongKey,
    query: String,
    /// The running search started from this panel.
    token: Option<u64>,
    outcome: Option<Arc<SearchOutcome>>,
    file: Option<Imported>,
    selection: Option<Selection>,
    editor: String,
    /// The editor's text as selected, for telling edits apart and resetting them.
    original: String,
    timing: bool,
    /// The sync view's pass over the editor's text, while the view is open.
    sync: Option<SyncState>,
    confirm_delete: bool,
    /// The request for the clipboard's text that is still open.
    paste: Option<PasteRequest>,
    error: Option<String>,
}

/// A request for the clipboard's text, to read a song's performers from.
struct PasteRequest {
    /// The song it was made for.
    key: SongKey,
    /// egui's input time when it was made.
    at: f64,
}

/// The sync view's state.
pub struct SyncState {
    pub session: SyncSession,
    /// Scroll the next line to stamp into view on the next frame.
    scroll: bool,
}

impl Draft {
    pub fn new(song: SongInfo) -> Self {
        Self {
            key: song.lyrics_key(),
            song,
            query: String::new(),
            token: None,
            outcome: None,
            file: None,
            selection: None,
            editor: String::new(),
            original: String::new(),
            timing: false,
            sync: None,
            confirm_delete: false,
            paste: None,
            error: None,
        }
    }

    /// Switches to `song` when it is another song: clears the search, the import, the editor
    /// and an open request for the clipboard and returns true. The view (search or timing) stays.
    pub fn follow(&mut self, song: &SongInfo) -> bool {
        let key = song.lyrics_key();
        if key == self.key {
            return false;
        }
        *self = Self {
            timing: self.timing,
            ..Self::new(song.clone())
        };
        true
    }

    /// "Artist - Title" of the song, the search field's hint and what the fill button enters.
    pub fn song_query(&self) -> String {
        [self.song.artist.trim(), self.song.title.trim()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" - ")
    }

    /// The search for the field's text, or for the song's own title and artist when it is
    /// blank.
    pub fn request(&self) -> SearchRequest {
        let mut req = SearchRequest::from_key(&self.key);
        let query = self.query.trim();
        if !query.is_empty() {
            req.query = Some(query.to_owned());
        }
        req
    }

    /// Records a started search. A result selected from the previous outcome keeps its text.
    pub fn searching(&mut self, token: u64) {
        self.token = Some(token);
        self.outcome = None;
        if let Some(sel) = &mut self.selection {
            if matches!(sel.entry, Entry::Result(_)) {
                sel.entry = Entry::Kept;
            }
        }
    }

    pub fn is_searching(&self) -> bool {
        self.token.is_some()
    }

    /// Takes the outcome of this panel's search from the searcher's state.
    pub fn poll_search(&mut self, state: &SearchState) {
        match state {
            SearchState::Done(token, outcome) if self.token == Some(*token) => {
                self.outcome = Some(Arc::clone(outcome));
                self.token = None;
            }
            // Another panel's search, or a cancel: this one is no longer running.
            SearchState::Idle if self.token.is_some() => self.token = None,
            _ => {}
        }
    }

    /// Fills the editor from `entry`.
    pub fn select(&mut self, entry: Entry, label: String, text: &str) {
        self.selection = Some(Selection { entry, label });
        self.editor = text.to_owned();
        self.original = text.to_owned();
        self.confirm_delete = false;
        self.error = None;
    }

    pub fn select_result(&mut self, index: usize) {
        let Some(c) = self.outcome.as_ref().and_then(|o| o.candidates.get(index)) else {
            return;
        };
        let label = result_label(c);
        let text = c.text.clone();
        self.select(Entry::Result(index), label, &text);
    }

    pub fn import(&mut self, name: String, text: String) {
        let label = format!("File: {name}");
        self.select(Entry::File, label, &text);
        self.file = Some(Imported { name, text });
        self.timing = false;
        self.sync = None;
    }

    pub fn select_file(&mut self) {
        if let Some(file) = self.file.clone() {
            self.select(Entry::File, format!("File: {}", file.name), &file.text);
        }
    }

    /// Follows the shown lyrics' text into the editor while it shows them unedited, and
    /// selects them when nothing else is selected.
    pub fn refresh_current(&mut self, text: Option<&str>) {
        let showing_current = self
            .selection
            .as_ref()
            .is_some_and(|s| s.entry == Entry::Current);
        match text {
            Some(text) if self.selection.is_none() && self.editor.is_empty() => {
                self.select(Entry::Current, "Current lyrics".into(), text);
            }
            Some(text) if showing_current && !self.edited() && self.original != text => {
                self.editor = text.to_owned();
                self.original = text.to_owned();
            }
            None if showing_current && !self.edited() => {
                self.selection = None;
                self.editor.clear();
                self.original.clear();
            }
            _ => {}
        }
    }

    pub fn edited(&self) -> bool {
        self.editor != self.original
    }

    pub fn reset_editor(&mut self) {
        self.editor = self.original.clone();
    }

    /// Something other than the unchanged current lyrics is in the editor, and it holds at
    /// least one lyric line.
    pub fn can_save(&self) -> bool {
        let Some(sel) = &self.selection else {
            return false;
        };
        (sel.entry != Entry::Current || self.edited()) && !parse_lrc(&self.editor).is_empty()
    }

    fn is_selected(&self, entry: Entry) -> bool {
        self.selection.as_ref().is_some_and(|s| s.entry == entry)
    }

    /// The editor holds lyric lines to time.
    pub fn can_sync(&self) -> bool {
        !parse_lrc(&self.editor).is_empty()
    }

    /// Opens the sync view on the editor's text.
    pub fn start_sync(&mut self) {
        if self.can_sync() {
            self.sync = Some(SyncState {
                session: SyncSession::new(SyncDoc::parse(&self.editor)),
                scroll: true,
            });
            self.timing = false;
            self.confirm_delete = false;
        }
    }

    /// Closes the sync view, writing its lines back into the editor as LRC.
    pub fn apply_sync(&mut self) {
        if let Some(sync) = self.sync.take() {
            self.editor = sync.session.doc.to_text(self.song.duration);
        }
    }

    /// Closes the sync view and leaves the editor as it was.
    pub fn cancel_sync(&mut self) {
        self.sync = None;
    }

    pub fn is_syncing(&self) -> bool {
        self.sync.is_some()
    }

    /// Opens a request for the clipboard's text at the input time `now`. False while one is
    /// open already, whose answer is still to come.
    pub fn request_paste(&mut self, now: f64) -> bool {
        if self.paste.is_some() {
            return false;
        }
        self.paste = Some(PasteRequest {
            key: self.key.clone(),
            at: now,
        });
        true
    }

    /// Takes the answer to the open request out of a frame's `events`: the first pasted text,
    /// with the song it was asked for. Every other paste stays in the events for the text
    /// fields. A request without an answer ends after [`PASTE_WAIT`] with an error.
    pub fn take_paste(&mut self, events: &mut Vec<Event>, now: f64) -> Option<(SongKey, String)> {
        if now - self.paste.as_ref()?.at >= PASTE_WAIT {
            self.paste = None;
            self.error = Some(NO_CLIPBOARD_TEXT.into());
            return None;
        }
        let index = events.iter().position(|e| matches!(e, Event::Paste(_)))?;
        let Event::Paste(text) = events.remove(index) else {
            return None;
        };
        self.paste.take().map(|request| (request.key, text))
    }

    /// Time left at `now` for the open request's answer.
    pub fn paste_wait(&self, now: f64) -> Option<Duration> {
        let left = self.paste.as_ref()?.at + PASTE_WAIT - now;
        Some(Duration::from_secs_f64(left.max(0.0)))
    }
}

/// What a key does in the sync view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncKey {
    Stamp,
    Back,
    SeekBack,
    SeekForward,
    TogglePause,
    Gap,
    Cancel,
    LineDown,
    LineUp,
}

impl SyncKey {
    /// Whether holding the key acts again on each repeat.
    fn repeats(self) -> bool {
        matches!(self, Self::LineDown | Self::LineUp)
    }
}

/// The sync view's keys. They act without Ctrl, Alt or the command key.
pub fn sync_key(key: Key) -> Option<SyncKey> {
    Some(match key {
        Key::Space | Key::Enter => SyncKey::Stamp,
        Key::Backspace => SyncKey::Back,
        Key::ArrowLeft => SyncKey::SeekBack,
        Key::ArrowRight => SyncKey::SeekForward,
        Key::P => SyncKey::TogglePause,
        Key::G => SyncKey::Gap,
        Key::Escape => SyncKey::Cancel,
        Key::J | Key::ArrowDown => SyncKey::LineDown,
        Key::K | Key::ArrowUp => SyncKey::LineUp,
        _ => return None,
    })
}

/// Takes the sync view's keys out of `events` and returns what the presses among them do.
/// Repeats of a held key count only for the keys that [repeat](SyncKey::repeats).
fn take_sync_keys(events: &mut Vec<Event>) -> Vec<SyncKey> {
    let mut keys = Vec::new();
    events.retain(|e| match e {
        Event::Key {
            key,
            pressed,
            repeat,
            modifiers,
            ..
        } if !(modifiers.ctrl || modifiers.alt || modifiers.command) => {
            let Some(action) = sync_key(*key) else {
                return true;
            };
            if *pressed && (!*repeat || action.repeats()) {
                keys.push(action);
            }
            false
        }
        _ => true,
    });
    keys
}

/// What a playback key does outside the sync view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackKey {
    SeekBack,
    SeekForward,
    TogglePause,
}

/// The playback keys of the editor and timing views: ←, → and P on their own while no text
/// field has the keyboard (`typing`), and with Alt at any time, which leaves the keys to the
/// text field's cursor and typing.
pub fn playback_key(key: Key, modifiers: Modifiers, typing: bool) -> Option<PlaybackKey> {
    if modifiers.ctrl || modifiers.command || modifiers.shift || (typing && !modifiers.alt) {
        return None;
    }
    Some(match key {
        Key::ArrowLeft => PlaybackKey::SeekBack,
        Key::ArrowRight => PlaybackKey::SeekForward,
        Key::P => PlaybackKey::TogglePause,
        _ => return None,
    })
}

/// `to` kept within the song: from its start to `END_GUARD` before its end.
pub fn clamp_seek(to: Duration, duration: Option<Duration>) -> Duration {
    match duration {
        Some(d) => to.min(d.saturating_sub(END_GUARD)),
        None => to,
    }
}

/// The position a `step` back or forward from `elapsed` seeks to, within the song. A step
/// forward never goes back, even within `END_GUARD` of the end.
pub fn seek_target(
    elapsed: Duration,
    step: Duration,
    forward: bool,
    duration: Option<Duration>,
) -> Duration {
    if forward {
        clamp_seek(elapsed + step, duration).max(elapsed)
    } else {
        elapsed.saturating_sub(step)
    }
}

/// The position to show while a seek to `to`, asked for `since` ago, is on its way to the
/// player, or None once the player reports `elapsed` near it or the seek is too old to wait for.
pub fn pending_position(
    elapsed: Duration,
    playing: bool,
    to: Duration,
    since: Duration,
) -> Option<Duration> {
    let expected = if playing { to + since } else { to };
    (since < SEEK_HOLD && elapsed.abs_diff(expected) >= SEEK_SETTLE).then_some(expected)
}

/// A playback position as `m:ss.xx`, the transport's elapsed time.
pub fn fmt_clock(position: Duration) -> String {
    let cs = (position.as_millis() + 5) / 10;
    format!("{}:{:02}.{:02}", cs / 6000, cs / 100 % 60, cs % 100)
}

/// A playback position as a stamp would read: `mm:ss.xx`.
pub fn fmt_position(position: Duration) -> String {
    let cs = (position.as_millis() + 5) / 10;
    format_timestamp(Duration::from_millis(cs as u64 * 10))
}

// ---------------------------------------------------------------------------------------------
// Labels

/// "Synced (Cache (LRCLIB))", "Plain (Manual)".
pub fn lyrics_label(synced: bool, origin: Origin) -> String {
    let kind = if synced { "Synced" } else { "Plain" };
    format!("{kind} ({origin})")
}

/// Heading of the current lyrics card.
pub fn current_label(state: &LyricsState, info: Option<&LyricsInfo>) -> String {
    match (state, info) {
        (LyricsState::Loading, _) => "Looking up lyrics…".into(),
        (LyricsState::NotFound, _) | (LyricsState::Found(_), None) => "No lyrics".into(),
        (LyricsState::Found(_), Some(info)) => lyrics_label(info.synced, info.origin),
    }
}

/// "LRCLIB · Synced · Title", the editor's source label for a search result.
pub fn result_label(c: &Candidate) -> String {
    let kind = if c.synced() { "Synced" } else { "Plain" };
    format!("{} · {kind} · {}", c.provider, c.title.trim())
}

/// A timing offset: "0.0 s", "+0.3 s", "−1.25 s".
pub fn fmt_offset(ms: i64) -> String {
    let sign = match ms.signum() {
        1 => "+",
        -1 => "−",
        _ => "",
    };
    let abs = ms.unsigned_abs();
    let secs = abs as f64 / 1000.0;
    let digits = if abs.is_multiple_of(100) {
        1
    } else if abs.is_multiple_of(10) {
        2
    } else {
        3
    };
    format!("{sign}{secs:.digits$} s")
}

/// A result's length with how far it is from the song's: "3:23", "3:25 · +2 s",
/// "3:21 · −2 s". None without the result's length.
pub fn fmt_length(result: Option<Duration>, song: Option<Duration>) -> Option<String> {
    let result = result?;
    let mut text = fmt_time(result);
    if let Some(song) = song {
        let diff = result.as_secs_f64() - song.as_secs_f64();
        let secs = diff.abs().round() as u64;
        if secs >= 1 {
            let sign = if diff > 0.0 { "+" } else { "−" };
            text.push_str(&format!(" · {sign}{secs} s"));
        }
    }
    Some(text)
}

/// How sure a result is the song.
pub fn match_label(c: &Candidate) -> &'static str {
    if c.is_sure_match() {
        "Sure match"
    } else if c.is_good_match() {
        "Good match"
    } else {
        "Weak match"
    }
}

/// Why stretching is unavailable for the shown lyrics, or None when it is available.
pub fn stretch_blocker(
    info: Option<&LyricsInfo>,
    duration: Option<Duration>,
) -> Option<&'static str> {
    let Some(info) = info else {
        return Some("No lyrics to stretch");
    };
    if info.can_stretch {
        None
    } else if !info.synced {
        Some("Only synced lyrics can be stretched")
    } else if info.length.is_none() {
        Some("The lyrics have no [length:] tag")
    } else if duration.is_none_or(|d| d.is_zero()) {
        Some("The song's length is unknown")
    } else {
        Some("The [length:] tag is too far from the song's length")
    }
}

/// The new offset after a nudge of `step` milliseconds, within ±[`MAX_OFFSET_MS`].
pub fn nudged(offset_ms: i64, step: i64) -> i64 {
    (offset_ms + step).clamp(-MAX_OFFSET_MS, MAX_OFFSET_MS)
}

/// "Synced · 42 lines", "Plain · 12 lines", or None when the text holds no lyric line.
pub fn editor_summary(text: &str) -> Option<String> {
    let lyrics = parse_lrc(text);
    let (kind, count) = match &lyrics {
        Lyrics::Synced(lines) => (
            "Synced",
            lines.iter().filter(|l| !l.text.is_empty()).count(),
        ),
        Lyrics::Plain(lines) => ("Plain", lines.iter().filter(|l| !l.is_empty()).count()),
    };
    (!lyrics.is_empty()).then(|| {
        let s = if count == 1 { "" } else { "s" };
        format!("{kind} · {count} line{s}")
    })
}

/// The first `n` lines with words, without timestamps.
fn preview_lines(lyrics: &Lyrics, n: usize) -> Vec<String> {
    let texts: Box<dyn Iterator<Item = &str>> = match lyrics {
        Lyrics::Synced(lines) => Box::new(lines.iter().map(|l| l.text.as_str())),
        Lyrics::Plain(lines) => Box::new(lines.iter().map(String::as_str)),
    };
    texts
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .take(n)
        .map(str::to_owned)
        .collect()
}

/// Who sings the shown lyrics, for synced lyrics only: the others have no times to show a
/// performer at.
fn performers_label(state: &LyricsState, singers: Option<&Singers>) -> Option<String> {
    let LyricsState::Found(lyrics) = state else {
        return None;
    };
    if !matches!(**lyrics, Lyrics::Synced(_)) {
        return None;
    }
    Some(singers.map_or_else(
        || "Signed by the song's artist".into(),
        |s| format!("Performers: {}", s.names().join(", ")),
    ))
}

/// "7 sections · Ana, Bo", the detail of the toast for saved performers.
fn performers_summary(singers: &Singers) -> String {
    let n = singers.sections();
    let s = if n == 1 { "" } else { "s" };
    format!("{n} section{s} · {}", singers.names().join(", "))
}

/// Why pasted performers were not saved, for the panel's error line.
fn performers_error(e: &SaveError) -> String {
    match e {
        SaveError::Io(e) => format!("Couldn't save the performers: {e}"),
        SaveError::Paste(_) | SaveError::NoLyrics => e.to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// Panel

/// What the app passes in each frame.
pub struct Env<'a> {
    pub provider: &'a LyricsProvider,
    /// Playback position, when the panel's song is the one playing.
    pub elapsed: Option<Duration>,
    /// Dock the timing view at the right edge instead of the left, away from the lyrics.
    pub dock_right: bool,
    /// The lyrics are shown on the display.
    pub lyrics_visible: bool,
    /// The song is playing rather than paused.
    pub playing: bool,
    /// A text field had the keyboard when the frame began.
    pub typing: bool,
}

/// What the panel asks of the app after a frame.
#[derive(Default)]
pub struct Output {
    pub close: bool,
    pub toasts: Vec<Toast>,
    /// Playback commands from the transport, the playback keys and the sync view.
    pub commands: Vec<Command>,
}

/// Lyrics of the panel's song as the provider has them this frame.
struct Shown {
    state: LyricsState,
    info: Option<Arc<LyricsInfo>>,
    has_override: bool,
    adjustments: Adjustments,
}

pub struct LyricsPanel {
    draft: Draft,
    searcher: LyricsSearcher,
    picker: Option<FilePicker>,
    online: bool,
    repaint: Arc<dyn Fn() + Send + Sync>,
    /// Colours of the frame being drawn.
    theme: PanelTheme,
    /// The sync view's stamped lines at their song positions, for the layout behind the panel.
    preview: Option<Arc<Lyrics>>,
    /// The latest seek the panel asked for and when, until the player reports it.
    seek: Option<(Duration, Instant)>,
}

impl LyricsPanel {
    /// `online` offers the search; `repaint` is called from background threads when a search
    /// or file pick finishes.
    pub fn new(song: SongInfo, online: bool, repaint: Arc<dyn Fn() + Send + Sync>) -> Self {
        let on_ready = Arc::clone(&repaint);
        Self {
            draft: Draft::new(song),
            searcher: LyricsSearcher::new(Box::new(move || on_ready())),
            picker: None,
            online,
            repaint,
            theme: PanelTheme::default(),
            preview: None,
            seek: None,
        }
    }

    pub fn song(&self) -> &SongInfo {
        &self.draft.song
    }

    /// The sync view is open; its keys belong to the panel.
    pub fn is_syncing(&self) -> bool {
        self.draft.is_syncing()
    }

    /// While the sync view has stamped lines: those lines as the display would show them once
    /// saved, to show in place of the song's lyrics. Not saved anywhere.
    pub fn preview(&self) -> Option<Arc<Lyrics>> {
        self.preview.clone()
    }

    /// Follows a song change: the panel stays open for the new song with its search cleared.
    pub fn follow(&mut self, song: &SongInfo) {
        if self.draft.follow(song) {
            self.searcher.cancel();
        }
    }

    /// Draws the panel in the colours of `theme`, on a base made of `material`.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        theme: &PanelTheme,
        material: &Material<'_>,
        env: &Env<'_>,
    ) -> Output {
        self.theme = *theme;
        let mut out = Output::default();
        self.poll(ctx);
        self.poll_paste(ctx, env, &mut out);
        let key = self.draft.key.clone();
        let shown = Shown {
            state: env.provider.get(&key),
            info: env.provider.info(&key),
            has_override: env.provider.has_override(&key),
            adjustments: env.provider.adjustments(&key),
        };
        self.draft
            .refresh_current(shown.info.as_ref().map(|i| &*i.text));
        // The keys and the views work from the position a seek asked for until the player
        // reports it, so steps chain and the readouts move at once.
        let live = Env {
            elapsed: self.position(env),
            ..*env
        };
        self.sync_keys(ctx, &live, &shown, &mut out);
        self.playback_keys(ctx, &live, &mut out);
        self.note_seeks(&out.commands);
        let live = Env {
            elapsed: self.position(env),
            ..*env
        };
        let sent = out.commands.len();
        theme.scope(ctx, || {
            self.show_modal(ctx, material, &live, &shown, &mut out);
        });
        self.note_seeks(&out.commands[sent..]);
        self.update_preview(&shown);
        // A request that nothing answers ends without any input to draw a frame for.
        if let Some(wait) = self.draft.paste_wait(ctx.input(|i| i.time)) {
            ctx.request_repaint_after(wait);
        }
        out
    }

    /// Saves the performers from the text the clipboard answered with. Runs before the views,
    /// so that no text field sees that text.
    fn poll_paste(&mut self, ctx: &egui::Context, env: &Env<'_>, out: &mut Output) {
        let answer = ctx.input_mut(|i| self.draft.take_paste(&mut i.events, i.time));
        let Some((key, text)) = answer else {
            return;
        };
        match env.provider.save_singers(&key, &text) {
            Ok(singers) => {
                self.draft.error = None;
                out.toasts.push(
                    Toast::new("Performers saved", SAVED_TOAST)
                        .detail(performers_summary(&singers)),
                );
            }
            Err(e) => self.draft.error = Some(performers_error(&e)),
        }
    }

    /// The playback position to show: the latest seek's target while it is on its way to the
    /// player, else the player's.
    fn position(&mut self, env: &Env<'_>) -> Option<Duration> {
        let elapsed = env.elapsed?;
        let pending = self
            .seek
            .and_then(|(to, at)| pending_position(elapsed, env.playing, to, at.elapsed()));
        if pending.is_none() {
            self.seek = None;
        }
        Some(pending.unwrap_or(elapsed))
    }

    fn note_seeks(&mut self, commands: &[Command]) {
        let last = commands.iter().rev().find_map(|c| match c {
            Command::SeekTo(to) => Some(*to),
            _ => None,
        });
        if let Some(to) = last {
            self.seek = Some((to, Instant::now()));
        }
    }

    /// Takes the playback keys of the editor and timing views out of this frame's input, so
    /// neither the text fields nor the app see them, and acts on them. Alt+P also takes the
    /// character it types.
    fn playback_keys(&mut self, ctx: &egui::Context, env: &Env<'_>, out: &mut Output) {
        if self.draft.is_syncing() {
            return;
        }
        let keys: Vec<PlaybackKey> = ctx.input_mut(|i| {
            let mut keys = Vec::new();
            let mut alt_text = false;
            i.events.retain(|e| match e {
                Event::Key {
                    key,
                    pressed,
                    repeat,
                    modifiers,
                    ..
                } => {
                    let Some(action) = playback_key(*key, *modifiers, env.typing) else {
                        return true;
                    };
                    if *pressed {
                        alt_text = modifiers.alt;
                        if !*repeat {
                            keys.push(action);
                        }
                    }
                    false
                }
                Event::Text(_) if alt_text => {
                    alt_text = false;
                    false
                }
                _ => true,
            });
            keys
        });
        for key in keys {
            self.playback(key, env, TRANSPORT_STEP, out);
        }
    }

    /// Seeks `step` back or forward, or plays or pauses, while the panel's song is playing.
    fn playback(&self, key: PlaybackKey, env: &Env<'_>, step: Duration, out: &mut Output) {
        let Some(elapsed) = env.elapsed else {
            return;
        };
        out.commands.push(match key {
            PlaybackKey::SeekBack | PlaybackKey::SeekForward => Command::SeekTo(seek_target(
                elapsed,
                step,
                key == PlaybackKey::SeekForward,
                self.draft.song.duration,
            )),
            PlaybackKey::TogglePause => Command::TogglePause,
        });
    }

    /// The clock of the sync view's document for this song.
    fn sync_clock(&self, shown: &Shown) -> Option<Clock> {
        let sync = self.draft.sync.as_ref()?;
        Some(
            sync.session
                .doc
                .clock(shown.adjustments, self.draft.song.duration),
        )
    }

    fn update_preview(&mut self, shown: &Shown) {
        let lyrics = self.draft.sync.as_ref().and_then(|sync| {
            let clock = self.sync_clock(shown)?;
            (sync.session.doc.stamped() > 0).then(|| clock.lyrics(&sync.session.doc))
        });
        match lyrics {
            Some(l) if self.preview.as_deref() != Some(&l) => self.preview = Some(Arc::new(l)),
            Some(_) => {}
            None => self.preview = None,
        }
    }

    /// Takes the sync view's keys out of this frame's input, so neither egui's widgets nor the
    /// app see them, and acts on them. Nothing has the keyboard focus in the sync view.
    fn sync_keys(&mut self, ctx: &egui::Context, env: &Env<'_>, shown: &Shown, out: &mut Output) {
        if !self.draft.is_syncing() {
            return;
        }
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        let keys = ctx.input_mut(|i| take_sync_keys(&mut i.events));
        for key in keys {
            self.sync_action(key, env, shown, out);
        }
    }

    fn sync_action(&mut self, key: SyncKey, env: &Env<'_>, shown: &Shown, out: &mut Output) {
        let Some(clock) = self.sync_clock(shown) else {
            return;
        };
        let playback = match key {
            SyncKey::SeekBack => Some(PlaybackKey::SeekBack),
            SyncKey::SeekForward => Some(PlaybackKey::SeekForward),
            SyncKey::TogglePause => Some(PlaybackKey::TogglePause),
            _ => None,
        };
        if let Some(key) = playback {
            self.playback(key, env, SEEK_STEP, out);
            return;
        }
        let Some(sync) = self.draft.sync.as_mut() else {
            return;
        };
        let tap = env
            .elapsed
            .map(|e| clock.file_time(tap_time(e, env.playing)));
        match key {
            SyncKey::Stamp => {
                if let Some(at) = tap {
                    sync.session.stamp(at);
                    sync.scroll = true;
                }
            }
            SyncKey::Back => {
                sync.session.back();
                sync.scroll = true;
            }
            SyncKey::Gap => {
                if let Some(at) = tap {
                    sync.session.gap(at);
                    sync.scroll = true;
                }
            }
            SyncKey::LineDown => sync.scroll |= sync.session.select_below(),
            SyncKey::LineUp => sync.scroll |= sync.session.select_above(),
            SyncKey::SeekBack | SyncKey::SeekForward | SyncKey::TogglePause => {}
            SyncKey::Cancel => self.draft.cancel_sync(),
        }
    }

    /// Takes a finished search, a picked file and dropped files.
    fn poll(&mut self, ctx: &egui::Context) {
        self.draft.poll_search(&self.searcher.state());
        if let Some(result) = self.picker.as_mut().and_then(FilePicker::poll) {
            self.picker = None;
            match result {
                PickResult::Picked(path) => self.import_path(&path),
                PickResult::Cancelled => {}
                PickResult::Unavailable(msg) => {
                    self.draft.error = Some(format!(
                        "No file dialog available ({msg}). Drop a file on the window instead."
                    ));
                }
            }
        }
        if let Some(path) = file_drop::dropped_files(ctx, &EXTENSIONS).first() {
            self.import_path(path);
        }
    }

    fn import_path(&mut self, path: &Path) {
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into(),
        );
        match read_lyrics_file(path) {
            Ok(text) => self.draft.import(name, text),
            Err(e) => self.draft.error = Some(format!("Couldn't read {name}: {e}")),
        }
    }

    fn search(&mut self) {
        if self.online {
            let token = self.searcher.search(self.draft.request());
            self.draft.searching(token);
        }
    }

    fn pick_file(&mut self) {
        if self.picker.is_none() {
            let repaint = Arc::clone(&self.repaint);
            self.picker = Some(FilePicker::open(
                "Add lyrics file",
                &[("Lyrics", &PATTERNS)],
                move || repaint(),
            ));
        }
    }

    fn show_modal(
        &mut self,
        ctx: &egui::Context,
        material: &Material<'_>,
        env: &Env<'_>,
        shown: &Shown,
        out: &mut Output,
    ) {
        let t = self.theme;
        let id = Id::unique("lyrics-panel");
        let screen = ctx.content_rect();
        let syncing = self.draft.is_syncing();
        let docked = self.draft.timing || syncing;
        let max_width = if syncing {
            SYNC_WIDTH
        } else if docked {
            TIMING_WIDTH
        } else {
            PANEL_WIDTH
        };
        let width = t
            .px(max_width)
            .min(screen.width() - t.px(WINDOW_ROOM))
            .max(t.px(MIN_WIDTH))
            .round_ui();
        let dock = ease(ctx.animate_bool_with_time(id.with("dock"), docked, DOCK_TIME));
        let side = if env.dock_right { 1.0 } else { -1.0 };
        let outer = width + kit::window_margin(&t).sum().x;
        let shift = ((screen.width() - outer) / 2.0 - t.px(DOCK_EDGE)).max(0.0) * dock * side;
        let area = Modal::default_area(id).anchor(Align2::CENTER_CENTER, Vec2::new(shift, 0.0));
        let modal = Modal::new(id)
            .area(area)
            .frame(Frame::NONE)
            .backdrop_color(with_alpha(t.scrim, lerp(BACKDROP, TIMING_BACKDROP, dock)))
            .show(ctx, |ui| {
                kit::window(ui, &t, material, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing = Vec2::new(t.px(GAP_S), 0.0);
                    if syncing {
                        let list = (screen.height() - t.px(SYNC_CHROME))
                            .clamp(t.px(MIN_SYNC_LIST), t.px(MAX_SYNC_LIST));
                        self.sync_view(ui, env, shown, list, out);
                    } else if self.draft.timing {
                        self.timing_view(ui, env, shown, out);
                    } else {
                        let body = screen.height() * BODY_SHARE;
                        let body = body.clamp(t.px(MIN_BODY), t.px(MAX_BODY));
                        self.search_view(ui, env, shown, body, out);
                    }
                });
            });
        if file_drop::files_hovered(ctx, &EXTENSIONS) {
            drop_hint(ctx, &t, modal.response.rect);
        }
    }

    fn search_view(
        &mut self,
        ui: &mut Ui,
        env: &Env<'_>,
        shown: &Shown,
        body: f32,
        out: &mut Output,
    ) {
        let t = self.theme;
        let (gap, column_gap) = (t.px(GAP_M), t.px(GAP_L));
        self.header(ui, out);
        ui.add_space(t.px(GAP_L));
        self.search_row(ui);
        ui.add_space(gap);
        let width = ui.available_width();
        if width < t.px(TWO_COLUMNS) {
            self.current_card(ui, env, shown, out);
            ui.add_space(gap);
            self.results_card(ui, body * STACKED_SHARE);
            ui.add_space(gap);
            self.editor_card(ui, env, shown, None, body * STACKED_SHARE);
        } else {
            let results_width = ((width - column_gap) * RESULTS_SHARE).round();
            let editor_width = width - results_width - column_gap;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = column_gap;
                let left = ui
                    .vertical(|ui| {
                        ui.set_width(results_width);
                        let top = ui.cursor().top();
                        self.current_card(ui, env, shown, out);
                        ui.add_space(gap);
                        let used = ui.cursor().top() - top;
                        self.results_card(ui, (body - used).max(t.px(MIN_RESULTS)));
                    })
                    .response
                    .rect;
                ui.vertical(|ui| {
                    ui.set_width(editor_width);
                    self.editor_card(ui, env, shown, Some(left.bottom()), body);
                });
            });
        }
        ui.add_space(gap);
        transport(ui, &t, env, self.draft.song.duration, false, out);
        ui.add_space(gap);
        key_hints(ui, &t, PLAYBACK_HINTS);
        ui.add_space(gap);
        self.footer(ui, env, out);
    }

    /// "Lyrics", the song's title and artist, and the close button.
    fn header(&mut self, ui: &mut Ui, out: &mut Output) {
        let t = self.theme;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Lyrics")
                    .font(title_font(&t))
                    .color(t.heading),
            );
            let name: Vec<&str> = [&self.draft.song.title, &self.draft.song.artist]
                .into_iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            let close_width = t.px(CONTROL_HEIGHT + GAP_S);
            if !name.is_empty() {
                let text = format!("·  {}", name.join("  ·  "));
                ui.scope(|ui| {
                    ui.set_max_width(ui.available_width() - close_width);
                    ui.add(egui::Label::new(muted(&t, &text, body_font(&t))).truncate());
                });
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let (id, rect) = ui.allocate_space(Vec2::splat(t.px(CONTROL_HEIGHT)));
                let close = kit::icon_button(ui, &t, rect, id, Icon::Cross, false, true);
                if close.on_hover_text("Close (Esc)").clicked() {
                    out.close = true;
                }
            });
        });
    }

    /// The search field and the button that fills it from the song.
    fn search_row(&mut self, ui: &mut Ui) {
        let t = self.theme;
        let hint = self.draft.song_query();
        let mut search = false;
        ui.horizontal(|ui| {
            let side = t.px(CONTROL_HEIGHT);
            let width = ui.available_width() - side - ui.spacing().item_spacing.x;
            let id = Id::unique("lyrics-search-field");
            let field = kit::field(ui, &t, id, &mut self.draft.query, &hint, width);
            if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                search = true;
            }
            let (id, rect) = ui.allocate_space(Vec2::splat(side));
            let fill = kit::icon_button(ui, &t, rect, id, Icon::Fill, false, true)
                .on_hover_text("Use the song's artist and title");
            if fill.clicked() {
                self.draft.query = self.draft.song_query();
            }
        });
        if search {
            self.search();
        }
    }

    /// The lyrics the display shows, with copy, timing and delete buttons, and their
    /// performers.
    fn current_card(&mut self, ui: &mut Ui, env: &Env<'_>, shown: &Shown, out: &mut Output) {
        let t = self.theme;
        let width = ui.available_width();
        let pad = card_inset(&t);
        let side = t.px(CONTROL_HEIGHT);
        let (gap, line_gap) = (t.px(GAP_S), t.px(LINE_GAP));
        let inner = width - 2.0 * pad;
        let text = shown.info.as_ref().map(|i| Arc::clone(&i.text));
        let painter = ui.painter().clone();

        let mut title = current_label(&shown.state, shown.info.as_deref());
        if let Some(info) = &shown.info {
            let adj = info.adjustments;
            if adj.offset_ms != 0 {
                title.push_str(&format!("  ·  {}", fmt_offset(adj.offset_ms)));
            }
            if adj.stretch && info.can_stretch {
                title.push_str("  ·  stretched");
            }
        }
        let icons = if shown.has_override { 3.0 } else { 2.0 };
        let title_left = t.px(kit::ICON) + gap;
        let title_width = inner - title_left - icons * (side + gap);
        let title = one_line(&painter, &title, control_font(&t), t.heading, title_width);

        let lines: Vec<Arc<Galley>> = if self.draft.confirm_delete {
            vec![painter.layout(
                "Remove the saved lyrics and look the song up again?".into(),
                body_font(&t),
                t.warning,
                inner,
            )]
        } else {
            let lines = match &shown.state {
                LyricsState::Found(l) => preview_lines(l, PREVIEW_LINES),
                LyricsState::Loading => vec!["Searching the song's lyrics sources…".into()],
                LyricsState::NotFound => {
                    vec!["Nothing found. Search below or add an LRC file.".into()]
                }
            };
            lines
                .iter()
                .map(|l| one_line(&painter, l, body_font(&t), t.body, inner))
                .collect()
        };
        let lines_height: f32 = lines.iter().map(|g| g.size().y + line_gap).sum();
        // The question about the saved lyrics takes the place of the performers, which have a
        // "Remove" of their own.
        let singers = shown.info.as_ref().and_then(|i| i.singers.as_deref());
        let performers =
            performers_label(&shown.state, singers).filter(|_| !self.draft.confirm_delete);
        let has_row = self.draft.confirm_delete || performers.is_some();
        let row_height = if has_row { gap + side } else { 0.0 };
        let height = 2.0 * pad + side + gap + lines_height + row_height;

        let selectable = text.is_some();
        let (rect, response) = hit(ui, Vec2::new(width, height), selectable);
        let selected = self.draft.is_selected(Entry::Current);
        paint_entry(ui, &t, rect, &response, t.card, selected);

        let top = rect.top() + pad;
        let left = rect.left() + pad;
        let icon = Align2::LEFT_CENTER.anchor_size(
            Pos2::new(left, top + side / 2.0),
            Vec2::splat(t.px(kit::ICON)),
        );
        Icon::Lyrics.paint(&painter, icon, t.text);
        painter.galley(
            Pos2::new(left + title_left, top + (side - title.size().y) / 2.0),
            title,
            t.heading,
        );

        // Buttons from the right: copy, timing, delete.
        let mut x = rect.right() - pad - side;
        let mut button = |ui: &mut Ui, icon: Icon, tip: &str, on: bool, enabled: bool| {
            let r = Rect::from_min_size(Pos2::new(x, top), Vec2::splat(side));
            x -= side + gap;
            let id = Id::unique(("lyrics-current", icon));
            kit::icon_button(ui, &t, r, id, icon, on, enabled)
                .on_hover_text(tip)
                .clicked()
        };
        if button(ui, Icon::Copy, "Copy the lyrics", false, selectable) {
            if let Some(text) = &text {
                ui.ctx().copy_text(text.to_string());
                out.toasts.push(
                    Toast::new("Lyrics copied", NOTICE_TOAST).detail("LRC text on the clipboard"),
                );
            }
        }
        if button(ui, Icon::Timer, "Timing", self.draft.timing, true) {
            self.draft.timing = !self.draft.timing;
            self.draft.confirm_delete = false;
        }
        if shown.has_override
            && button(
                ui,
                Icon::Trash,
                "Remove the saved lyrics",
                self.draft.confirm_delete,
                true,
            )
        {
            self.draft.confirm_delete = !self.draft.confirm_delete;
        }

        let mut y = top + side + gap;
        for galley in lines {
            let h = galley.size().y;
            painter.galley(Pos2::new(left, y), galley, t.body);
            y += h + line_gap;
        }
        let row = Rect::from_min_size(Pos2::new(left, y + gap), Vec2::new(inner, side));
        if let Some(label) = performers {
            self.performers_row(ui, row, &label, singers.is_some(), env, out);
        }
        if self.draft.confirm_delete {
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(row)
                    .layout(egui::Layout::left_to_right(Align::Center)),
            );
            if chip(&mut child, &t, "Remove", true, true).clicked() {
                self.draft.confirm_delete = false;
                match env.provider.delete_override(&self.draft.key) {
                    Ok(()) => out.toasts.push(
                        Toast::new("Saved lyrics removed", NOTICE_TOAST)
                            .detail("Looking the song up again"),
                    ),
                    Err(e) => self.draft.error = Some(format!("Couldn't remove the lyrics: {e}")),
                }
            }
            if chip(&mut child, &t, "Keep", false, true).clicked() {
                self.draft.confirm_delete = false;
            }
        }
        if response.clicked() && !self.draft.confirm_delete {
            if let Some(text) = &text {
                self.draft
                    .select(Entry::Current, "Current lyrics".into(), text);
            }
        }
    }

    /// Who sings the lyrics on the left; the chips that paste and remove performers on the
    /// right.
    fn performers_row(
        &mut self,
        ui: &mut Ui,
        row: Rect,
        label: &str,
        saved: bool,
        env: &Env<'_>,
        out: &mut Output,
    ) {
        let t = self.theme;
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row)
                .layout(egui::Layout::right_to_left(Align::Center)),
        );
        child.spacing_mut().item_spacing.x = t.px(GAP_S);
        if saved && chip(&mut child, &t, "Remove", false, true).clicked() {
            match env.provider.delete_singers(&self.draft.key) {
                Ok(()) => {
                    self.draft.paste = None;
                    self.draft.error = None;
                    out.toasts
                        .push(Toast::new("Performers removed", NOTICE_TOAST));
                }
                Err(e) => self.draft.error = Some(format!("Couldn't remove the performers: {e}")),
            }
        }
        let text = if saved {
            "Paste again"
        } else {
            "Paste performers"
        };
        let paste = chip(&mut child, &t, text, false, true)
            .on_hover_text("Copy the lyrics from the song's Genius page first");
        if paste.clicked() && self.draft.request_paste(child.input(|i| i.time)) {
            child
                .ctx()
                .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        }
        child.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
            let text = egui::RichText::new(label).font(body_font(&t)).color(t.body);
            // Not selectable, so that a click on the text reaches the card.
            ui.add(egui::Label::new(text).truncate().selectable(false));
        });
    }

    /// Search results and the imported file, or what the search is doing.
    fn results_card(&mut self, ui: &mut Ui, height: f32) {
        let t = self.theme;
        card(ui, &t, None, |ui| {
            let top = ui.cursor().top();
            ui.horizontal(|ui| {
                heading(ui, &t, "Results");
                if let Some(outcome) = &self.draft.outcome {
                    let n = outcome.candidates.len();
                    if n > 0 {
                        ui.label(muted(&t, &n.to_string(), small_font(&t)));
                    }
                }
            });
            let used = ui.cursor().top() - top + 2.0 * card_inset(&t);
            let list_height = (height - used).max(t.px(MIN_RESULTS_LIST));
            let searching = self.draft.is_searching();
            let outcome = self.draft.outcome.clone();
            let has_entries = self.draft.file.is_some()
                || outcome.as_ref().is_some_and(|o| !o.candidates.is_empty());
            if !has_entries {
                let (rect, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), list_height),
                    Sense::hover(),
                );
                self.results_message(ui, rect, searching, outcome.as_deref());
                return;
            }
            let mut clicked = None;
            ScrollArea::vertical()
                .id_salt("lyrics-results")
                .max_height(list_height)
                .min_scrolled_height(list_height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = t.px(GAP_S);
                    if searching {
                        status_row(ui, &t, "Searching LRCLIB and KuGou…", true);
                    }
                    if let Some(outcome) = &outcome {
                        notes(ui, &t, outcome);
                    }
                    if let Some(file) = &self.draft.file {
                        let selected = self.draft.is_selected(Entry::File);
                        if file_card(ui, &t, file, selected).clicked() {
                            clicked = Some(Entry::File);
                        }
                    }
                    if let Some(outcome) = &outcome {
                        let song = self.draft.song.duration;
                        for (i, c) in outcome.candidates.iter().enumerate() {
                            let selected = self.draft.is_selected(Entry::Result(i));
                            if result_card(ui, &t, c, song, selected).clicked() {
                                clicked = Some(Entry::Result(i));
                            }
                        }
                    }
                });
            match clicked {
                Some(Entry::Result(i)) => self.draft.select_result(i),
                Some(Entry::File) => self.draft.select_file(),
                _ => {}
            }
        });
    }

    /// The message in an empty results list.
    fn results_message(
        &self,
        ui: &mut Ui,
        rect: Rect,
        searching: bool,
        outcome: Option<&SearchOutcome>,
    ) {
        let t = self.theme;
        kit::fill_well(ui.painter(), &t, rect);
        let (title, detail) = if searching {
            let size = t.px(SPINNER);
            let above = rect.center() - Vec2::new(0.0, t.px(GAP_S) + size / 2.0);
            let spinner = Rect::from_center_size(above, Vec2::splat(size));
            egui::Spinner::new()
                .size(size)
                .color(t.accent)
                .paint_at(ui, spinner);
            (String::new(), "Searching LRCLIB and KuGou…".to_owned())
        } else if !self.online {
            (
                "Online lyrics are off".to_owned(),
                "Searching needs lyrics_online. Add an LRC file instead.".to_owned(),
            )
        } else {
            match outcome {
                None => (
                    "Find other lyrics".to_owned(),
                    "Search LRCLIB and KuGou, or add an LRC file.".to_owned(),
                ),
                Some(o) if o.instrumental => (
                    "Instrumental".to_owned(),
                    "LRCLIB lists this song as an instrumental.".to_owned(),
                ),
                Some(o) if !o.failures.is_empty() => (
                    "Search failed".to_owned(),
                    o.failures
                        .iter()
                        .map(|f| format!("{}: {}", f.provider, f.message))
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                Some(_) => (
                    "No lyrics found".to_owned(),
                    "Try another spelling, or add an LRC file.".to_owned(),
                ),
            }
        };
        let painter = ui.painter();
        let width = rect.width() - t.px(MESSAGE_ROOM);
        let mut job = LayoutJob {
            wrap: TextWrapping::wrap_at_width(width),
            halign: Align::Center,
            ..Default::default()
        };
        if !title.is_empty() {
            job.append(
                &format!("{title}\n"),
                0.0,
                TextFormat::simple(control_font(&t), t.heading),
            );
        }
        let detail_color = match outcome {
            Some(o) if !searching && !o.failures.is_empty() && o.candidates.is_empty() => t.warning,
            _ => t.muted,
        };
        job.append(
            &detail,
            0.0,
            TextFormat::simple(body_font(&t), detail_color),
        );
        let galley = painter.layout_job(job);
        let y = if searching {
            rect.center().y + t.px(GAP_S)
        } else {
            rect.center().y - galley.size().y / 2.0
        };
        painter.galley(Pos2::new(rect.center().x, y), galley, t.heading);
    }

    /// The editable text that Save writes, with the playback position and the sync view's
    /// button.
    fn editor_card(
        &mut self,
        ui: &mut Ui,
        env: &Env<'_>,
        shown: &Shown,
        bottom: Option<f32>,
        body: f32,
    ) {
        let t = self.theme;
        let editor_id = Id::unique("lyrics-editor-text");
        card(ui, &t, bottom, |ui| {
            let top = ui.cursor().top();
            ui.horizontal(|ui| {
                ui.set_min_height(t.px(CONTROL_HEIGHT));
                heading(ui, &t, "Editor");
                let label = self.draft.selection.as_ref().map_or_else(
                    || "Pick a result or add a file".to_owned(),
                    |s| s.label.clone(),
                );
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let reset = chip(ui, &t, "Reset", false, self.draft.edited())
                        .on_hover_text("Discard your edits");
                    if reset.clicked() {
                        self.draft.reset_editor();
                    }
                    let sync = chip(ui, &t, "Sync", false, self.draft.can_sync())
                        .on_hover_text("Time the lines while the song plays");
                    if sync.clicked() {
                        self.draft.start_sync();
                    }
                    ui.add(egui::Label::new(muted(&t, &label, small_font(&t))).truncate());
                });
            });
            let status_height = t.px(CONTROL_HEIGHT);
            let end = bottom.map_or(top + body, |b| b - card_inset(&t));
            let below = status_height + ui.spacing().item_spacing.y;
            let height = (end - ui.cursor().top() - below).max(t.px(MIN_EDITOR));
            let well = kit::well(&t);
            let size = Vec2::new(ui.available_width(), height) - well.inner_margin.sum();
            well.show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt("lyrics-editor")
                    .max_height(size.y)
                    .min_scrolled_height(size.y)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        TextEdit::multiline(&mut self.draft.editor)
                            .id(editor_id)
                            .font(mono_font(&t))
                            .text_color(t.text)
                            .hint_text(
                                egui::RichText::new(
                                    "[00:12.30] Paste or type LRC here, or plain lines",
                                )
                                .color(t.muted),
                            )
                            .desired_width(size.x)
                            .min_size(size)
                            .frame(Frame::new().inner_margin(kit::margin(&t, GAP_M, GAP_S)))
                            .show(ui);
                    });
            });
            ui.horizontal(|ui| {
                ui.set_height(status_height);
                match editor_summary(&self.draft.editor) {
                    Some(summary) => ui.label(muted(&t, &summary, small_font(&t))),
                    None if self.draft.editor.trim().is_empty() => {
                        ui.label(muted(&t, "Empty", small_font(&t)))
                    }
                    None => ui.label(
                        egui::RichText::new("No lyric lines")
                            .font(small_font(&t))
                            .color(t.warning),
                    ),
                };
                if self.draft.edited() {
                    ui.label(muted(&t, "·  Edited", small_font(&t)));
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let insert = chip(ui, &t, "Insert time", false, env.elapsed.is_some())
                        .on_hover_text("Put the playback position at the cursor as [mm:ss.xx]");
                    if let (true, Some(elapsed)) = (insert.clicked(), env.elapsed) {
                        self.insert_time(ui.ctx(), editor_id, shown, elapsed);
                    }
                    position_readout(ui, &t, env.elapsed, mono_font(&t));
                });
            });
        });
    }

    /// Puts the timestamp for `elapsed` into the editor at its cursor and gives the editor
    /// the keyboard again, with the cursor after the timestamp.
    fn insert_time(&mut self, ctx: &egui::Context, id: Id, shown: &Shown, elapsed: Duration) {
        let state = TextEditState::load(ctx, id);
        let cursor = state
            .as_ref()
            .and_then(|s| s.cursor.char_range())
            .map(|r| r.as_sorted_char_range().start.0);
        let clock =
            SyncDoc::parse(&self.draft.editor).clock(shown.adjustments, self.draft.song.duration);
        let (text, index) = insert_stamp(&self.draft.editor, cursor, clock.file_time(elapsed));
        self.draft.editor = text;
        let mut state = state.unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(index))));
        state.store(ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
    }

    /// Add LRC file on the left; Search, Cancel and Save on the right.
    fn footer(&mut self, ui: &mut Ui, env: &Env<'_>, out: &mut Output) {
        let t = self.theme;
        ui.horizontal(|ui| {
            ui.set_height(t.px(ACTION_HEIGHT));
            let pending = self.picker.is_some();
            let label = if pending {
                "Choosing a file…"
            } else {
                "Add LRC file"
            };
            if button(ui, &t, Emphasis::Quiet, Some(Icon::Plus), label, !pending)
                .on_hover_text("Pick a .lrc or .txt file, or drop one on the window")
                .clicked()
            {
                self.pick_file();
            }
            let mut save = false;
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let can = self.draft.can_save();
                if button(ui, &t, Emphasis::Primary, None, "Save", can)
                    .on_hover_text("Show these lyrics for the song from now on")
                    .clicked()
                {
                    save = true;
                }
                if button(ui, &t, Emphasis::Secondary, None, "Cancel", true).clicked() {
                    out.close = true;
                }
                let search = button(ui, &t, Emphasis::Secondary, None, "Search", self.online);
                let search = if self.online {
                    search
                } else {
                    search.on_hover_text("Online lyrics are off (lyrics_online)")
                };
                if search.clicked() {
                    self.search();
                }
                if let Some(error) = &self.draft.error {
                    ui.add_space(t.px(GAP_S));
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(error)
                                .font(body_font(&t))
                                .color(t.warning),
                        )
                        .truncate(),
                    );
                }
            });
            if save {
                self.save(env, out);
            }
        });
    }

    fn save(&mut self, env: &Env<'_>, out: &mut Output) {
        match env
            .provider
            .save_override(&self.draft.key, &self.draft.editor)
        {
            Ok(()) => {
                let detail = editor_summary(&self.draft.editor).unwrap_or_default();
                out.toasts
                    .push(Toast::new("Lyrics saved", SAVED_TOAST).detail(detail));
                out.close = true;
            }
            Err(e) => self.draft.error = Some(format!("Couldn't save: {e}")),
        }
    }

    // -----------------------------------------------------------------------------------------
    // Sync view

    fn sync_view(
        &mut self,
        ui: &mut Ui,
        env: &Env<'_>,
        shown: &Shown,
        list_height: f32,
        out: &mut Output,
    ) {
        let t = self.theme;
        let Some(clock) = self.sync_clock(shown) else {
            return;
        };
        let gap = t.px(GAP_M);
        self.header(ui, out);
        ui.add_space(t.px(GAP_L));
        self.sync_controls(ui, env, clock);
        ui.add_space(gap);
        self.sync_list(ui, env, clock, list_height, out);
        ui.add_space(gap);
        transport(ui, &t, env, self.draft.song.duration, true, out);
        ui.add_space(gap);
        key_hints(ui, &t, SYNC_LINE_HINTS);
        ui.add_space(t.px(SYNC_HINT_GAP));
        key_hints(ui, &t, SYNC_OTHER_HINTS);
        ui.add_space(gap);
        let Some(sync) = &self.draft.sync else {
            return;
        };
        let doc = &sync.session.doc;
        let early = doc.out_of_order().iter().filter(|&&e| e).count();
        let open = doc.unstamped();
        let note = if let Some(error) = &self.draft.error {
            Some((error.clone(), t.warning))
        } else if early > 0 {
            let s = if early == 1 { " is" } else { "s are" };
            Some((
                format!("{early} line{s} earlier than the line before"),
                t.warning,
            ))
        } else if open > 0 && doc.stamped() > 0 {
            let s = if open == 1 { "" } else { "s" };
            Some((
                format!("{open} line{s} without a time stay unsynced"),
                t.muted,
            ))
        } else {
            None
        };
        let mut apply = false;
        let mut cancel = false;
        ui.horizontal(|ui| {
            ui.set_height(t.px(ACTION_HEIGHT));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                apply = button(ui, &t, Emphasis::Primary, None, "Apply", true)
                    .on_hover_text("Write the times into the editor; Save keeps them")
                    .clicked();
                cancel = button(ui, &t, Emphasis::Secondary, None, "Cancel", true)
                    .on_hover_text("Back to the editor without the times (Esc)")
                    .clicked();
                if let Some((note, color)) = note {
                    ui.add_space(t.px(GAP_S));
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(note).font(body_font(&t)).color(color),
                        )
                        .truncate(),
                    );
                }
            });
        });
        if apply {
            self.draft.apply_sync();
        } else if cancel {
            self.draft.cancel_sync();
        }
    }

    /// The playback position, how many lines have times, and the gap and clear buttons.
    fn sync_controls(&mut self, ui: &mut Ui, env: &Env<'_>, clock: Clock) {
        let t = self.theme;
        let Some(sync) = self.draft.sync.as_mut() else {
            return;
        };
        card(ui, &t, None, |ui| {
            ui.horizontal(|ui| {
                heading(ui, &t, "Sync");
                let doc = &sync.session.doc;
                let total = doc.lines.iter().filter(|l| !l.is_gap()).count();
                let done = doc
                    .lines
                    .iter()
                    .filter(|l| !l.is_gap() && l.time.is_some())
                    .count();
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let count = format!("{done} of {total} lines timed");
                    ui.label(muted(&t, &count, small_font(&t)));
                });
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = t.px(GAP_S);
                position_readout(ui, &t, env.elapsed, FontId::monospace(t.px(READOUT)));
                ui.add_space(t.px(GAP_M - GAP_S));
                let state = match (env.elapsed, env.playing) {
                    (None, _) => "Not playing",
                    (Some(_), true) => "Playing",
                    (Some(_), false) => "Paused",
                };
                ui.label(muted(&t, state, body_font(&t)));
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let playing = env.elapsed.is_some();
                    let clear = chip(ui, &t, "Clear", false, sync.session.doc.stamped() > 0)
                        .on_hover_text("Remove every line's time");
                    if clear.clicked() {
                        sync.session.doc.clear();
                        sync.session.next = sync.session.doc.first_open();
                        sync.scroll = true;
                    }
                    let gap = chip(ui, &t, "Gap", false, playing)
                        .on_hover_text("Mark an instrumental break before the next line now (G)");
                    if let (true, Some(e)) = (gap.clicked(), env.elapsed) {
                        sync.session.gap(clock.file_time(e));
                        sync.scroll = true;
                    }
                });
            });
        });
    }

    /// Every line with its time; the next line to stamp is outlined and the line showing at
    /// the playback position is in the accent colour.
    fn sync_list(
        &mut self,
        ui: &mut Ui,
        env: &Env<'_>,
        clock: Clock,
        height: f32,
        out: &mut Output,
    ) {
        let t = self.theme;
        let duration = self.draft.song.duration;
        let Some(sync) = self.draft.sync.as_mut() else {
            return;
        };
        let early = sync.session.doc.out_of_order();
        let active = env.elapsed.and_then(|e| clock.active(&sync.session.doc, e));
        card(ui, &t, None, |ui| {
            ScrollArea::vertical()
                .id_salt("lyrics-sync")
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = t.px(SYNC_ROW_GAP);
                    let width = ui.available_width();
                    let mut action = None;
                    let count = sync.session.doc.lines.len();
                    for (i, (line, &early)) in sync.session.doc.lines.iter().zip(&early).enumerate()
                    {
                        let row = SyncRow {
                            index: i,
                            time: line.time,
                            text: &line.text,
                            next: sync.session.next == Some(i),
                            active: active == Some(i),
                            early,
                        };
                        let (rect, row_action) =
                            sync_row(ui, &t, &row, width, env.elapsed.is_some());
                        let last = i + 1 == count && sync.session.next.is_none();
                        if sync.scroll && (row.next || last) {
                            ui.scroll_to_rect(rect, Some(Align::Center));
                        }
                        if row_action.is_some() {
                            action = row_action.map(|a| (i, a));
                        }
                    }
                    sync.scroll = false;
                    let Some((i, action)) = action else {
                        return;
                    };
                    match action {
                        RowAction::Select => sync.session.select(i),
                        RowAction::Seek => {
                            if let Some(time) = sync.session.doc.lines[i].time {
                                let at = clock.song_time(time).saturating_sub(LEAD_IN);
                                out.commands.push(Command::SeekTo(clamp_seek(at, duration)));
                            }
                        }
                        RowAction::Nudge(ms) => sync.session.doc.nudge(i, ms),
                        RowAction::StampNow => {
                            if let Some(e) = env.elapsed {
                                sync.session.doc.set(i, Some(clock.file_time(e)));
                            }
                        }
                    }
                });
        });
    }

    // -----------------------------------------------------------------------------------------
    // Timing view

    fn timing_view(&mut self, ui: &mut Ui, env: &Env<'_>, shown: &Shown, out: &mut Output) {
        let t = self.theme;
        let gap = t.px(GAP_M);
        self.header(ui, out);
        ui.add_space(t.px(GAP_L));
        self.current_card(ui, env, shown, out);
        ui.add_space(gap);
        let synced = shown.info.as_ref().is_some_and(|i| i.synced);
        let adj = shown.adjustments;
        let mut next = adj;
        card(ui, &t, None, |ui| {
            heading(ui, &t, "Timing");
            live_lines(ui, &t, &shown.state, env.elapsed);
            if !env.lyrics_visible {
                ui.label(muted(
                    &t,
                    "Lyrics are hidden on the display; press y after closing.",
                    small_font(&t),
                ));
            }
            kit::wrapping(ui, &t, |ui| {
                for &(step, label) in &OFFSET_STEPS[..2] {
                    if chip(ui, &t, label, false, synced).clicked() {
                        next.offset_ms = nudged(adj.offset_ms, step);
                    }
                }
                let size = Vec2::new(t.px(OFFSET_WIDTH), t.px(CONTROL_HEIGHT));
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    fmt_offset(adj.offset_ms),
                    control_font(&t),
                    if synced { t.heading } else { t.disabled_text() },
                );
                for &(step, label) in &OFFSET_STEPS[2..] {
                    if chip(ui, &t, label, false, synced).clicked() {
                        next.offset_ms = nudged(adj.offset_ms, step);
                    }
                }
                // At the end of the line, or on the next one when it is full.
                let spare = ui.available_size_before_wrap().x - kit::chip_width(ui, &t, "Reset");
                ui.add_space(spare.max(0.0));
                let reset = chip(ui, &t, "Reset", false, adj.offset_ms != 0)
                    .on_hover_text("Back to the file's own timing");
                if reset.clicked() {
                    next.offset_ms = 0;
                }
            });
            ui.label(muted(
                &t,
                if synced {
                    "Positive values show every line later, negative earlier."
                } else {
                    "Timing applies to synced lyrics."
                },
                small_font(&t),
            ));
            let blocker = stretch_blocker(shown.info.as_deref(), self.draft.song.duration);
            let setting = Setting::full(
                Icon::Stretch,
                "Stretch to song length",
                "For a sped-up or slowed version of the song",
            );
            let stretch = settings(ui, |ui| {
                switch_row(ui, &t, &setting.blocked(blocker), adj.stretch)
            });
            let stretch = if blocker.is_none() {
                stretch.on_hover_text(
                    "Scales line times by the song's length over the lyrics' [length:] tag",
                )
            } else {
                stretch
            };
            if stretch.clicked() {
                next.stretch = !adj.stretch;
            }
            ui.label(muted(
                &t,
                "Changes show at once and are kept for this song.",
                small_font(&t),
            ));
        });
        if next != adj {
            if let Err(e) = env.provider.set_adjustments(&self.draft.key, next) {
                self.draft.error = Some(format!("Couldn't save the timing: {e}"));
            }
        }
        ui.add_space(gap);
        transport(ui, &t, env, self.draft.song.duration, false, out);
        ui.add_space(gap);
        key_hints(ui, &t, PLAYBACK_HINTS);
        ui.add_space(gap);
        ui.horizontal(|ui| {
            ui.set_height(t.px(ACTION_HEIGHT));
            if let Some(error) = &self.draft.error {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(error)
                            .font(body_font(&t))
                            .color(t.warning),
                    )
                    .truncate(),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if button(ui, &t, Emphasis::Primary, None, "Done", true).clicked() {
                    out.close = true;
                }
                if button(ui, &t, Emphasis::Secondary, None, "Back", true).clicked() {
                    self.draft.timing = false;
                }
            });
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Pieces

/// The previous, active and next lyric lines at the playback position, with their times.
fn live_lines(ui: &mut Ui, t: &PanelTheme, state: &LyricsState, elapsed: Option<Duration>) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, t.px(LIVE_HEIGHT)), Sense::hover());
    let painter = ui.painter();
    kit::fill_well(painter, t, rect);
    let lines = match state {
        LyricsState::Found(l) => match l.as_ref() {
            Lyrics::Synced(lines) if !lines.is_empty() => Some((l, lines)),
            _ => None,
        },
        _ => None,
    };
    let message = match (lines, elapsed) {
        (None, _) => Some("No synced lyrics to time"),
        (Some(_), None) => Some("The song isn't playing"),
        _ => None,
    };
    if let Some(message) = message {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            message,
            body_font(t),
            t.muted,
        );
        return;
    }
    let (Some((lyrics, lines)), Some(elapsed)) = (lines, elapsed) else {
        return;
    };
    let current = lyrics.current_line(elapsed);
    let pad = t.px(GAP_M);
    let text_left = rect.left() + t.px(LIVE_TEXT);
    let text_width = rect.right() - pad - text_left;
    let rows: [(Option<usize>, bool); 3] = [
        (current.and_then(|i| i.checked_sub(1)), false),
        (current, true),
        (current.map_or(Some(0), |i| Some(i + 1)), false),
    ];
    for (row, (index, active)) in rows.into_iter().enumerate() {
        let y = rect.top() + t.px(LIVE_FIRST + row as f32 * LIVE_STEP);
        let Some(line) = index.and_then(|i| lines.get(i)) else {
            if active {
                painter.text(
                    Pos2::new(text_left, y),
                    Align2::LEFT_CENTER,
                    "• • •",
                    control_font(t),
                    t.muted,
                );
            }
            continue;
        };
        let text = match line.text.trim() {
            "" => "• • •",
            text => text,
        };
        let (font, color) = if active {
            (control_font(t), t.heading)
        } else {
            (body_font(t), t.muted)
        };
        painter.text(
            Pos2::new(rect.left() + pad, y),
            Align2::LEFT_CENTER,
            fmt_time(line.time),
            small_font(t),
            if active { t.accent } else { t.muted },
        );
        let galley = one_line(painter, text, font, color, text_width);
        painter.galley(
            Pos2::new(text_left, y - galley.size().y / 2.0),
            galley,
            color,
        );
    }
}

/// Play/pause, a step back and forward, and a seek bar between the playback position and the
/// song's length, for the panel's song while it is playing. The steps are the sync view's
/// (`sync`) or the other views' and seek like their ← and → keys.
fn transport(
    ui: &mut Ui,
    t: &PanelTheme,
    env: &Env<'_>,
    duration: Option<Duration>,
    sync: bool,
    out: &mut Output,
) {
    let live = env.elapsed.is_some();
    let step = if sync { SEEK_STEP } else { TRANSPORT_STEP };
    let keys = |key: &str| {
        if sync {
            format!("({key})")
        } else {
            format!("({key}, or Alt+{key} in a text field)")
        }
    };
    ui.horizontal(|ui| {
        let (side, gap) = (t.px(CONTROL_HEIGHT), t.px(GAP_S));
        ui.set_height(side);
        ui.spacing_mut().item_spacing.x = gap;
        let (rect, response) = hit(ui, Vec2::splat(side), live);
        paint_play_button(ui, t, rect, &response, env.playing, live);
        let label = if env.playing { "Pause" } else { "Play" };
        if response
            .on_hover_text(format!("{label} {}", keys("P")))
            .clicked()
        {
            out.commands.push(Command::TogglePause);
        }
        let secs = step.as_secs();
        for (forward, text, key) in [(false, "−", "←"), (true, "+", "→")] {
            let what = if forward { "Forward" } else { "Back" };
            let response = chip(ui, t, &format!("{text}{secs} s"), false, live)
                .on_hover_text(format!("{what} {secs} seconds {}", keys(key)));
            if let (true, Some(e)) = (response.clicked(), env.elapsed) {
                out.commands
                    .push(Command::SeekTo(seek_target(e, step, forward, duration)));
            }
        }
        ui.add_space(gap);

        // The times' places are taken first and painted after the bar, which decides the
        // position they show while it is dragged.
        let font = mono_font(t);
        let painter = ui.painter();
        let measure = |text: &str| {
            painter
                .layout_no_wrap(text.to_owned(), font.clone(), t.heading)
                .size()
                .x
        };
        let total = duration.map_or_else(|| "-:--".to_owned(), fmt_time);
        let elapsed_width = measure("00:00.00");
        let total_width = measure(&total);
        let (elapsed_rect, _) =
            ui.allocate_exact_size(Vec2::new(elapsed_width, side), Sense::hover());
        ui.add_space(gap);
        let bar_width =
            (ui.available_width() - total_width - 2.0 * gap).max(t.px(MIN_TRANSPORT_BAR));
        let (bar_rect, _) = ui.allocate_exact_size(Vec2::new(bar_width, side), Sense::hover());
        ui.add_space(gap);
        let (total_rect, _) = ui.allocate_exact_size(Vec2::new(total_width, side), Sense::hover());

        let length = duration.filter(|d| !d.is_zero());
        let progress = match (env.elapsed, length) {
            (Some(e), Some(d)) => (e.as_secs_f32() / d.as_secs_f32()).clamp(0.0, 1.0),
            _ => 0.0,
        };
        let track = Rect::from_center_size(
            bar_rect.center(),
            Vec2::new(bar_rect.width(), t.px(TRANSPORT_TRACK)),
        );
        let ink = Ink {
            text: t.accent,
            soft: t.body,
            track: t.layer(30),
        };
        let bar = seek_input(
            ui,
            Id::unique("lyrics-transport-seek"),
            track,
            TRANSPORT_REACH * t.scale,
            progress,
            live && length.is_some(),
        );
        paint_seek_bar(ui.painter(), track, bar.shown, bar.hover, &ink);
        let target = |fraction: f32| length.map(|d| clamp_seek(d.mul_f32(fraction), duration));
        if let Some(to) = bar.seek.and_then(target) {
            out.commands.push(Command::SeekTo(to));
        }
        let (shown, color) = if bar.scrubbing {
            (target(bar.shown), t.accent)
        } else {
            (env.elapsed, t.heading)
        };
        let painter = ui.painter();
        let (text, color) = match shown {
            Some(e) => (fmt_clock(e), color),
            None => ("-:--.--".to_owned(), t.muted),
        };
        painter.text(
            elapsed_rect.right_center(),
            Align2::RIGHT_CENTER,
            text,
            font.clone(),
            color,
        );
        painter.text(
            total_rect.left_center(),
            Align2::LEFT_CENTER,
            total,
            font,
            t.muted,
        );
    });
}

/// The transport's play/pause button: an accent disc with the icon of what it does.
fn paint_play_button(
    ui: &Ui,
    t: &PanelTheme,
    rect: Rect,
    response: &Response,
    playing: bool,
    enabled: bool,
) {
    let painter = ui.painter();
    let pressed = enabled && response.is_pointer_button_down_on();
    let r = rect.width() / 2.0 * if pressed { 0.92 } else { 1.0 };
    let color = if enabled {
        let disc = Rect::from_center_size(rect.center(), Vec2::splat(2.0 * r));
        let lit = if response.hovered() { 1.0 } else { 0.0 };
        kit::fill_accent(painter, t, disc, r, lit);
        t.on_accent
    } else {
        painter.circle_filled(rect.center(), r, t.disabled_fill(true));
        t.disabled_text()
    };
    let icon = if playing { Icon::Pause } else { Icon::Play };
    let side = Vec2::splat(r * PLAY_ICON);
    icon.paint(painter, Rect::from_center_size(rect.center(), side), color);
}

/// The playback position as `mm:ss.xx` in monospace, or blanks when the song isn't playing.
fn position_readout(ui: &mut Ui, t: &PanelTheme, elapsed: Option<Duration>, font: FontId) {
    let (text, color) = match elapsed {
        Some(e) => (fmt_position(e), t.heading),
        None => (NO_TIME.to_owned(), t.muted),
    };
    ui.label(egui::RichText::new(text).font(font).color(color));
}

/// What a sync row shows.
struct SyncRow<'a> {
    index: usize,
    time: Option<Duration>,
    text: &'a str,
    /// The next line to stamp.
    next: bool,
    /// Showing at the playback position.
    active: bool,
    /// Earlier than the line before.
    early: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowAction {
    Select,
    /// Play from just before the line.
    Seek,
    Nudge(i64),
    StampNow,
}

/// One line of the sync list: its time, which seeks there; its text, which selects it as the
/// next line to stamp; and, on the hovered and the next line, ± nudges and a stamp button.
/// `live` is whether the song is playing in the panel, which seeking and stamping need.
fn sync_row(
    ui: &mut Ui,
    t: &PanelTheme,
    row: &SyncRow<'_>,
    width: f32,
    live: bool,
) -> (Rect, Option<RowAction>) {
    let (rect, response) = hit(ui, Vec2::new(width, t.px(SYNC_ROW)), true);
    let response = response.on_hover_text("Stamp this line next");
    let painter = ui.painter().clone();
    let hovered = ui.rect_contains_pointer(rect);
    let mut action = response.clicked().then_some(RowAction::Select);

    let radius = t.px(CONTROL_RADIUS);
    if row.next {
        painter.rect(
            rect,
            radius,
            t.wash(22),
            Stroke::new(t.px(1.5), t.accent),
            StrokeKind::Inside,
        );
    } else if hovered {
        painter.rect_filled(rect, radius, t.layer(10));
    }
    if row.active {
        let bar = Rect::from_center_size(
            Pos2::new(rect.left() + t.px(5.0), rect.center().y),
            Vec2::new(t.px(3.0), t.px(SYNC_ROW - 16.0)),
        );
        painter.rect_filled(bar, bar.width() / 2.0, t.accent);
    }

    // Time: seeks to just before the line.
    let time_rect = Rect::from_min_size(
        rect.min + Vec2::new(t.px(GAP_M), (rect.height() - t.px(CONTROL_HEIGHT)) / 2.0),
        Vec2::new(t.px(TIME_COLUMN - GAP_M), t.px(CONTROL_HEIGHT)),
    );
    let seekable = live && row.time.is_some();
    let time_id = Id::unique(("lyrics-sync-time", row.index));
    let mut time_resp = hit_at(ui, time_rect, time_id, seekable);
    if seekable {
        time_resp = time_resp.on_hover_text("Play from 1 s before this line");
        if time_resp.hovered() {
            painter.rect_filled(time_rect, radius, t.layer(18));
        }
        if time_resp.clicked() {
            action = Some(RowAction::Seek);
        }
    }
    if row.early {
        time_resp.on_hover_text("Earlier than the line before");
    }
    let time_color = if row.early {
        t.warning
    } else if row.active {
        t.accent
    } else if row.time.is_some() {
        t.text
    } else {
        t.muted
    };
    let time_text = row.time.map_or_else(|| NO_TIME.to_owned(), fmt_position);
    painter.text(
        time_rect.center(),
        Align2::CENTER_CENTER,
        time_text,
        mono_font(t),
        time_color,
    );

    // Buttons from the right: stamp now, +, −.
    let controls = hovered || row.next;
    let mut right = rect.right() - t.px(GAP_S);
    if controls {
        let side = Vec2::splat(t.px(CONTROL_HEIGHT));
        let mut button = |id: &str, icon: Icon, tip: &str, enabled: bool| {
            let r = Align2::RIGHT_CENTER.anchor_size(Pos2::new(right, rect.center().y), side);
            right = r.left() - t.px(GAP_S);
            kit::nudge(ui, t, r, Id::unique((id, row.index)), icon, enabled)
                .on_hover_text(tip)
                .clicked()
        };
        if button(
            "sync-stamp",
            Icon::Timer,
            "Set to the playback position",
            live,
        ) {
            action = Some(RowAction::StampNow);
        }
        let timed = row.time.is_some();
        if button("sync-later", Icon::Plus, "0.1 s later", timed) {
            action = Some(RowAction::Nudge(LINE_NUDGE_MS));
        }
        if button("sync-earlier", Icon::Minus, "0.1 s earlier", timed) {
            action = Some(RowAction::Nudge(-LINE_NUDGE_MS));
        }
    }

    // Text.
    let gap = row.text.trim().is_empty();
    let text = if gap { "• • •" } else { row.text };
    let (font, color) = if row.active {
        (control_font(t), t.accent)
    } else if gap {
        (control_font(t), t.muted)
    } else if row.time.is_some() || row.next {
        (body_font(t), t.heading)
    } else {
        (body_font(t), t.body)
    };
    let left = rect.left() + t.px(TIME_COLUMN + GAP_M);
    let galley = one_line(&painter, text, font, color, right - left);
    painter.galley(
        Pos2::new(left, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    (rect, action)
}

/// Key caps and what they do, for [`key_hints`].
type Hints = [(&'static [&'static str], &'static str)];

/// The sync view's keys that act on its lines. Its keys are too wide for one row.
const SYNC_LINE_HINTS: &Hints = &[
    (&["Space"], "stamp"),
    (&["Bksp"], "back"),
    (&["J", "K", "↓", "↑"], "line"),
    (&["G"], "gap"),
];

/// The sync view's other keys.
const SYNC_OTHER_HINTS: &Hints = &[
    (&["←", "→"], "3 s"),
    (&["P"], "play/pause"),
    (&["Esc"], "cancel"),
];

/// The playback keys of the editor and timing views.
const PLAYBACK_HINTS: &Hints = &[
    (&["←", "→"], "5 s"),
    (&["P"], "play/pause"),
    (&["Alt"], "with them in a text field"),
];

/// A centred row of outlined key caps with what they do.
fn key_hints(ui: &mut Ui, t: &PanelTheme, hints: &Hints) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, t.px(HINT_HEIGHT)), Sense::hover());
    let painter = ui.painter();
    let (group_gap, cap_gap, text_gap) = (t.px(GAP_L), t.px(HINT_CAP_GAP), t.px(2.0));
    // Laid out once to centre the row.
    let measure = |painter: &Painter| {
        let mut x = 0.0;
        for (i, (caps, label)) in hints.iter().enumerate() {
            if i > 0 {
                x += group_gap;
            }
            for cap in caps.iter() {
                let off = Pos2::new(-10_000.0, -10_000.0);
                x += paint_key_cap(painter, t, cap, off, t.scale) + cap_gap;
            }
            x += text_gap
                + painter
                    .layout_no_wrap((*label).to_owned(), small_font(t), t.body)
                    .size()
                    .x;
        }
        x
    };
    let total = measure(painter);
    let mut x = rect.center().x - total / 2.0;
    let mid = rect.center().y;
    for (i, (caps, label)) in hints.iter().enumerate() {
        if i > 0 {
            x += group_gap;
        }
        for cap in caps.iter() {
            x += paint_key_cap(painter, t, cap, Pos2::new(x, mid), t.scale) + cap_gap;
        }
        x += text_gap;
        let galley = painter.layout_no_wrap((*label).to_owned(), small_font(t), t.body);
        let w = galley.size().x;
        painter.galley(
            Pos2::new(x, mid - galley.size().y / 2.0 + t.px(1.0)),
            galley,
            t.body,
        );
        x += w;
    }
}

/// A one-row status message with an optional spinner.
fn status_row(ui: &mut Ui, t: &PanelTheme, text: &str, spinner: bool) {
    ui.horizontal(|ui| {
        if spinner {
            ui.add(egui::Spinner::new().size(t.px(GAP_L)).color(t.accent));
        }
        ui.label(muted(t, text, body_font(t)));
    });
}

/// Provider failures and the instrumental flag above a list of results.
fn notes(ui: &mut Ui, t: &PanelTheme, outcome: &SearchOutcome) {
    if outcome.instrumental {
        let text = "LRCLIB lists this song as an instrumental.";
        ui.label(muted(t, text, small_font(t)));
    }
    for failure in &outcome.failures {
        ui.add(
            egui::Label::new(
                egui::RichText::new(format!("{} failed: {}", failure.provider, failure.message))
                    .font(small_font(t))
                    .color(t.warning),
            )
            .truncate(),
        );
    }
}

/// A search result: provider, kind, match quality, title and artist, length and the first
/// lyric lines.
fn result_card(
    ui: &mut Ui,
    t: &PanelTheme,
    c: &Candidate,
    song: Option<Duration>,
    selected: bool,
) -> Response {
    let kind = if c.synced() { "Synced" } else { "Plain" };
    let name: Vec<&str> = [c.title.trim(), c.artist.trim()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    let quality = match_label(c);
    let quality_color = if c.is_sure_match() {
        t.accent
    } else if c.is_good_match() {
        t.body
    } else {
        t.warning
    };
    let length = fmt_length(c.duration, song);
    let length_color = if c.duration_matches() {
        t.quiet(selected)
    } else {
        t.warning
    };
    entry_card(
        ui,
        t,
        selected,
        EntryText {
            badge: c.provider.name(),
            kind,
            tag: Some((quality, quality_color)),
            name: name.join("  ·  "),
            side: length.map(|l| (l, length_color)),
            lines: preview_lines(&c.lyrics, PREVIEW_LINES),
        },
    )
}

/// The imported file as a result.
fn file_card(ui: &mut Ui, t: &PanelTheme, file: &Imported, selected: bool) -> Response {
    let lyrics = parse_lrc(&file.text);
    let kind = match &lyrics {
        Lyrics::Synced(_) => "Synced",
        Lyrics::Plain(_) if lyrics.is_empty() => "Empty",
        Lyrics::Plain(_) => "Plain",
    };
    entry_card(
        ui,
        t,
        selected,
        EntryText {
            badge: "File",
            kind,
            tag: None,
            name: file.name.clone(),
            side: None,
            lines: preview_lines(&lyrics, PREVIEW_LINES),
        },
    )
}

struct EntryText {
    badge: &'static str,
    kind: &'static str,
    tag: Option<(&'static str, Color32)>,
    name: String,
    side: Option<(String, Color32)>,
    lines: Vec<String>,
}

fn entry_card(ui: &mut Ui, t: &PanelTheme, selected: bool, e: EntryText) -> Response {
    let width = ui.available_width();
    let pad = card_inset(t);
    let (gap, line_gap) = (t.px(GAP_S), t.px(LINE_GAP));
    let inner = width - 2.0 * pad;
    let painter = ui.painter().clone();
    let badge_font = font_bold(small_font(t).size);
    let badge = painter.layout_no_wrap(e.badge.into(), badge_font, t.on_accent);
    let kind = painter.layout_no_wrap(e.kind.into(), small_font(t), t.body);
    let tag = e.tag.map(|(text, color)| {
        (
            painter.layout_no_wrap(text.into(), small_font(t), color),
            color,
        )
    });
    let side = e
        .side
        .map(|(text, color)| (painter.layout_no_wrap(text, small_font(t), color), color));
    let side_width = side.as_ref().map_or(0.0, |(g, _)| g.size().x + t.px(GAP_M));
    let name = one_line(
        &painter,
        &e.name,
        control_font(t),
        t.heading,
        inner - side_width,
    );
    let lines: Vec<Arc<Galley>> = e
        .lines
        .iter()
        .map(|l| one_line(&painter, l, body_font(t), t.quiet(selected), inner))
        .collect();
    let row1 = t.px(BADGE_HEIGHT);
    let row2 = name.size().y;
    let lines_height: f32 = lines.iter().map(|g| g.size().y + line_gap).sum();
    let height = 2.0 * pad + row1 + gap + row2 + gap + lines_height;
    let (rect, response) = hit(ui, Vec2::new(width, height), true);
    paint_entry(ui, t, rect, &response, t.control, selected);

    let left = rect.left() + pad;
    let mut y = rect.top() + pad;
    let badge_size = Vec2::new(badge.size().x + 2.0 * gap, row1);
    let badge_rect = Rect::from_min_size(Pos2::new(left, y), badge_size);
    painter.rect_filled(badge_rect, row1 / 2.0, t.accent);
    painter.galley(badge_rect.center() - badge.size() / 2.0, badge, t.on_accent);
    painter.galley(
        Pos2::new(badge_rect.right() + gap, y + (row1 - kind.size().y) / 2.0),
        kind,
        t.body,
    );
    if let Some((tag, color)) = tag {
        painter.galley(
            Pos2::new(
                rect.right() - pad - tag.size().x,
                y + (row1 - tag.size().y) / 2.0,
            ),
            tag,
            color,
        );
    }
    y += row1 + gap;
    painter.galley(Pos2::new(left, y), name, t.heading);
    if let Some((side, color)) = side {
        painter.galley(
            Pos2::new(
                rect.right() - pad - side.size().x,
                y + (row2 - side.size().y) / 2.0,
            ),
            side,
            color,
        );
    }
    y += row2 + gap;
    for galley in lines {
        let h = galley.size().y;
        painter.galley(Pos2::new(left, y), galley, t.heading);
        y += h + line_gap;
    }
    response
}

/// Background of a selectable card: raised to `level`, in the colour of a selection when selected,
/// and lit up on hover.
fn paint_entry(
    ui: &Ui,
    t: &PanelTheme,
    rect: Rect,
    response: &Response,
    level: Color32,
    selected: bool,
) {
    let painter = ui.painter();
    let hovered = response.hovered() && response.sense.senses_click();
    let fill = entry_fill(t, level, selected, hovered);
    painter.extend(kit::raised(t, rect, t.px(CARD_RADIUS), fill));
}

fn entry_fill(t: &PanelTheme, level: Color32, selected: bool, hovered: bool) -> Color32 {
    let fill = if selected { t.selected } else { level };
    t.lit(fill, if hovered { 1.0 } else { 0.0 })
}

/// Text on one line, cut with an ellipsis at `width`.
fn one_line(
    painter: &Painter,
    text: &str,
    font: FontId,
    color: Color32,
    width: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    job.wrap = TextWrapping::truncate_at_width(width.max(10.0));
    painter.layout_job(job)
}

/// Darkens the panel and asks for the file while lyrics files are dragged over the window.
fn drop_hint(ctx: &egui::Context, t: &PanelTheme, rect: Rect) {
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("lyrics-drop")));
    painter.rect(
        rect,
        t.px(WINDOW_RADIUS),
        with_alpha(t.base, 0.94),
        Stroke::new(t.px(2.0), t.accent),
        StrokeKind::Inside,
    );
    let below = |y: f32| rect.center() + Vec2::new(0.0, t.px(y));
    let icon = Rect::from_center_size(below(-30.0), Vec2::splat(t.px(40.0)));
    Icon::Plus.paint(&painter, icon, t.accent);
    painter.text(
        below(16.0),
        Align2::CENTER_TOP,
        "Drop to add lyrics",
        title_font(t),
        t.heading,
    );
    painter.text(
        below(48.0),
        Align2::CENTER_TOP,
        ".lrc or .txt",
        body_font(t),
        t.muted,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::keys::{key_action, Action, Keys, Open};
    use crate::player::Origin as PlayerOrigin;
    use crate::ui::scheme::{contrast, Scheme};

    #[test]
    fn cards_stay_readable_when_selected() {
        let window = Vec2::new(1920.0, 1080.0);
        let covers = [
            Color32::BLACK,
            Color32::WHITE,
            Color32::from_rgb(220, 40, 60),
            Color32::from_rgb(30, 60, 200),
            Color32::from_rgb(250, 220, 40),
            Color32::from_rgb(40, 200, 120),
        ];
        let schemes = covers.map(|c| Some(Scheme::from_art(c)));
        for scheme in schemes.into_iter().chain([None]) {
            for light in [false, true] {
                let t = PanelTheme::new(scheme.as_ref(), light, window);
                for level in [t.card, t.control] {
                    assert_ne!(entry_fill(&t, level, true, false), level);
                    for (selected, side) in [(false, 3.5), (true, 4.5)] {
                        let fill = entry_fill(&t, level, selected, true);
                        let roles = [
                            (t.heading, 7.0),
                            (t.body, 4.5),
                            (t.quiet(selected), side),
                            (t.accent, 3.5),
                            (t.warning, 3.0),
                        ];
                        for (role, min) in roles {
                            let ratio = contrast(role, fill);
                            assert!(ratio >= min, "{light} {scheme:?}: {role:?} {ratio}");
                        }
                    }
                }
            }
        }
    }

    fn song(title: &str) -> SongInfo {
        SongInfo {
            id: 1,
            file: format!("{title}.flac"),
            title: title.into(),
            artist: "Kendrick Lamar".into(),
            album: "Mr. Morale".into(),
            duration: Some(Duration::from_secs(203)),
            origin: PlayerOrigin::Mpd,
        }
    }

    fn candidate(text: &str, score: f32) -> Candidate {
        Candidate {
            provider: encore::lyrics::Provider::Lrclib,
            title: "Rich Spirit".into(),
            artist: "Kendrick Lamar".into(),
            album: String::new(),
            duration: Some(Duration::from_secs(205)),
            text: text.into(),
            lyrics: Arc::new(parse_lrc(text)),
            score,
            duration_diff: Some(Duration::from_secs(2)),
        }
    }

    fn outcome(candidates: Vec<Candidate>) -> Arc<SearchOutcome> {
        Arc::new(SearchOutcome {
            candidates,
            ..Default::default()
        })
    }

    #[test]
    fn requests_follow_the_field() {
        let mut d = Draft::new(song("Rich Spirit"));
        assert_eq!(d.song_query(), "Kendrick Lamar - Rich Spirit");
        let req = d.request();
        assert_eq!(req.query, None);
        assert_eq!(req.title, "Rich Spirit");
        assert_eq!(req.duration, Some(Duration::from_secs(203)));
        d.query = "  rich spirit  ".into();
        assert_eq!(d.request().query.as_deref(), Some("rich spirit"));
        d.query = "   ".into();
        assert_eq!(d.request().query, None);
    }

    #[test]
    fn search_outcomes_are_taken_by_token() {
        let mut d = Draft::new(song("A"));
        d.searching(4);
        assert!(d.is_searching());
        d.poll_search(&SearchState::Searching(4));
        assert!(d.is_searching());
        d.poll_search(&SearchState::Done(3, outcome(vec![])));
        assert!(d.is_searching() && d.outcome.is_none());
        d.poll_search(&SearchState::Done(
            4,
            outcome(vec![candidate("[00:01.00]a", 1.0)]),
        ));
        assert!(!d.is_searching());
        assert_eq!(d.outcome.as_ref().unwrap().candidates.len(), 1);
        d.searching(5);
        d.poll_search(&SearchState::Idle);
        assert!(!d.is_searching());
    }

    #[test]
    fn selecting_fills_the_editor_and_tracks_edits() {
        let mut d = Draft::new(song("A"));
        d.refresh_current(Some("[00:01.00]current"));
        assert_eq!(d.selection.as_ref().unwrap().entry, Entry::Current);
        assert_eq!(d.editor, "[00:01.00]current");
        // The unchanged current lyrics are not worth saving; an edit is.
        assert!(!d.can_save());
        d.editor.push_str("\n[00:02.00]more");
        assert!(d.edited() && d.can_save());
        d.reset_editor();
        assert!(!d.edited());

        d.searching(1);
        d.poll_search(&SearchState::Done(
            1,
            outcome(vec![candidate("[00:03.00]found", 0.95)]),
        ));
        d.select_result(0);
        assert_eq!(d.selection.as_ref().unwrap().entry, Entry::Result(0));
        assert_eq!(d.editor, "[00:03.00]found");
        assert!(d.can_save());
        // The current lyrics changing does not touch another selection.
        d.refresh_current(Some("[00:01.00]other"));
        assert_eq!(d.editor, "[00:03.00]found");
        // A new search keeps the selected result's text.
        d.searching(2);
        assert_eq!(d.selection.as_ref().unwrap().entry, Entry::Kept);
        assert!(d.can_save());
        d.editor = "[ar:x]\n".into();
        assert!(!d.can_save());
    }

    #[test]
    fn current_lyrics_follow_while_unedited() {
        let mut d = Draft::new(song("A"));
        d.refresh_current(Some("one"));
        d.refresh_current(Some("two"));
        assert_eq!(d.editor, "two");
        d.refresh_current(None);
        assert!(d.selection.is_none() && d.editor.is_empty());
        d.refresh_current(Some("three"));
        assert_eq!(d.editor, "three");
        d.editor = "mine".into();
        d.refresh_current(Some("four"));
        assert_eq!(d.editor, "mine");
    }

    #[test]
    fn imports_become_the_selection() {
        let mut d = Draft::new(song("A"));
        d.timing = true;
        d.import("a.lrc".into(), "[00:01.00]x".into());
        assert_eq!(d.selection.as_ref().unwrap().label, "File: a.lrc");
        assert!(d.can_save() && !d.timing);
        d.refresh_current(Some("current"));
        assert_eq!(d.editor, "[00:01.00]x");
    }

    #[test]
    fn song_changes_clear_the_panel() {
        let mut d = Draft::new(song("A"));
        d.query = "q".into();
        d.import("a.lrc".into(), "x".into());
        d.timing = true;
        assert!(!d.follow(&song("A")));
        assert_eq!(d.query, "q");
        assert!(d.follow(&song("B")));
        assert!(d.query.is_empty() && d.file.is_none() && d.selection.is_none());
        assert!(d.editor.is_empty() && d.timing);
        assert_eq!(d.song.title, "B");
    }

    #[test]
    fn labels() {
        use encore::lyrics::Provider;
        assert_eq!(
            lyrics_label(true, Origin::Cache(Provider::Lrclib)),
            "Synced (Cache (LRCLIB))"
        );
        assert_eq!(lyrics_label(false, Origin::Manual), "Plain (Manual)");
        assert_eq!(current_label(&LyricsState::NotFound, None), "No lyrics");
        assert_eq!(
            result_label(&candidate("[00:01.00]a", 1.0)),
            "LRCLIB · Synced · Rich Spirit"
        );
        assert_eq!(match_label(&candidate("a", 0.95)), "Sure match");
        assert_eq!(match_label(&candidate("a", 0.75)), "Good match");
        assert_eq!(match_label(&candidate("a", 0.2)), "Weak match");
    }

    #[test]
    fn offsets_and_lengths() {
        assert_eq!(fmt_offset(0), "0.0 s");
        assert_eq!(fmt_offset(300), "+0.3 s");
        assert_eq!(fmt_offset(-1250), "−1.25 s");
        assert_eq!(fmt_offset(-5), "−0.005 s");
        assert_eq!(nudged(59_900, 500), MAX_OFFSET_MS);
        assert_eq!(nudged(-100, -100), -200);

        let s = |n| Some(Duration::from_secs(n));
        assert_eq!(fmt_length(s(203), s(203)).as_deref(), Some("3:23"));
        assert_eq!(fmt_length(s(205), s(203)).as_deref(), Some("3:25 · +2 s"));
        assert_eq!(fmt_length(s(201), s(203)).as_deref(), Some("3:21 · −2 s"));
        assert_eq!(fmt_length(s(201), None).as_deref(), Some("3:21"));
        assert_eq!(fmt_length(None, s(1)), None);
    }

    #[test]
    fn editor_summaries() {
        assert_eq!(
            editor_summary("[00:01.00]a\n[00:02.00]\n[00:03.00]b").as_deref(),
            Some("Synced · 2 lines")
        );
        assert_eq!(editor_summary("one").as_deref(), Some("Plain · 1 line"));
        assert_eq!(editor_summary("[ar:x]\n  "), None);
    }

    #[test]
    fn sync_view_applies_or_leaves_the_editor() {
        let mut d = Draft::new(song("A"));
        d.import("a.txt".into(), "One\nTwo".into());
        assert!(d.can_sync());
        d.timing = true;
        d.start_sync();
        assert!(d.is_syncing() && !d.timing);
        let sync = d.sync.as_mut().unwrap();
        sync.session.stamp(Duration::from_millis(1500));
        // Cancel leaves the editor as it was.
        d.cancel_sync();
        assert!(!d.is_syncing());
        assert_eq!(d.editor, "One\nTwo");
        d.start_sync();
        let sync = d.sync.as_mut().unwrap();
        sync.session.stamp(Duration::from_millis(1500));
        sync.session.stamp(Duration::from_millis(3000));
        d.apply_sync();
        assert!(!d.is_syncing());
        assert_eq!(
            d.editor,
            "[length:03:23.00]\n[00:01.50]One\n[00:03.00]Two\n"
        );
        assert!(d.can_save());
        // Nothing to time in an empty editor; a new song closes the view.
        d.editor.clear();
        assert!(!d.can_sync());
        d.start_sync();
        assert!(!d.is_syncing());
        d.editor = "x".into();
        d.start_sync();
        assert!(d.follow(&song("B")));
        assert!(!d.is_syncing());
    }

    #[test]
    fn sync_keys_and_seeks() {
        assert_eq!(sync_key(Key::Space), Some(SyncKey::Stamp));
        assert_eq!(sync_key(Key::Enter), Some(SyncKey::Stamp));
        assert_eq!(sync_key(Key::Backspace), Some(SyncKey::Back));
        assert_eq!(sync_key(Key::P), Some(SyncKey::TogglePause));
        assert_eq!(sync_key(Key::G), Some(SyncKey::Gap));
        assert_eq!(sync_key(Key::Escape), Some(SyncKey::Cancel));
        assert_eq!(sync_key(Key::J), Some(SyncKey::LineDown));
        assert_eq!(sync_key(Key::ArrowDown), Some(SyncKey::LineDown));
        assert_eq!(sync_key(Key::K), Some(SyncKey::LineUp));
        assert_eq!(sync_key(Key::ArrowUp), Some(SyncKey::LineUp));
        assert_eq!(sync_key(Key::Y), None);
        let s = Duration::from_secs;
        let step = SEEK_STEP;
        assert_eq!(seek_target(s(10), step, false, None), s(7));
        assert_eq!(seek_target(s(1), step, false, None), s(0));
        assert_eq!(seek_target(s(10), step, true, Some(s(200))), s(13));
        assert_eq!(seek_target(s(10), TRANSPORT_STEP, true, None), s(15));
        assert_eq!(seek_target(s(10), TRANSPORT_STEP, false, None), s(5));
        assert_eq!(fmt_position(Duration::from_millis(62_345)), "01:02.35");
        assert_eq!(fmt_position(Duration::from_millis(62_344)), "01:02.34");
    }

    #[test]
    fn seeks_stay_within_the_song() {
        let s = Duration::from_secs;
        let ms = Duration::from_millis;
        // Forward stops short of the end, which would finish the song.
        assert_eq!(
            seek_target(s(197), TRANSPORT_STEP, true, Some(s(200))),
            s(199)
        );
        // Within the guard a step forward stays put rather than going back.
        assert_eq!(
            seek_target(ms(199_500), TRANSPORT_STEP, true, Some(s(200))),
            ms(199_500)
        );
        assert_eq!(seek_target(s(2), TRANSPORT_STEP, false, Some(s(200))), s(0));
        assert_eq!(clamp_seek(s(200), Some(s(200))), s(199));
        assert_eq!(clamp_seek(s(50), Some(s(200))), s(50));
        assert_eq!(clamp_seek(s(500), None), s(500));
        assert_eq!(clamp_seek(s(5), Some(ms(500))), s(0));
    }

    #[test]
    fn seeks_show_their_target_until_the_player_reports_it() {
        let ms = Duration::from_millis;
        // Paused: the target until the player is there.
        assert_eq!(
            pending_position(ms(10_000), false, ms(30_000), ms(50)),
            Some(ms(30_000))
        );
        assert_eq!(
            pending_position(ms(30_000), false, ms(30_000), ms(50)),
            None
        );
        // Playing: the target moves on with time.
        assert_eq!(
            pending_position(ms(10_000), true, ms(30_000), ms(200)),
            Some(ms(30_200))
        );
        assert_eq!(
            pending_position(ms(30_150), true, ms(30_000), ms(200)),
            None
        );
        // A seek the player never reports is let go.
        assert_eq!(
            pending_position(ms(10_000), false, ms(30_000), ms(1_500)),
            None
        );
        assert_eq!(fmt_clock(ms(62_345)), "1:02.35");
        assert_eq!(fmt_clock(ms(5_004)), "0:05.00");
        assert_eq!(fmt_clock(ms(600_000)), "10:00.00");
    }

    #[test]
    fn playback_keys_by_view() {
        use PlaybackKey::*;
        let none = Modifiers::NONE;
        let alt = Modifiers::ALT;
        for typing in [false, true] {
            // Alt works whether or not a text field has the keyboard.
            assert_eq!(playback_key(Key::ArrowLeft, alt, typing), Some(SeekBack));
            assert_eq!(
                playback_key(Key::ArrowRight, alt, typing),
                Some(SeekForward)
            );
            assert_eq!(playback_key(Key::P, alt, typing), Some(TogglePause));
            // Other combinations are left alone: Shift selects, Ctrl moves by word.
            for m in [Modifiers::SHIFT, Modifiers::CTRL, Modifiers::COMMAND] {
                assert_eq!(playback_key(Key::ArrowLeft, m, typing), None, "{m:?}");
                assert_eq!(playback_key(Key::P, m, typing), None, "{m:?}");
            }
            assert_eq!(playback_key(Key::Y, alt, typing), None);
            assert_eq!(playback_key(Key::Space, none, typing), None);
        }
        // Without Alt they act only while no text field has the keyboard.
        assert_eq!(playback_key(Key::ArrowLeft, none, false), Some(SeekBack));
        assert_eq!(
            playback_key(Key::ArrowRight, none, false),
            Some(SeekForward)
        );
        assert_eq!(playback_key(Key::P, none, false), Some(TogglePause));
        for key in [Key::ArrowLeft, Key::ArrowRight, Key::P] {
            assert_eq!(playback_key(key, none, true), None, "{key:?}");
        }
        // The sync view has its own keys and steps.
        assert_eq!(sync_key(Key::ArrowLeft), Some(SyncKey::SeekBack));
        assert_eq!(sync_key(Key::ArrowRight), Some(SyncKey::SeekForward));
        assert_eq!(sync_key(Key::P), Some(SyncKey::TogglePause));
        assert!(SEEK_STEP < TRANSPORT_STEP);
    }

    #[test]
    fn sync_keys_leave_the_input_and_only_line_moves_repeat() {
        let press = |key, repeat, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers,
        };
        let none = Modifiers::NONE;
        let mut events = vec![
            press(Key::J, false, none),
            press(Key::J, true, none),
            press(Key::ArrowDown, true, none),
            press(Key::K, true, none),
            press(Key::ArrowUp, true, none),
            Event::Key {
                key: Key::J,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: none,
            },
        ];
        assert_eq!(
            take_sync_keys(&mut events),
            vec![
                SyncKey::LineDown,
                SyncKey::LineDown,
                SyncKey::LineDown,
                SyncKey::LineUp,
                SyncKey::LineUp,
            ]
        );
        assert!(events.is_empty());
        // Every other key acts once per press, and its repeats are still taken.
        for key in [
            Key::Space,
            Key::Enter,
            Key::Backspace,
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::P,
            Key::G,
            Key::Escape,
        ] {
            let mut events = vec![press(key, true, none)];
            assert_eq!(take_sync_keys(&mut events), vec![], "{key:?}");
            assert!(events.is_empty(), "{key:?}");
        }
        // Keys of other views stay in the input, as do the view's keys with Ctrl or Alt.
        let mut events = vec![
            press(Key::Y, false, none),
            press(Key::J, false, Modifiers::CTRL),
            press(Key::ArrowDown, false, Modifiers::ALT),
        ];
        assert_eq!(take_sync_keys(&mut events), vec![]);
        assert_eq!(events.len(), 3);
    }

    const LRC: &str = "[00:01.00]Lanterns over water\n[00:02.00]Paper boats are leaving\n\
        [00:03.00]Sing the harbour home\n[00:04.00]Every window burning\n";
    const PASTED: &str = "[Verse 1: Ana]\nLanterns over water\nPaper boats are leaving\n\
        [Chorus: Bo]\nSing the harbour home\nEvery window burning\n";

    fn pastes(texts: &[&str]) -> Vec<Event> {
        texts.iter().map(|t| Event::Paste((*t).into())).collect()
    }

    #[test]
    fn only_a_requested_paste_is_taken() {
        let mut d = Draft::new(song("A"));
        // Not asked for: it stays.
        let mut events = pastes(&["mine"]);
        assert_eq!(d.take_paste(&mut events, 10.0), None);
        assert_eq!(events, pastes(&["mine"]));
        assert_eq!(d.paste_wait(10.0), None);

        // Asked for: the first of two is taken and the other input stays.
        assert!(d.request_paste(10.0));
        assert_eq!(d.paste_wait(10.5), Some(Duration::from_millis(1500)));
        let mut events = vec![Event::Text("x".into())];
        assert_eq!(d.take_paste(&mut events, 10.5), None);
        assert_eq!(events.len(), 1);
        events.extend(pastes(&["first", "second"]));
        let taken = d.take_paste(&mut events, 11.9);
        assert_eq!(taken, Some((song("A").lyrics_key(), "first".into())));
        assert_eq!(
            events,
            [Event::Text("x".into()), Event::Paste("second".into())]
        );
        assert!(d.error.is_none());

        // The request is answered: the next one stays, and no error follows.
        assert_eq!(d.take_paste(&mut events, 20.0), None);
        assert_eq!(events.len(), 2);
        assert!(d.error.is_none());
    }

    #[test]
    fn a_request_ends_after_two_seconds() {
        let mut d = Draft::new(song("A"));
        assert!(d.request_paste(10.0));
        // Asking again meanwhile neither asks twice nor extends the wait.
        assert!(!d.request_paste(11.0));
        assert_eq!(d.take_paste(&mut vec![], 11.99), None);
        assert!(d.error.is_none());
        let mut events = pastes(&["late"]);
        assert_eq!(d.take_paste(&mut events, 12.0), None);
        assert_eq!(events, pastes(&["late"]));
        assert_eq!(
            d.error.as_deref(),
            Some("There is no text on the clipboard")
        );
        assert_eq!(d.paste_wait(12.0), None);
        assert!(d.request_paste(12.0));
    }

    #[test]
    fn a_song_change_forgets_the_request() {
        let mut d = Draft::new(song("A"));
        d.request_paste(10.0);
        assert!(!d.follow(&song("A")));
        assert!(d.paste_wait(10.0).is_some());
        assert!(d.follow(&song("B")));
        let mut events = pastes(&["for A"]);
        assert_eq!(d.take_paste(&mut events, 10.1), None);
        assert_eq!(events, pastes(&["for A"]));
        assert_eq!(d.take_paste(&mut vec![], 13.0), None);
        assert!(d.error.is_none());
    }

    #[test]
    fn performer_texts() {
        use encore::lyrics::PasteError;
        let found = |text: &str| LyricsState::Found(Arc::new(parse_lrc(text)));
        let singers = |pasted: &str| Singers::from_pasted(pasted, &parse_lrc(LRC)).unwrap();
        let label = |s: Option<&Singers>| performers_label(&found(LRC), s);
        assert_eq!(label(None).unwrap(), "Signed by the song's artist");
        let one = singers(&format!("[Verse: Ana]\n{}", PASTED.replace('[', "(")));
        assert_eq!(label(Some(&one)).unwrap(), "Performers: Ana");
        assert_eq!(performers_summary(&one), "1 section · Ana");
        let many = singers(
            "[A: Ana]\nLanterns over water\n[B: Bo & Cy]\nPaper boats are leaving\n\
             [C: Ana]\nSing the harbour home\n[D: Dee]\nEvery window burning",
        );
        assert_eq!(label(Some(&many)).unwrap(), "Performers: Ana, Bo & Cy, Dee");
        assert_eq!(performers_summary(&many), "4 sections · Ana, Bo & Cy, Dee");

        // Lyrics without times, and none at all, have no row.
        for state in [
            found("Lanterns over water"),
            LyricsState::Loading,
            LyricsState::NotFound,
        ] {
            assert_eq!(performers_label(&state, None), None);
        }

        for (error, text) in [
            (
                SaveError::Paste(PasteError::NotSynced),
                "These lyrics have no times",
            ),
            (
                SaveError::Paste(PasteError::TooLong),
                "The pasted text is too long",
            ),
            (
                SaveError::Paste(PasteError::NoHeadings),
                "No headings like [Verse 1: Name] in the pasted text",
            ),
            (
                SaveError::Paste(PasteError::NoNames),
                "The headings name no performers",
            ),
            (
                SaveError::Paste(PasteError::OtherSong),
                "The pasted lyrics are not this song's",
            ),
            (SaveError::NoLyrics, "The song has no lyrics yet"),
            (
                SaveError::Io(std::io::Error::other("disk full")),
                "Couldn't save the performers: disk full",
            ),
        ] {
            assert_eq!(performers_error(&error), text);
        }
    }

    /// The panel in an egui context without a window, drawn frame by frame at set times.
    struct Bench {
        ctx: egui::Context,
        panel: LyricsPanel,
        provider: LyricsProvider,
        toasts: super::super::toasts::Toasts,
        dir: std::path::PathBuf,
        /// The playback position, while the song is playing.
        elapsed: Option<Duration>,
        keys: Keys,
    }

    /// What a frame drew and asked for.
    struct Drawn {
        /// Every text with its place.
        texts: Vec<(String, Rect)>,
        asked: bool,
        repaint: Duration,
        /// What the frame's keys do in the app.
        actions: Vec<Action>,
    }

    impl Drawn {
        fn find(&self, text: &str) -> Option<Rect> {
            self.texts.iter().find(|(t, _)| t == text).map(|(_, r)| *r)
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Bench {
        /// The panel for song "A"; songs "A" and "B" have the same synced lyrics.
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("encore-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let config = encore::lyrics::LyricsConfig {
                music_dir: None,
                local_dir: dir.join("local"),
                manual_dir: dir.join("manual"),
                cache_dir: None,
                online: false,
            };
            let provider = LyricsProvider::new(config, Box::new(|| {}));
            for title in ["A", "B"] {
                let key = song(title).lyrics_key();
                provider.save_override(&key, LRC).unwrap();
            }
            let ctx = egui::Context::default();
            crate::ui::install_fonts(&ctx);
            let mut bench = Self {
                ctx,
                panel: LyricsPanel::new(song("A"), false, Arc::new(|| {})),
                provider,
                toasts: Default::default(),
                dir,
                elapsed: None,
                keys: Keys::default(),
            };
            // The first frame only measures the panel.
            bench.frame(0.0, vec![]);
            bench
        }

        fn frame(&mut self, time: f64, events: Vec<Event>) -> Drawn {
            self.frame_in(Vec2::new(1400.0, 1000.0), time, events)
        }

        /// A frame in a window of size `window`.
        fn frame_in(&mut self, window: Vec2, time: f64, events: Vec<Event>) -> Drawn {
            let theme = PanelTheme::new(None, false, window);
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, window)),
                time: Some(time),
                events,
                ..Default::default()
            };
            self.keys.hook(&self.ctx, &mut input);
            let mut actions = vec![];
            let mut output = self.ctx.run_ui(input, |ui| {
                let open = Open {
                    lyrics: true,
                    syncing: self.panel.is_syncing(),
                    typing: self.keys.typing(),
                    song: true,
                    ..Default::default()
                };
                let presses = ui.input(|i| self.keys.presses(&i.events));
                actions.extend(presses.into_iter().filter_map(|p| key_action(p, open)));
                let env = Env {
                    provider: &self.provider,
                    elapsed: self.elapsed,
                    dock_right: false,
                    lyrics_visible: true,
                    playing: false,
                    typing: self.keys.typing(),
                };
                let ctx = ui.ctx().clone();
                let out = self.panel.show(&ctx, &theme, &Material::default(), &env);
                for toast in out.toasts {
                    self.toasts.push(toast);
                }
                self.toasts.show(&ctx, &theme, None);
            });
            output.textures_delta.clear();
            let root = &output.viewport_output[&egui::ViewportId::ROOT];
            Drawn {
                texts: output
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) => Some((
                            t.galley.text().to_owned(),
                            Rect::from_min_size(t.pos, t.galley.size()),
                        )),
                        _ => None,
                    })
                    .collect(),
                asked: root.commands.contains(&egui::ViewportCommand::RequestPaste),
                repaint: root.repaint_delay,
                actions,
            }
        }

        /// Clicks the middle of `text` and returns the frame of the release.
        fn click(&mut self, time: f64, text: &str) -> Drawn {
            let pos = self.frame(time, vec![]).find(text).expect(text).center();
            let button = |pressed| Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(time, vec![Event::PointerMoved(pos)]);
            self.frame(time, vec![button(true)]);
            self.frame(time, vec![button(false)])
        }

        /// Gives the text field `id` the keyboard, with the cursor in it.
        fn focus(&mut self, time: f64, id: &'static str) {
            self.ctx.memory_mut(|m| m.request_focus(Id::unique(id)));
            self.frame(time, vec![]);
            self.frame(time, vec![]);
        }

        fn singers(&self, title: &str) -> Option<Vec<String>> {
            let info = self.provider.info(&song(title).lyrics_key())?;
            let singers = info.singers.as_ref()?;
            Some(singers.names().into_iter().map(str::to_owned).collect())
        }
    }

    const EDITOR: &str = "lyrics-editor-text";
    const SEARCH: &str = "lyrics-search-field";

    #[test]
    fn the_answer_is_saved_and_other_pastes_reach_the_text_fields() {
        let mut b = Bench::new("paste-fields");
        // Before any request.
        b.focus(1.0, SEARCH);
        b.frame(1.0, pastes(&["one "]));
        assert_eq!(b.panel.draft.query, "one ");
        b.focus(1.0, EDITOR);
        b.frame(1.0, pastes(&["two "]));
        assert!(b.panel.draft.editor.contains("two "));
        assert_eq!(b.singers("A"), None);

        // The answer is saved and reaches neither field, even one that has the keyboard.
        let before = b.panel.draft.editor.clone();
        b.panel.draft.error = Some("An earlier error".into());
        assert!(b.click(2.0, "Paste performers").asked);
        b.focus(2.1, EDITOR);
        b.frame(2.2, pastes(&[PASTED]));
        assert_eq!(b.panel.draft.editor, before);
        assert_eq!(b.singers("A").unwrap(), ["Ana", "Bo"]);
        assert!(b.panel.draft.error.is_none());
        b.frame(2.3, vec![]);
        let drawn = b.frame(2.6, vec![]);
        for text in [
            "Performers saved",
            "2 sections · Ana, Bo",
            "Performers: Ana, Bo",
        ] {
            assert!(drawn.find(text).is_some(), "{text}");
        }

        // After the answer, still within the two seconds.
        b.frame(2.7, pastes(&["three "]));
        assert!(b.panel.draft.editor.contains("three "));
        b.focus(2.8, SEARCH);
        b.frame(2.8, pastes(&["four "]));
        assert!(b.panel.draft.query.contains("four "));

        // After a request that nothing answered.
        assert!(b.click(10.0, "Paste again").asked);
        b.focus(10.1, EDITOR);
        b.frame(12.0, pastes(&["five "]));
        assert!(b.panel.draft.editor.contains("five "));
        b.focus(12.1, SEARCH);
        b.frame(12.1, pastes(&["six "]));
        assert!(b.panel.draft.query.contains("six "));
        assert_eq!(b.singers("A").unwrap(), ["Ana", "Bo"]);
    }

    fn press(key: Key) -> Vec<Event> {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        vec![event(true), event(false)]
    }

    #[test]
    fn escape_leaves_a_text_field_before_it_closes_the_panel() {
        for field in [SEARCH, EDITOR] {
            let mut b = Bench::new("escape");
            b.focus(1.0, field);
            assert!(b.ctx.text_edit_focused(), "{field}");
            assert_eq!(b.frame(1.1, press(Key::Escape)).actions, [], "{field}");
            assert!(!b.ctx.text_edit_focused(), "{field}");
            let actions = b.frame(1.2, press(Key::Escape)).actions;
            assert_eq!(actions, [Action::CloseLyricsPanel], "{field}");
        }
    }

    #[test]
    fn tab_stays_out_of_the_text_fields_and_fullscreen_works_in_them() {
        for field in [SEARCH, EDITOR] {
            let mut b = Bench::new("tab");
            b.focus(1.0, field);
            let before = (b.panel.draft.query.clone(), b.panel.draft.editor.clone());
            assert_eq!(b.frame(1.1, press(Key::Tab)).actions, [], "{field}");
            b.frame(1.2, vec![]);
            let focused = b.ctx.memory(|m| m.focused());
            assert_eq!(focused, Some(Id::unique(field)));
            assert_eq!(
                before,
                (b.panel.draft.query.clone(), b.panel.draft.editor.clone())
            );
            let actions = b.frame(1.3, press(Key::F11)).actions;
            assert_eq!(actions, [Action::Fullscreen], "{field}");
        }
    }

    #[test]
    fn an_unanswered_request_wakes_the_panel_for_its_error() {
        let mut b = Bench::new("paste-wait");
        // Lets the opening animations end, so that nothing else asks for frames.
        for i in 0..10 {
            b.frame(f64::from(i), vec![]);
        }
        b.click(20.0, "Paste performers");
        for _ in 0..5 {
            b.frame(20.5, vec![]);
        }
        let idle = b.frame(21.0, vec![]);
        assert!(idle.find(NO_CLIPBOARD_TEXT).is_none());
        let wait = idle.repaint.as_secs_f64();
        assert!((0.5..=1.0).contains(&wait), "{wait}");
        assert!(b.frame(22.0, vec![]).find(NO_CLIPBOARD_TEXT).is_some());
        assert_eq!(b.panel.draft.paste_wait(22.0), None);
    }

    #[test]
    fn a_refused_text_keeps_the_saved_performers() {
        let mut b = Bench::new("paste-refused");
        b.click(1.0, "Paste performers");
        b.frame(1.1, pastes(&[PASTED]));
        b.click(2.0, "Paste again");
        let text = "Lanterns over water";
        let drawn = b.frame(2.1, pastes(&[text]));
        let error = "No headings like [Verse 1: Name] in the pasted text";
        assert!(drawn.find(error).is_some());
        assert_eq!(b.singers("A").unwrap(), ["Ana", "Bo"]);

        // Removing them leaves the lyrics, and the row offers to paste.
        b.click(3.0, "Remove");
        assert_eq!(b.singers("A"), None);
        b.frame(3.1, vec![]);
        let drawn = b.frame(3.5, vec![]);
        for text in [
            "Performers removed",
            "Signed by the song's artist",
            "Paste performers",
        ] {
            assert!(drawn.find(text).is_some(), "{text}");
        }
        assert!(drawn.find(error).is_none() && drawn.find("Remove").is_none());
        let key = song("A").lyrics_key();
        assert!(matches!(b.provider.get(&key), LyricsState::Found(_)));
    }

    #[test]
    fn an_answer_is_never_saved_for_another_song() {
        let mut b = Bench::new("paste-song");
        b.click(1.0, "Paste performers");
        b.panel.follow(&song("B"));
        b.frame(1.1, pastes(&[PASTED]));
        assert_eq!((b.singers("A"), b.singers("B")), (None, None));
        let drawn = b.frame(4.0, vec![]);
        assert!(drawn.find(NO_CLIPBOARD_TEXT).is_none());
    }

    #[test]
    fn an_answer_is_saved_in_every_view() {
        for (tag, sync) in [("paste-timing", false), ("paste-sync", true)] {
            let mut b = Bench::new(tag);
            b.click(1.0, "Paste performers");
            if sync {
                b.panel.draft.start_sync();
            } else {
                b.panel.draft.timing = true;
            }
            b.frame(1.1, pastes(&[PASTED]));
            assert_eq!(b.singers("A").unwrap(), ["Ana", "Bo"], "{tag}");
            assert_eq!(b.panel.is_syncing(), sync);
        }
    }

    #[test]
    fn the_performers_leave_the_card_clickable() {
        let mut b = Bench::new("paste-card");
        b.panel.draft.import("a.lrc".into(), "[00:01.00]x".into());
        b.click(1.0, "Paste performers");
        assert!(b.panel.draft.is_selected(Entry::File));
        b.click(2.0, "Signed by the song's artist");
        assert!(b.panel.draft.is_selected(Entry::Current));
    }

    #[test]
    fn a_window_twice_as_large_has_everything_twice_as_large() {
        for view in ["editor", "timing", "sync"] {
            let texts = |window: Vec2| {
                let mut b = Bench::new("scale");
                b.elapsed = Some(Duration::from_millis(2500));
                match view {
                    "timing" => b.panel.draft.timing = true,
                    "sync" => b.panel.draft.start_sync(),
                    _ => {}
                }
                for i in 0..5 {
                    b.frame_in(window, f64::from(i), vec![]);
                }
                b.frame_in(window, 9.0, vec![]).texts
            };
            let small = texts(Vec2::new(1920.0, 1080.0));
            let large = texts(Vec2::new(3840.0, 2160.0));
            assert_eq!(small.len(), large.len(), "{view}");
            for ((text, a), (_, b)) in small.iter().zip(&large) {
                // Laid out off the screen first, only for its size.
                if a.left() < 0.0 {
                    continue;
                }
                // Whole pixels and the hinting of the font leave small differences.
                let off = b.center() - 2.0 * a.center().to_vec2();
                assert!(off.to_vec2().length() < 6.0, "{view} {text} {off:?}");
                let taller = b.height() - 2.0 * a.height();
                let lines = text.lines().count().max(1) as f32;
                assert!(taller.abs() < 3.0 * lines, "{view} {text} {taller}");
            }
        }
    }

    #[test]
    fn the_timing_steps_and_reset_share_a_line_at_every_scale() {
        for step in 0..=27 {
            let window = Vec2::new(16.0, 9.0) * (120.0 + 4.7 * step as f32);
            let mut b = Bench::new("steps");
            b.panel.draft.timing = true;
            for i in 0..5 {
                b.frame_in(window, f64::from(i), vec![]);
            }
            let texts = b.frame_in(window, 9.0, vec![]).texts;
            let line = |text: &str| {
                let found = texts.iter().find(|(t, r)| t == text && r.left() >= 0.0);
                found.expect(text).1.center().y
            };
            assert!((line("Reset") - line("+0.5 s")).abs() < 1.0, "{window:?}");
        }
    }

    #[test]
    fn everything_is_on_the_layout_grid_at_every_scale() {
        let windows = (0..=9).map(|i| Vec2::new(16.0, 9.0) * (120.0 + 14.1 * i as f32));
        for window in windows.chain([Vec2::new(909.3, 998.7)]) {
            for view in ["editor", "timing", "sync"] {
                let mut b = Bench::new("grid");
                b.elapsed = Some(Duration::from_millis(2500));
                match view {
                    "timing" => b.panel.draft.timing = true,
                    "sync" => b.panel.draft.start_sync(),
                    _ => {}
                }
                for i in 0..3 {
                    // What egui writes over a widget that is off its grid.
                    let texts = b.frame_in(window, f64::from(i), vec![]).texts;
                    let off = texts.iter().find(|(text, _)| text == "Unaligned");
                    assert!(off.is_none(), "{view} {window:?} {off:?}");
                }
            }
        }
    }

    #[test]
    fn the_timing_view_says_why_lyrics_cannot_be_stretched() {
        let (hint, why) = (
            "For a sped-up or slowed version of the song",
            "The lyrics have no [length:] tag",
        );
        for tagged in [true, false] {
            let mut b = Bench::new("stretch");
            let duration = song("A").duration.expect("length").as_secs();
            let tag = format!("[length:{}:{:02}]\n", duration / 60, duration % 60);
            let text = if tagged { tag + LRC } else { LRC.to_owned() };
            let key = song("A").lyrics_key();
            b.provider.save_override(&key, &text).unwrap();
            b.panel.draft.timing = true;
            let drawn = b.frame(1.0, vec![]);
            assert_eq!(drawn.find(hint).is_some(), tagged);
            assert_eq!(drawn.find(why).is_some(), !tagged);
            // The whole row is the switch, but only when there is something to stretch.
            b.click(2.0, "Stretch to song length");
            let info = b.provider.info(&key).expect("lyrics");
            assert_eq!(info.adjustments.stretch, tagged);
        }
    }

    #[test]
    fn stretch_needs_a_length_tag() {
        let info = |synced, length: Option<u64>, can_stretch| LyricsInfo {
            origin: Origin::Manual,
            synced,
            text: Arc::from(""),
            adjustments: Adjustments::default(),
            length: length.map(Duration::from_secs),
            can_stretch,
            singers: None,
        };
        let d = Some(Duration::from_secs(200));
        assert_eq!(stretch_blocker(Some(&info(true, Some(200), true)), d), None);
        assert!(stretch_blocker(None, d).is_some());
        assert_eq!(
            stretch_blocker(Some(&info(false, None, false)), d),
            Some("Only synced lyrics can be stretched")
        );
        assert_eq!(
            stretch_blocker(Some(&info(true, None, false)), d),
            Some("The lyrics have no [length:] tag")
        );
        assert_eq!(
            stretch_blocker(Some(&info(true, Some(200), false)), None),
            Some("The song's length is unknown")
        );
    }
}

#[cfg(test)]
mod snapshot {
    use encore::lyrics::search::{self, ProviderError};
    use encore::lyrics::{sources, LyricsConfig, Provider};

    use super::*;
    use crate::art;
    use crate::config::{LyricsAlign, LyricsFlow, LyricsWriting};
    use crate::export::render::Renderer;
    use crate::player::{Origin as PlayerOrigin, PlayState, PlayerState};
    use crate::ui::panel_theme::{is_light, theme_named};
    use crate::ui::toasts::Toasts;
    use crate::ui::{classic, ArtView, View};

    const LRC: &str = "[ar:Kendrick Lamar]\n[al:Mr. Morale & The Big Steppers]\n[ti:Rich Spirit]\n\
        [length:03:23.20]\n[00:06.49]Takin' my baby to school, then I pray for her\n\
        [00:08.68]'Cause you bitches ain't never been cool, writin' testament\n\
        [00:11.27]Paintin' pictures, put me in the Louvre, that's a definite\n\
        [00:13.65]Universal shift, I'm in a groove and celebrity do not mean integrity\n\
        [00:17.60]I'm a good man, shakin' hand, firm grip rule\n\
        [00:21.10]Now I'm on a rich spirit\n[00:24.30]Rich spirit\n\
        [00:27.90]Can't nobody tell me nothin'\n[00:31.40]Rich spirit, rich spirit\n\
        [00:35.00]I'm on a rich spirit\n";

    fn candidate(
        provider: Provider,
        title: &str,
        artist: &str,
        secs: u64,
        synced: bool,
        score: f32,
    ) -> Candidate {
        let text = if synced {
            LRC.to_owned()
        } else {
            LRC.lines()
                .filter_map(|l| l.split_once(']').map(|(_, t)| t))
                .filter(|t| !t.contains(':') || t.contains(' '))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let duration = Duration::from_secs(secs);
        Candidate {
            provider,
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            duration: Some(duration),
            lyrics: Arc::new(parse_lrc(&text)),
            text,
            score,
            duration_diff: Some(duration.abs_diff(Duration::from_secs(203))),
        }
    }

    /// Renders the lyrics manager over the Classic layout to the PNG named by
    /// `ENCORE_LYRICS_PANEL_SNAPSHOT`, or `lyrics-panel.png` in the temp folder.
    /// `ENCORE_LYRICS_PANEL_STATE` picks what it shows: `results` (default), `searching`,
    /// `empty`, `offline`, `failed`, `file`, `timing`, `drop`, `live` for a real search, or the
    /// sync view: `sync` (plain lyrics, nothing stamped), `sync-half` (half the lines stamped)
    /// or `sync-warn` (a line earlier than the one before). `performers`, `performers-many`
    /// (many long names) and `performers-error` (a refused text) paste performers for the
    /// lyrics, `performers-timing` shows them in the timing view and `performers-confirm`
    /// asks to remove the saved lyrics.
    /// `ENCORE_LYRICS_PANEL_SIZE=<width>x<height>` sets the size, 1920x1080 by default.
    /// `ENCORE_LYRICS_PANEL_COVER=<image file>` or `ENCORE_LYRICS_PANEL_SONG=<MPD file>` gives the
    /// art, `ENCORE_LYRICS_PANEL_THEME=dark|light|cover` picks the theme, and
    /// `ENCORE_LYRICS_PANEL_TITLE` / `_ARTIST` / `_SECS` describe the song.
    #[test]
    #[ignore = "needs a GPU"]
    fn panel_snapshot() {
        let env = |name: &str| std::env::var(format!("ENCORE_LYRICS_PANEL_{name}")).ok();
        let out = env("SNAPSHOT")
            .map_or_else(|| std::env::temp_dir().join("lyrics-panel.png"), Into::into);
        let state = env("STATE").unwrap_or_else(|| "results".into());
        let song = SongInfo {
            id: 1,
            file: env("SONG").unwrap_or_else(|| "x.flac".into()),
            title: env("TITLE").unwrap_or_else(|| "Rich Spirit".into()),
            artist: env("ARTIST").unwrap_or_else(|| "Kendrick Lamar".into()),
            album: "Mr. Morale & The Big Steppers".into(),
            duration: Some(Duration::from_secs(
                env("SECS").and_then(|s| s.parse().ok()).unwrap_or(203),
            )),
            origin: PlayerOrigin::Mpd,
        };
        let key = song.lyrics_key();

        let dir = std::env::temp_dir().join(format!("encore-lyrics-panel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = dir.join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(
            cache.join(format!("{}.lrc", sources::cache_key(&key))),
            format!("[source:lrclib]\n{LRC}"),
        )
        .unwrap();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let tx = std::sync::Mutex::new(tx);
        let provider = LyricsProvider::new(
            LyricsConfig {
                music_dir: None,
                local_dir: dir.join("local"),
                manual_dir: dir.join("local/manual"),
                cache_dir: Some(cache),
                online: false,
            },
            Box::new(move || {
                let _ = tx.lock().unwrap().send(());
            }),
        );
        provider.request(&key);
        rx.recv_timeout(Duration::from_secs(5)).unwrap();

        let mut panel = LyricsPanel::new(song.clone(), state != "offline", Arc::new(|| {}));
        let d = &mut panel.draft;
        match state.as_str() {
            "searching" => {
                // A real search, still waiting on the network while the frames render.
                d.query = d.song_query();
                let token = panel.searcher.search(d.request());
                panel.draft.searching(token);
            }
            "empty" | "offline" => {}
            "failed" => {
                d.outcome = Some(Arc::new(SearchOutcome {
                    failures: vec![
                        ProviderError {
                            provider: Provider::Lrclib,
                            message: "timeout: global".into(),
                        },
                        ProviderError {
                            provider: Provider::Kugou,
                            message: "io: Connection refused".into(),
                        },
                    ],
                    ..Default::default()
                }));
            }
            "timing" => {
                provider
                    .set_adjustments(
                        &key,
                        Adjustments {
                            offset_ms: 300,
                            stretch: false,
                        },
                    )
                    .unwrap();
                d.timing = true;
            }
            "sync" | "sync-half" | "sync-warn" => {
                let plain: Vec<&str> = LRC
                    .lines()
                    .filter_map(|l| l.split_once(']').map(|(_, t)| t))
                    .filter(|t| !t.is_empty() && (!t.contains(':') || t.contains(' ')))
                    .collect();
                let mut text = plain[..5].join("\n");
                text.push_str("\n\n");
                text.push_str(&plain[5..].join("\n"));
                d.import("Rich Spirit.txt".into(), text);
                d.start_sync();
                if state != "sync" {
                    let session = &mut d.sync.as_mut().unwrap().session;
                    for ms in [6490, 8680, 11_270, 13_650, 17_600, 21_100] {
                        session.stamp(Duration::from_millis(ms));
                    }
                    if state == "sync-warn" {
                        session.doc.set(2, Some(Duration::from_millis(5000)));
                    }
                }
            }
            "live" => {
                let agent = sources::new_agent();
                d.outcome = Some(Arc::new(search::search(&agent, &d.request())));
            }
            _ => {
                d.outcome = Some(Arc::new(SearchOutcome {
                    candidates: vec![
                        candidate(
                            Provider::Lrclib,
                            "Rich Spirit",
                            "Kendrick Lamar",
                            203,
                            true,
                            1.0,
                        ),
                        candidate(
                            Provider::Kugou,
                            "Rich Spirit",
                            "Kendrick Lamar",
                            205,
                            true,
                            0.97,
                        ),
                        candidate(
                            Provider::Lrclib,
                            "Rich Spirit",
                            "Kendrick Lamar",
                            203,
                            false,
                            1.0,
                        ),
                        candidate(
                            Provider::Kugou,
                            "Rich Spirit (Sped Up)",
                            "Kendrick Lamar",
                            162,
                            true,
                            0.82,
                        ),
                        candidate(Provider::Kugou, "Spirit", "Beyoncé", 271, true, 0.4),
                    ],
                    failures: vec![],
                    instrumental: false,
                }));
                if state == "file" || state == "drop" {
                    d.import("Kendrick Lamar - Rich Spirit.lrc".into(), LRC.into());
                } else {
                    d.select_result(1);
                    d.editor.push_str("[00:38.50]Edited line\n");
                }
            }
        }

        if state.starts_with("performers") {
            let names: &[&str] = match state.as_str() {
                "performers-error" => &[],
                "performers-many" => &[
                    "Anastasia Winterbourne-Castellanos & Bo",
                    "The Northern Harbour Community Choir",
                    "Maximiliana of the Seven Lanterns",
                    "Bo",
                    "Ana",
                ],
                _ => &["Ana", "Bo"],
            };
            let mut pasted = String::new();
            for (i, line) in preview_lines(&parse_lrc(LRC), usize::MAX)
                .iter()
                .enumerate()
            {
                if let Some(name) = names.get(i / 2).filter(|_| i % 2 == 0) {
                    pasted.push_str(&format!("[Verse: {name}]\n"));
                }
                pasted.push_str(line);
                pasted.push('\n');
            }
            match provider.save_singers(&key, &pasted) {
                Ok(_) => assert!(!names.is_empty()),
                Err(e) => panel.draft.error = Some(performers_error(&e)),
            }
            panel.draft.timing = state == "performers-timing";
            if state == "performers-confirm" {
                provider.save_override(&key, LRC).unwrap();
                panel.draft.confirm_delete = true;
            }
        }

        let elapsed = Duration::from_secs(22);
        let player = PlayerState::snapshot(song.clone(), elapsed, PlayState::Playing);
        let (w, h): (u32, u32) = env("SIZE").map_or((1920, 1080), |size| {
            let (w, h) = size.split_once('x').expect("<width>x<height>");
            (w.parse().expect("width"), h.parse().expect("height"))
        });
        let mut r = Renderer::new([w, h]).expect("renderer");
        let cover = env("COVER").map(|path| {
            let cover = image::open(path).expect("cover");
            art::upload(r.ctx(), &song.file, art::cover_images(cover, None))
        });
        let art = cover.or_else(|| {
            env("SONG")?;
            let images = art::load_art_images(&crate::config::Config::from_env(), &song);
            Some(art::upload(r.ctx(), &song.file, images))
        });
        let art = ArtView {
            current: art.as_ref(),
            previous: None,
            fade: 1.0,
            artist_colours: false,
            switch: None,
        };
        let material = Material::new(art, true);
        let light = is_light(theme_named("ENCORE_LYRICS_PANEL_THEME"), &art);
        let window = Vec2::new(w as f32, h as f32);
        let theme = PanelTheme::new(material.scheme().as_ref(), light, window);
        let mut toasts = Toasts::default();
        let mut pixels = Vec::new();
        for i in 0..20 {
            let px = r
                .render_frame(f64::from(i) / 30.0, 1.0 / 30.0, |ui| {
                    let view = View {
                        player: &player,
                        art,
                        next_cover: None,
                        artist_bg: false,
                        show_clock: false,
                        lyrics_enabled: true,
                        lyrics: panel
                            .preview()
                            .map_or_else(|| provider.get(&key), LyricsState::Found),
                        singers: None,
                        notes: None,
                        notes_missing: false,
                        now: chrono::Local::now(),
                        capture: false,
                        motion: false,
                        tint: true,
                        skip_buttons: true,
                        lyrics_align: LyricsAlign::Right,
                        lyrics_flow: LyricsFlow::Stacked,
                        lyrics_writing: LyricsWriting::Ahead,
                        sizes: Default::default(),
                        up_next_size: 1.0,
                    };
                    classic::draw(ui, &view);
                    let ctx = ui.ctx().clone();
                    let out = panel.show(
                        &ctx,
                        &theme,
                        &material,
                        &Env {
                            provider: &provider,
                            elapsed: Some(elapsed),
                            dock_right: false,
                            lyrics_visible: true,
                            playing: true,
                            typing: false,
                        },
                    );
                    for toast in out.toasts {
                        toasts.push(toast);
                    }
                    if state == "drop" {
                        let rect = ctx
                            .memory(|m| m.area_rect(Id::unique("lyrics-panel")))
                            .unwrap_or(Rect::NOTHING);
                        drop_hint(&ctx, &theme, rect);
                    }
                    toasts.show(&ctx, &theme, None);
                })
                .expect("frame");
            pixels = px.to_vec();
        }
        image::RgbaImage::from_raw(w, h, pixels)
            .expect("image")
            .save(&out)
            .expect("save");
        let _ = std::fs::remove_dir_all(dir);
    }
}
