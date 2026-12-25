//! The Lyrics page: finds lyrics for the song and lists them beside an editor, which saves the ones
//! that the song is to have. Its draft in `draft.rs` outlasts other pages and a closed window; the
//! views that time lyrics are in `sync.rs`.

pub mod draft;
mod sync;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use egui::emath::GuiRounding;
use egui::layers::ShapeIdx;
use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat, TextWrapping};
use egui::text_edit::TextEditState;
use egui::{
    Align2, Color32, Context, Event, FontId, Frame, Galley, Id, Key, LayerId, Modifiers, Order,
    Painter, Pos2, Rangef, Rect, ScrollArea, Sense, Shape, Spinner, Stroke, StrokeKind, TextEdit,
    Ui, UiBuilder, Vec2, ViewportCommand,
};
use encore::file_drop;
use encore::lyrics::lrc::format_timestamp;
use encore::lyrics::search::LyricsSearcher;
use encore::lyrics::sync_edit::{insert_stamp, SyncDoc};
use encore::lyrics::{
    read_lyrics_file, Adjustments, Lyrics, LyricsInfo, LyricsProvider, LyricsState, SaveError,
    Singers, SongKey,
};
use encore::portal::{FilePicker, PickResult};

use super::export::{part, scrolled};
use super::Choice;
use crate::player::{Command, SongInfo};
use crate::ui::kit::{
    self, body_font, control_font, hit_at, line_font, lyrics_well, main_button, pill_width,
    search_field, small_bold_font, small_font, text_button, text_button_size, tinted_button,
    title_font, Fade, Icon, Material, TimeText, ACTION_HEIGHT, CARD_RADIUS, COLUMN_GAP, EASE,
    GAP_L, GAP_M, GAP_S, GAP_XL, MAIN_HEIGHT, PAGE_PAD, WELL_REACH, WINDOW_RADIUS,
};
use crate::ui::panel_theme::PanelTheme;
use crate::ui::toasts::Toast;
use crate::ui::{fmt_time, seek_target, with_alpha, SEEK_STEP};
use draft::{About, Ask, Draft, InUse, Kind, Row, Searched};
#[cfg(test)]
pub use sync::sync_key;

/// File types offered by the file dialog and accepted when dropped on the window.
const EXTENSIONS: [&str; 2] = ["lrc", "txt"];
#[cfg(not(test))]
const PATTERNS: [&str; 2] = ["*.lrc", "*.txt"];

/// Share of the width that finding lyrics takes beside the editor.
const FIND_SHARE: f32 = 0.452;
/// Height of a page below which it has less room around it.
const LOW: f32 = 560.0;

/// Height of a row of the list, and of the selected one, which has its actions.
const ROW: f32 = 74.0;
const ROW_OPEN: f32 = 112.0;
const ROW_GAP: f32 = 6.0;
/// The middles of a row's lines from its top: the title, what the lyrics are, how they begin and
/// the actions.
const LINES_AT: [f32; 3] = [24.0, 43.0, 61.0];
const ACTIONS_AT: f32 = 91.0;
/// Side of the spinner in the line that ends the list.
const SPINNER: f32 = 14.0;

/// Height of what is above the editor, and the middles of its two lines.
const HEAD: f32 = 44.0;
const HEAD_AT: [f32; 2] = [10.0, 32.0];
/// Height of the line of what went wrong or of what Save discards, between the editor and what is
/// below it.
const ERROR: f32 = 28.0;
/// Width of Save beside the other actions, and the least it is made for them.
const SAVE_WIDTH: [f32; 2] = [150.0, 96.0];
/// Height of a line in the editor, and the room above the first and below the last.
const LINE_HEIGHT: f32 = 34.0;
const TEXT_PAD: f32 = 14.0;
/// Where the words of a line with a time begin, from the time's left edge.
const WORDS_X: f32 = 92.0;
/// Size of the playback position below the editor, as a share of a time that is set.
const READOUT: f32 = 0.54;

/// In one column, the shares of the page that the list and the editor have, the least and the most
/// of each, and the share that neither goes beyond.
const LIST_SHARE: f32 = 0.35;
const LIST_HEIGHTS: [f32; 2] = [150.0, 270.0];
const EDITOR_SHARE: f32 = 0.45;
const EDITOR_HEIGHTS: [f32; 2] = [180.0, 420.0];
const MOST_SHARE: f32 = 0.5;

/// What lyrics files are dropped on: how much of the page it hides, its edge, its icon and where
/// that and the two texts are from the middle.
const DROP_ALPHA: f32 = 0.94;
const DROP_EDGE: f32 = 2.0;
const DROP_ICON: f32 = 40.0;
const DROP_AT: [f32; 3] = [-30.0, 16.0, 48.0];

const SAVED_TOAST: Duration = Duration::from_secs(4);
const NOTICE_TOAST: Duration = Duration::from_secs(3);

/// Shown in place of a time while there is none.
const NO_TIME: &str = "--:--.--";
/// Said about Save while other rows than the selected one have edits.
const DISCARDS: &str = "Saving discards the edits of other versions";
const EDITOR_HINT: &str = "Paste or type lyrics here, with times like [00:12.30] or without";

/// What a playback key of the page does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackKey {
    SeekBack,
    SeekForward,
    TogglePause,
}

/// The playback keys of the page outside its sync view: ←, → and P on their own while no text field
/// has the keyboard (`typing`), and with Alt at any time, which leaves the keys to the text field's
/// cursor and typing.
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

/// Takes the playback keys out of `events`, so that neither the text fields nor the controls see
/// them, and returns what the presses among them do. Alt+P also takes the character that it types.
fn take_playback_keys(events: &mut Vec<Event>, typing: bool) -> Vec<PlaybackKey> {
    let mut keys = vec![];
    let mut alt_text = false;
    events.retain(|event| match event {
        Event::Key {
            key,
            pressed,
            repeat,
            modifiers,
            ..
        } => {
            let Some(does) = playback_key(*key, *modifiers, typing) else {
                return true;
            };
            if *pressed {
                alt_text = modifiers.alt;
                if !*repeat {
                    keys.push(does);
                }
            }
            false
        }
        Event::Text(_) => !std::mem::take(&mut alt_text),
        _ => true,
    });
    keys
}

/// A playback position as a stamp would read: `mm:ss.xx`.
fn fmt_position(position: Duration) -> String {
    let cs = (position.as_millis() + 5) / 10;
    format_timestamp(Duration::from_millis(cs as u64 * 10))
}

/// A timing offset: "0.0 s", "+0.3 s", "−1.25 s".
fn fmt_offset(ms: i64) -> String {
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

/// `parts` with commas between them, as a sentence begins.
fn listed(parts: impl IntoIterator<Item = String>) -> String {
    let parts: Vec<String> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    let text = parts.join(", ");
    let mut chars = text.chars();
    let first = chars.next().map(|first| first.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

/// What the list says about the lyrics of `row`: "LRCLIB, synced, 4:29". Those in use also have
/// their `timing`.
fn row_facts(row: &Row, timing: Option<(Adjustments, bool)>) -> String {
    let about = row.about();
    if !about.any {
        return "No lyric lines".into();
    }
    let extent = row.length.map_or_else(|| about.count(), fmt_time);
    let mut facts = vec![row.from.to_owned(), about.kind().into(), extent];
    if let Some((adjustments, stretches)) = timing {
        if adjustments.offset_ms != 0 {
            facts.push(fmt_offset(adjustments.offset_ms));
        }
        if adjustments.stretch && stretches {
            facts.push("stretched".into());
        }
    }
    listed(facts)
}

/// What is above the editor about the lyrics in it: "LRCLIB, synced, 58 lines, edited".
fn editor_facts(row: &Row) -> String {
    let edited = if row.edited() { "edited" } else { "" };
    let facts = [
        row.from.to_owned(),
        row.about().kind().into(),
        row.about().count(),
        edited.into(),
    ];
    listed(facts)
}

/// Who sings the shown lyrics, for synced lyrics only: the others have no times to show a performer
/// at.
fn performers_label(info: Option<&LyricsInfo>) -> Option<String> {
    let info = info.filter(|info| info.synced)?;
    Some(info.singers.as_ref().map_or_else(
        || "Signed by the song's artist".into(),
        |singers| format!("Performers: {}", singers.names().join(", ")),
    ))
}

/// "7 sections: Ana, Bo", the detail of the toast for saved performers.
fn performers_summary(singers: &Singers) -> String {
    let n = singers.sections();
    let s = if n == 1 { "" } else { "s" };
    format!("{n} section{s}: {}", singers.names().join(", "))
}

/// Why pasted performers were not saved.
fn performers_error(e: &SaveError) -> String {
    match e {
        SaveError::Io(e) => format!("Couldn't save the performers: {e}"),
        SaveError::Paste(_) | SaveError::NoLyrics => e.to_string(),
    }
}

/// The lyrics that the provider has for a song in this frame.
struct Shown {
    state: LyricsState,
    info: Option<Arc<LyricsInfo>>,
    has_override: bool,
    adjustments: Adjustments,
}

impl Shown {
    fn of(provider: &LyricsProvider, key: &SongKey) -> Self {
        Self {
            state: provider.get(key),
            info: provider.info(key),
            has_override: provider.has_override(key),
            adjustments: provider.adjustments(key),
        }
    }

    fn in_use(&self) -> InUse<'_> {
        match (&self.state, self.info.as_deref()) {
            (LyricsState::Loading, _) => InUse::Unknown,
            (LyricsState::Found(_), Some(info)) => InUse::Found(info),
            _ => InUse::None,
        }
    }
}

/// What the page follows in every frame.
#[derive(Clone, Copy)]
pub struct Now<'a> {
    /// The player's song, and where it is.
    pub song: Option<&'a SongInfo>,
    pub position: Duration,
    /// The song is playing rather than paused.
    pub playing: bool,
    /// A text field had the keyboard when the frame began.
    pub typing: bool,
}

impl Now<'_> {
    /// Where the song of `draft` is, unless it is not the player's.
    fn elapsed(&self, draft: &Draft) -> Option<Duration> {
        let here = self.song.is_some_and(|song| draft.is_for(song));
        here.then_some(self.position)
    }
}

/// Where the page is and what it works with.
#[derive(Clone, Copy)]
pub struct Place<'a> {
    pub material: &'a Material<'a>,
    /// The panel that it is on.
    pub panel: Rect,
    pub columns: usize,
    pub provider: &'a LyricsProvider,
    /// Lyrics can be searched.
    pub online: bool,
    /// The display shows lyrics.
    pub lyrics_visible: bool,
    /// The player's song, where it is and whether it plays.
    pub song: Option<&'a SongInfo>,
    pub position: Duration,
    pub playing: bool,
    /// The page takes clicks and keys, which it does not while it fades out.
    pub here: bool,
}

/// What the views draw from in one frame.
struct Live<'a> {
    place: Place<'a>,
    shown: Shown,
    /// Where the draft's song is, while it is the player's.
    elapsed: Option<Duration>,
}

/// What the Lyrics page keeps while it does not show.
#[derive(Default)]
pub struct LyricsPage {
    draft: Option<Draft>,
    /// Its text was saved: a fresh draft takes its place when the page next shows.
    saved: bool,
    searcher: Option<LyricsSearcher>,
    picker: Option<FilePicker>,
    /// The page showed in the frame before.
    here: bool,
    /// The stamped lines of the sync view at their song positions, for the layout behind the
    /// window.
    preview: Option<Arc<Lyrics>>,
    /// The row that was last scrolled to.
    revealed: Option<u64>,
    toasts: Vec<Toast>,
    /// The searches that a test has asked for, which go nowhere.
    #[cfg(test)]
    pub asked: Vec<encore::lyrics::search::SearchRequest>,
}

impl LyricsPage {
    /// The sync view is open.
    pub fn is_syncing(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| draft.sync.is_some())
    }

    /// The stamped lines of a sync view for the song `key` as the display would show them once
    /// saved, to show in place of the song's lyrics. They are not saved anywhere.
    pub fn preview(&self, key: &SongKey) -> Option<Arc<Lyrics>> {
        let draft = self.draft.as_ref().filter(|draft| draft.key() == key);
        draft.and(self.preview.clone())
    }

    pub fn take_toasts(&mut self) -> Vec<Toast> {
        std::mem::take(&mut self.toasts)
    }

    /// Follows the player's song, a search and a file dialog in every frame, and, while the page
    /// `shows`, the lyrics in use and the keys of the page. Returns what the keys ask of the
    /// player.
    pub fn follow(
        &mut self,
        ctx: &Context,
        provider: &LyricsProvider,
        now: &Now<'_>,
        shows: bool,
    ) -> Vec<Command> {
        let was_here = std::mem::replace(&mut self.here, shows);
        self.follow_song(now.song, shows);
        if let Some(picked) = self.picker.as_mut().and_then(FilePicker::poll) {
            self.picker = None;
            self.picked(picked, shows);
        }
        if let (Some(draft), Some(searcher)) = (&mut self.draft, &self.searcher) {
            draft.poll_search(&searcher.state());
        }
        if !shows {
            if was_here {
                // The keyboard is not left to a field that fades out.
                ctx.memory_mut(|m| m.focused().into_iter().for_each(|id| m.surrender_focus(id)));
            }
            if let Some(draft) = &mut self.draft {
                draft.drop_paste();
            }
            return vec![];
        }
        if let Some(path) = file_drop::dropped_files(ctx, &EXTENSIONS).first() {
            self.import(path, true);
        }
        let Some(key) = self.draft.as_ref().map(|draft| draft.key().clone()) else {
            return vec![];
        };
        provider.request(&key);
        self.poll_paste(ctx, provider, &key);
        let shown = Shown::of(provider, &key);
        let mut commands = vec![];
        if let Some(draft) = &mut self.draft {
            draft.refresh_used(shown.in_use());
            // Those of the frame in which the page opens were for what was there before.
            if was_here {
                commands = take_keys(ctx, draft, now, &shown);
            }
            // A request that nothing answers ends without any input to draw a frame for.
            if let Some(wait) = draft.paste_wait(ctx.input(|i| i.time)) {
                ctx.request_repaint_after(wait);
            }
        }
        self.update_preview(&shown);
        commands
    }

    /// Another song has a draft of its own, which begins when the page shows.
    fn follow_song(&mut self, song: Option<&SongInfo>, shows: bool) {
        if shows {
            self.renew_saved();
        }
        let Some(song) = song else {
            return;
        };
        let timing = match &mut self.draft {
            Some(draft) if draft.is_for(song) => return draft.update_song(song),
            Some(draft) => draft.timing,
            None => false,
        };
        let draft = shows.then(|| {
            let mut draft = Draft::new(song.clone());
            draft.timing = timing;
            draft
        });
        self.replace(draft);
        self.saved = false;
    }

    /// Puts a fresh draft for the same song in place of one that was saved.
    fn renew_saved(&mut self) {
        if std::mem::take(&mut self.saved) {
            let song = self.draft.take().map(|draft| draft.song().clone());
            self.replace(song.map(Draft::new));
        }
    }

    fn replace(&mut self, draft: Option<Draft>) {
        if let Some(searcher) = &self.searcher {
            searcher.cancel();
        }
        self.preview = None;
        self.draft = draft;
    }

    fn update_preview(&mut self, shown: &Shown) {
        let lyrics = self.draft.as_ref().and_then(|draft| draft.stamped(shown));
        match lyrics {
            Some(new) if self.preview.as_deref() != Some(&new) => {
                self.preview = Some(Arc::new(new));
            }
            Some(_) => {}
            None => self.preview = None,
        }
    }

    /// Saves the performers from the text that the clipboard answered with. This runs before the
    /// page is drawn, so that no text field sees that text.
    fn poll_paste(&mut self, ctx: &Context, provider: &LyricsProvider, key: &SongKey) {
        let Some(draft) = &mut self.draft else {
            return;
        };
        let Some(text) = ctx.input_mut(|i| draft.take_paste(&mut i.events, i.time)) else {
            return;
        };
        match provider.save_singers(key, &text) {
            Ok(singers) => {
                draft.error = None;
                let toast = Toast::new("Performers saved", SAVED_TOAST);
                self.toasts.push(toast.detail(performers_summary(&singers)));
            }
            Err(e) => draft.error = Some(performers_error(&e)),
        }
    }

    /// Takes the answer of the file dialog, and leaves the editor alone unless the page `shows`.
    fn picked(&mut self, picked: PickResult, shows: bool) {
        match picked {
            PickResult::Picked(path) => self.import(&path, shows),
            PickResult::Cancelled => {}
            PickResult::Unavailable(why) => {
                if let Some(draft) = &mut self.draft {
                    draft.error = Some(format!(
                        "No file dialog available ({why}). Drop a file on the window instead."
                    ));
                }
            }
        }
    }

    fn import(&mut self, path: &Path, show: bool) {
        // Whatever is added to a saved draft would go with it.
        self.renew_saved();
        let Some(draft) = &mut self.draft else {
            return;
        };
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy();
        match read_lyrics_file(path) {
            Ok(text) => draft.add_file(&name, text, show),
            Err(e) => draft.error = Some(format!("Couldn't read {name}: {e}")),
        }
    }

    fn search(&mut self, ctx: &Context, online: bool) {
        let Some(draft) = self.draft.as_ref().filter(|_| online) else {
            return;
        };
        let request = draft.request();
        #[cfg(not(test))]
        let token = {
            let searcher = self.searcher.get_or_insert_with(|| {
                let ctx = ctx.clone();
                LyricsSearcher::new(Box::new(move || ctx.request_repaint()))
            });
            searcher.search(request)
        };
        #[cfg(test)]
        let token = {
            ctx.request_repaint();
            self.asked.push(request);
            self.asked.len() as u64
        };
        if let Some(draft) = &mut self.draft {
            draft.searching(token);
        }
    }

    #[cfg(not(test))]
    fn pick_file(&mut self, ctx: &Context) {
        if self.picker.is_none() {
            let ctx = ctx.clone();
            let types = &[("Lyrics", &PATTERNS[..])];
            let picker = FilePicker::open("Add lyrics file", types, move || ctx.request_repaint());
            self.picker = Some(picker);
        }
    }

    /// No dialog opens in a test.
    #[cfg(test)]
    fn pick_file(&mut self, _: &Context) {}

    /// Saves what the editor shows, and returns whether that worked.
    fn save(&mut self, provider: &LyricsProvider) -> bool {
        let Some(draft) = &mut self.draft else {
            return false;
        };
        match provider.save_override(draft.key(), draft.text()) {
            Ok(()) => {
                let about = About::of(draft.text());
                let detail = listed([about.kind().into(), about.count()]);
                self.toasts
                    .push(Toast::new("Lyrics saved", SAVED_TOAST).detail(detail));
                self.saved = true;
            }
            Err(e) => draft.error = Some(format!("Couldn't save: {e}")),
        }
        self.saved
    }
}

/// Takes the page's own keys out of this frame's input and does what they say, returning what is
/// for the player. Seeks go on from each other.
fn take_keys(ctx: &Context, draft: &mut Draft, now: &Now<'_>, shown: &Shown) -> Vec<Command> {
    let mut at = now.elapsed(draft);
    let duration = draft.song().duration;
    let mut commands = vec![];
    let mut playback = |key: PlaybackKey, step: Duration, at: &mut Option<Duration>| {
        let Some(from) = *at else {
            return;
        };
        commands.push(match key {
            PlaybackKey::TogglePause => Command::TogglePause,
            key => {
                let forward = key == PlaybackKey::SeekForward;
                let to = seek_target(from, step, forward, duration);
                *at = Some(to);
                Command::SeekTo(to)
            }
        });
    };
    if draft.sync.is_some() {
        // Nothing has the keyboard in the sync view.
        ctx.memory_mut(|m| m.focused().into_iter().for_each(|id| m.surrender_focus(id)));
        for key in ctx.input_mut(|i| sync::take_sync_keys(&mut i.events)) {
            match key.playback() {
                Some(key) => playback(key, crate::ui::SYNC_STEP, &mut at),
                None => draft.sync_key(key, at, now.playing, shown),
            }
        }
    } else {
        for key in ctx.input_mut(|i| take_playback_keys(&mut i.events, now.typing)) {
            playback(key, SEEK_STEP, &mut at);
        }
    }
    commands
}

/// Draws `page` on its whole panel and returns what is chosen.
pub fn show(
    ui: &mut Ui,
    t: &PanelTheme,
    page: &mut LyricsPage,
    place: &Place<'_>,
) -> Option<Choice> {
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let Some(draft) = &mut page.draft else {
        let room = place.panel.shrink(t.px(PAGE_PAD));
        let title = "No song to find lyrics for";
        let hint = "Play a song, then find, write and time its lyrics here.";
        let ui = &mut part(ui, "nothing", room);
        kit::empty_state(ui, t, room.height(), Icon::Lyrics, title, hint, None);
        return None;
    };
    let now = Now {
        song: place.song,
        position: place.position,
        playing: place.playing,
        typing: false,
    };
    let live = Live {
        place: *place,
        shown: Shown::of(place.provider, draft.key()),
        elapsed: now.elapsed(draft),
    };
    let choice = if draft.sync.is_some() {
        draft.sync_view(ui, t, &live)
    } else if draft.timing {
        draft.timing_view(ui, t, &live);
        None
    } else {
        page.editor_view(ui, t, &live)
    };
    if place.here && file_drop::files_hovered(ui.ctx(), &EXTENSIONS) {
        drop_hint(ui.ctx(), t, place.panel);
    }
    choice
}

/// Something that is clicked beside the texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Search,
    Select(u64),
    Copy,
    Timing,
    Paste,
    RemovePerformers,
    Delete,
    Ask(Option<Ask>),
    Sync,
    Reset,
    InsertTime,
    AddFile,
    Save,
}

impl LyricsPage {
    /// The lyrics that there are, beside the one in the editor.
    fn editor_view(&mut self, ui: &mut Ui, t: &PanelTheme, live: &Live<'_>) -> Option<Choice> {
        let panel = live.place.panel;
        let page = page_place(t, panel);
        let asked = if live.place.columns == 1 {
            self.one_column(ui, t, live, page)
        } else {
            let parts = Parts::beside(ui, t, page);
            let asked = self.finding(ui, t, live, parts.side, panel.bottom());
            let editing = self.editing(ui, t, live, parts.text);
            self.message(ui, t, parts.said);
            asked.or(editing).or(self.foot(ui, t, live, parts.foot))
        };
        self.answer(ui.ctx(), live, asked?)
    }

    /// Finding above the editor. What is below that stays in place where the rest has to scroll.
    fn one_column(
        &mut self,
        ui: &mut Ui,
        t: &PanelTheme,
        live: &Live<'_>,
        page: Rect,
    ) -> Option<Asked> {
        let panel = live.place.panel;
        let foot = page.with_min_y(page.bottom() - foot_height(ui, t, page.width()));
        let view = panel.with_max_y(foot.top() - t.px(ERROR));
        let pad = page.top() - panel.top();
        let height = |share: f32, [least, most]: [f32; 2]| {
            let height = (share * panel.height()).clamp(t.px(least), t.px(most));
            height.min(MOST_SHARE * panel.height())
        };
        let mut list = height(LIST_SHARE, LIST_HEIGHTS);
        let mut editor = height(EDITOR_SHARE, EDITOR_HEIGHTS);
        let fixed = pad + t.px(ACTION_HEIGHT + 2.0 * GAP_XL + HEAD + GAP_M);
        // What is left goes to the editor first.
        let mut spare = view.height() - fixed - list - editor;
        for height in [&mut editor, &mut list] {
            let more = spare.min(MOST_SHARE * panel.height() - *height).max(0.0);
            *height += more;
            spare -= more;
        }
        // What is missing is taken from both, as far as they can do without it.
        let least = [LIST_HEIGHTS, EDITOR_HEIGHTS].map(|[least, _]| t.px(least));
        let extra = [list - least[0], editor - least[1]].map(|extra| extra.max(0.0));
        let missing = -spare.min(0.0);
        if missing <= extra[0] + extra[1] {
            let share = missing / (extra[0] + extra[1]).max(1.0);
            list -= share * extra[0];
            editor -= share * extra[1];
        }
        let (find, edit) = (
            (t.px(ACTION_HEIGHT + GAP_XL) + list).round_ui(),
            (t.px(HEAD + GAP_M) + editor).round_ui(),
        );
        let mut asked = None;
        let mut contents = |ui: &mut Ui| {
            ui.add_space(pad);
            let width = ui.available_width();
            let (place, _) = ui.allocate_exact_size(Vec2::new(width, find), Sense::hover());
            asked = self.finding(ui, t, live, place, place.bottom());
            ui.add_space(t.px(GAP_XL));
            let (place, _) = ui.allocate_exact_size(Vec2::new(width, edit), Sense::hover());
            asked = asked.or(self.editing(ui, t, live, place));
        };
        if fixed + list + editor > view.height() + 2.0 {
            scrolled(ui, t, view, page.x_range(), contents);
        } else {
            let room = Rect::from_x_y_ranges(page.x_range(), view.y_range());
            contents(&mut ui.new_child(UiBuilder::new().id_salt("settings").max_rect(room)));
        }
        self.message(ui, t, page.with_max_y(foot.top()).with_min_y(view.bottom()));
        asked.or(self.foot(ui, t, live, foot))
    }

    /// Does what was asked.
    fn answer(&mut self, ctx: &Context, live: &Live<'_>, asked: Asked) -> Option<Choice> {
        let provider = live.place.provider;
        let draft = self.draft.as_mut()?;
        match asked {
            Asked::Search => self.search(ctx, live.place.online),
            Asked::Select(id) => draft.select(id),
            Asked::Copy => {
                ctx.copy_text(draft.text().to_owned());
                self.toasts.push(Toast::new("Lyrics copied", NOTICE_TOAST));
            }
            Asked::Timing => {
                draft.timing = true;
                draft.ask = None;
                draft.error = None;
            }
            Asked::Paste => {
                if draft.request_paste(ctx.input(|i| i.time)) {
                    ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
                }
            }
            Asked::RemovePerformers => match provider.delete_singers(draft.key()) {
                Ok(()) => {
                    draft.drop_paste();
                    draft.error = None;
                    let toast = Toast::new("Performers removed", NOTICE_TOAST);
                    self.toasts.push(toast);
                }
                Err(e) => draft.error = Some(format!("Couldn't remove the performers: {e}")),
            },
            Asked::Delete => match provider.delete_override(draft.key()) {
                Ok(()) => {
                    draft.ask = None;
                    draft.refresh_used(InUse::None);
                    let toast = Toast::new("Saved lyrics deleted", NOTICE_TOAST);
                    self.toasts.push(toast.detail("Looking the song up again"));
                }
                Err(e) => draft.error = Some(format!("Couldn't delete the lyrics: {e}")),
            },
            Asked::Ask(ask) => draft.ask = ask,
            Asked::Sync => draft.start_sync(),
            Asked::Reset => draft.reset(),
            Asked::InsertTime => draft.insert_time(ctx, live),
            Asked::AddFile => self.pick_file(ctx),
            Asked::Save => return self.save(provider).then_some(Choice::Close),
        }
        ctx.request_repaint();
        None
    }

    // ---------------------------------------------------------------------------------------------
    // Finding

    /// The search field with its two buttons over the upper end of `place`, and the list below it,
    /// which goes on to `end` where it scrolls.
    fn finding(
        &mut self,
        ui: &mut Ui,
        t: &PanelTheme,
        live: &Live<'_>,
        place: Rect,
        end: f32,
    ) -> Option<Asked> {
        let line = place.with_max_y(place.top() + t.px(ACTION_HEIGHT));
        let asked = self.search_line(ui, t, live, line);
        let list = place
            .with_min_y(line.bottom() + t.px(GAP_L))
            .with_max_y(end);
        asked.or(self.list(ui, t, live, list))
    }

    fn search_line(
        &mut self,
        ui: &mut Ui,
        t: &PanelTheme,
        live: &Live<'_>,
        line: Rect,
    ) -> Option<Asked> {
        let draft = self.draft.as_mut()?;
        let online = live.place.online;
        let width = pill_width(ui.painter(), t, "Search");
        let search = line.with_min_x(line.right() - width);
        let size = text_button_size(ui.painter(), t, "Fill", false);
        let right = Pos2::new(search.left() - t.px(GAP_S), line.center().y);
        let fill = Align2::RIGHT_CENTER.anchor_size(right, size);
        let field = line.with_max_x(fill.left() - t.px(GAP_S));

        let hint = draft.song_query();
        let mut inside = part(ui, "search-field", field.expand(t.px(GAP_S)));
        let mut inside = inside.new_child(UiBuilder::new().max_rect(field));
        let id = Id::unique("lyrics-search-field");
        let query = &mut draft.query;
        let here = live.place.here;
        let field = search_field(&mut inside, t, id, query, &hint, field.width(), here);
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));

        let id = ui.scope_id().with("fill");
        let button = text_button(ui, t, fill, id, "Fill", false, true);
        let tip = "Use the song's artist and title";
        if button.on_hover_text(tip).clicked() {
            draft.query = hint;
        }
        let id = ui.scope_id().with("search");
        let button = tinted_button(ui, t, search, id, "Search", online);
        let button = if online {
            button
        } else {
            button.on_hover_text("Online lyrics are off (lyrics_online)")
        };
        (button.clicked() || (entered && online)).then_some(Asked::Search)
    }

    /// Every lyrics that there are, in one list that scrolls by itself.
    fn list(&mut self, ui: &mut Ui, t: &PanelTheme, live: &Live<'_>, place: Rect) -> Option<Asked> {
        let draft = self.draft.as_ref()?;
        let selected = draft.selected().map(|row| row.id);
        let reveal = selected.filter(|_| selected != self.revealed);
        self.revealed = selected;
        let mut asked = None;
        let mut inside = part(ui, "list", place.expand2(Vec2::new(t.px(GAP_L), 0.0)));
        let area = ScrollArea::vertical().id_salt("list").auto_shrink(false);
        area.show_viewport(&mut inside, |ui, shown| {
            let (before, top) = (next_shape(ui), ui.cursor().top());
            for row in draft.rows() {
                let open = selected == Some(row.id);
                let height = t.px(if open { ROW_OPEN } else { ROW });
                let size = Vec2::new(ui.available_width(), height);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                if open && reveal.is_some() {
                    ui.scroll_to_rect(rect, None);
                }
                asked = asked.or(list_row(ui, t, live, draft, row, rect));
                ui.add_space(t.px(ROW_GAP));
            }
            if let Some(said) = self.said(live) {
                let line = ui.available_rect_before_wrap();
                let line = line.shrink2(Vec2::new(t.px(GAP_L), 0.0));
                let mut left = line.left();
                let color = if said.failed { t.warning } else { t.muted };
                let room = |left: f32| line.right() - left;
                if said.searching {
                    left += t.px(SPINNER + GAP_S);
                }
                let font = small_font(t);
                let text = ui.painter().layout(said.text, font, color, room(left));
                let top = line.top() + t.px(GAP_S);
                if said.searching {
                    let row = text.size().y / text.rows.len() as f32;
                    let at = Pos2::new(line.left(), top + row / 2.0);
                    let side = Vec2::splat(t.px(SPINNER));
                    let place = Align2::LEFT_CENTER.anchor_size(at, side);
                    Spinner::new().color(t.accent).paint_at(ui, place);
                }
                let height = text.size().y + t.px(GAP_S + GAP_L);
                ui.painter().galley(Pos2::new(left, top), text, color);
                ui.add_space(height.ceil());
            }
            let fade = Fade::new(t, place, shown.min.y, ui.cursor().top() - top);
            fade_texts(ui, &fade, before..next_shape(ui));
        });
        asked
    }

    /// The quiet line that ends the list: what the search is doing, or came to.
    fn said(&self, live: &Live<'_>) -> Option<Said> {
        let draft = self.draft.as_ref()?;
        let say = |text: &str| {
            Some(Said {
                text: text.to_owned(),
                ..Said::default()
            })
        };
        let failed = |text: String| {
            Some(Said {
                text,
                failed: true,
                ..Said::default()
            })
        };
        if draft.is_searching() {
            return Some(Said {
                text: "Searching LRCLIB and KuGou…".into(),
                searching: true,
                ..Said::default()
            });
        }
        match draft.searched() {
            _ if !live.place.online => say("Online lyrics are off. Add an LRC file instead."),
            None if matches!(live.shown.state, LyricsState::Loading) => {
                say("Looking up the song's lyrics…")
            }
            None => say("Search LRCLIB and KuGou for other lyrics, or add an LRC file."),
            Some(Searched::Nothing) => {
                say("No lyrics found. Try another spelling, or add an LRC file.")
            }
            Some(Searched::Instrumental) => say("LRCLIB lists this song as an instrumental."),
            Some(Searched::Failed(why)) => failed(format!("The search failed. {why}")),
            Some(Searched::Found(Some(why))) => failed(why.clone()),
            Some(Searched::Found(None)) => None,
        }
    }

    // ---------------------------------------------------------------------------------------------
    // The editor

    /// What is in the editor, above the text itself.
    fn editing(
        &mut self,
        ui: &mut Ui,
        t: &PanelTheme,
        live: &Live<'_>,
        place: Rect,
    ) -> Option<Asked> {
        let (head, well) = head_and_well(t, place);
        let asked = self.head(ui, t, head);
        let draft = self.draft.as_mut()?;
        lyrics_well(ui, t, live.place.material, well, |ui| {
            editor(ui, t, draft, well, live.place.here);
        });
        asked
    }

    fn head(&self, ui: &Ui, t: &PanelTheme, head: Rect) -> Option<Asked> {
        let draft = self.draft.as_ref()?;
        let mut asked = None;
        let size = Vec2::new(pill_width(ui.painter(), t, "Sync"), t.px(ACTION_HEIGHT));
        let place = Align2::RIGHT_TOP.anchor_size(head.right_top(), size);
        let middle = place.center().y;
        let id = ui.scope_id().with("sync");
        let button = tinted_button(ui, t, place, id, "Sync", draft.can_sync());
        let tip = "Time the lines while the song plays";
        if button.on_hover_text(tip).clicked() {
            asked = Some(Asked::Sync);
        }
        let mut end = place.left() - t.px(GAP_S);
        if draft.edited() {
            let size = text_button_size(ui.painter(), t, "Reset", false);
            let at = Pos2::new(end, middle);
            let place = Align2::RIGHT_CENTER.anchor_size(at, size);
            let id = ui.scope_id().with("reset");
            let button = text_button(ui, t, place, id, "Reset", false, true);
            if button.on_hover_text("Discard your edits").clicked() {
                asked = Some(Asked::Reset);
            }
            end = place.left() - t.px(GAP_S);
        }
        draft.name_selected(ui, t, head.with_max_x(end));
        asked
    }

    /// What went wrong last, or else what Save discards, in a place of its own so that nothing
    /// moves for it.
    fn message(&self, ui: &Ui, t: &PanelTheme, place: Rect) {
        let Some(draft) = &self.draft else {
            return;
        };
        if let Some(error) = &draft.error {
            say(ui, t, place, error, t.warning);
        } else if draft.save_discards_edits() {
            // Above Save, up to the same edge.
            let whole = (ui.painter()).layout_no_wrap(DISCARDS.into(), small_font(t), t.body);
            let left = place.right() - whole.size().x.ceil();
            let place = place.with_min_x(left.max(place.left()));
            say(ui, t, place, DISCARDS, t.body);
        }
    }

    /// Where the song is, what adds to the editor, and Save at the right end.
    fn foot(&self, ui: &mut Ui, t: &PanelTheme, live: &Live<'_>, foot: Rect) -> Option<Asked> {
        let draft = self.draft.as_ref()?;
        let sizes = foot_sizes(ui, t);
        let line = foot.with_max_y(foot.top() + t.px(MAIN_HEIGHT));
        let save = save_place(ui, t, foot);
        let mut asked = None;

        let (text, color) = match live.elapsed {
            Some(at) => (fmt_position(at), t.heading),
            None => (NO_TIME.to_owned(), t.muted),
        };
        let time = Rect::from_min_size(line.min, Vec2::new(sizes.time, line.height()));
        TimeText::large(ui.painter(), t, &text, color, READOUT).paint(ui.painter(), time);

        let left = Pos2::new(time.right() + t.px(GAP_S), line.center().y);
        let insert = Align2::LEFT_CENTER.anchor_size(left, sizes.insert);
        let id = ui.scope_id().with("insert");
        let playing = live.elapsed.is_some();
        let button = text_button(ui, t, insert, id, INSERT, true, playing);
        let tip = "Put the playback position at the cursor as [mm:ss.xx]";
        if button.on_hover_text(tip).clicked() {
            asked = Some(Asked::InsertTime);
        }
        let left = insert.right_center() + Vec2::new(t.px(GAP_S), 0.0);
        let add = Align2::LEFT_CENTER.anchor_size(left, sizes.add);
        let id = ui.scope_id().with("add");
        let button = text_button(ui, t, add, id, ADD, false, self.picker.is_none());
        let tip = "Pick a .lrc or .txt file, or drop one on the window";
        if button.on_hover_text(tip).clicked() {
            asked = Some(Asked::AddFile);
        }

        let mut ui = ui.new_child(UiBuilder::new().id_salt("save").max_rect(save));
        let button = main_button(&mut ui, t, "Save", None, draft.can_save());
        let mut tip = "Show these lyrics for the song from now on".to_owned();
        if draft.save_discards_edits() {
            tip += &format!(". {DISCARDS}");
        }
        if button.on_hover_text(tip).clicked() {
            asked = Some(Asked::Save);
        }
        asked
    }
}

/// What a view has over the panel `panel`.
fn page_place(t: &PanelTheme, panel: Rect) -> Rect {
    let pad = if panel.height() < t.px(LOW) {
        GAP_XL
    } else {
        PAGE_PAD
    };
    panel.shrink2(Vec2::new(t.px(PAGE_PAD), t.px(pad)))
}

/// The parts of a view. In two columns they are the same in every view, so that nothing moves when
/// one takes the place of another.
struct Parts {
    /// What there is beside the lyrics, or above them in one column.
    side: Rect,
    /// The lyrics with the two lines above them.
    text: Rect,
    /// The line of what there is to say about them.
    said: Rect,
    /// The line with the main button.
    foot: Rect,
}

impl Parts {
    /// Those of a view with two columns over `page`.
    fn beside(ui: &Ui, t: &PanelTheme, page: Rect) -> Self {
        let width = page.width() - t.px(COLUMN_GAP);
        let side = page.with_max_x(page.left() + (width * FIND_SHARE).round_ui());
        let column = page.with_min_x(side.right() + t.px(COLUMN_GAP));
        let foot = foot_height(ui, t, column.width());
        Self::column(t, side, column, foot)
    }

    /// Those with the lyrics in `column`, over a line that is `foot` high.
    fn column(t: &PanelTheme, side: Rect, column: Rect, foot: f32) -> Self {
        let foot = column.with_min_y(column.bottom() - foot);
        let said = column.with_max_y(foot.top());
        let said = said.with_min_y(said.bottom() - t.px(ERROR));
        Self {
            side,
            text: column.with_max_y(said.top()),
            said,
            foot,
        }
    }
}

/// The two lines above the lyrics in `place`, and the area for these.
fn head_and_well(t: &PanelTheme, place: Rect) -> (Rect, Rect) {
    let head = place.with_max_y(place.top() + t.px(HEAD));
    (
        head,
        well_place(t, place.with_min_y(head.bottom() + t.px(GAP_M))),
    )
}

/// The area for lyrics whose texts are in the column of `place`.
fn well_place(t: &PanelTheme, place: Rect) -> Rect {
    place.expand2(Vec2::new(t.px(WELL_REACH), 0.0))
}

/// Paints the two lines above the lyrics: their `name`, and what there is to know about them.
fn name_lyrics(ui: &Ui, t: &PanelTheme, head: Rect, name: &str, facts: &str, color: Color32) {
    let [first, second] = HEAD_AT.map(|at| head.top() + t.px(at));
    let (painter, across) = (ui.painter(), head.x_range());
    one_line(painter, name, line_font(t, true), t.heading, across, first);
    one_line(painter, facts, small_font(t), color, across, second);
}

/// Paints `text` in the line `place`, with a tooltip where it is cut off.
fn say(ui: &Ui, t: &PanelTheme, place: Rect, text: &str, color: Color32) {
    let (font, middle) = (small_font(t), place.center().y);
    let cut = one_line(ui.painter(), text, font, color, place.x_range(), middle);
    if cut {
        let id = ui.scope_id().with("said");
        ui.interact(place, id, Sense::hover()).on_hover_text(text);
    }
}

/// Where the main button is in the line `foot`, or in the lower one of two.
fn save_place(ui: &Ui, t: &PanelTheme, foot: Rect) -> Rect {
    let height = t.px(MAIN_HEIGHT);
    if foot.height() > height + 1.0 {
        return foot.with_min_y(foot.bottom() - height);
    }
    let [most, least] = SAVE_WIDTH.map(|width| t.px(width));
    let width = (foot.width() - foot_sizes(ui, t).width(t)).clamp(least, most);
    foot.with_min_x(foot.right() - width)
}

/// A quiet line below the list.
#[derive(Default)]
struct Said {
    text: String,
    searching: bool,
    failed: bool,
}

const INSERT: &str = "Insert time";
const ADD: &str = "Add LRC file";

/// Sizes of what is below the editor, beside Save.
struct FootSizes {
    time: f32,
    insert: Vec2,
    add: Vec2,
}

impl FootSizes {
    /// The width of them all, with the room before Save.
    fn width(&self, t: &PanelTheme) -> f32 {
        self.time + self.insert.x + self.add.x + t.px(2.0 * GAP_S + GAP_L)
    }
}

fn foot_sizes(ui: &Ui, t: &PanelTheme) -> FootSizes {
    let painter = ui.painter();
    FootSizes {
        time: TimeText::large(painter, t, "00:00.00", t.heading, READOUT).width(),
        insert: text_button_size(painter, t, INSERT, true),
        add: text_button_size(painter, t, ADD, false),
    }
}

/// Height of what is below the editor in a column `width` wide, where Save has a line of its own if
/// it does not fit beside the rest.
fn foot_height(ui: &Ui, t: &PanelTheme, width: f32) -> f32 {
    let one = t.px(MAIN_HEIGHT);
    if foot_sizes(ui, t).width(t) + t.px(SAVE_WIDTH[1]) > width {
        2.0 * one
    } else {
        one
    }
}

/// Paints `text` in one line over `across` with its middle at `middle`, and returns whether it is
/// cut off there.
fn one_line(
    painter: &Painter,
    text: &str,
    font: FontId,
    color: Color32,
    across: Rangef,
    middle: f32,
) -> bool {
    let galley = elided(painter, text, font, color, across.span());
    let cut = galley.elided;
    let at = Pos2::new(across.min, middle - galley.size().y / 2.0);
    painter.galley(at, galley, color);
    cut
}

/// `text` on one line, cut with an ellipsis at `width`.
fn elided(painter: &Painter, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
    painter.layout_job(job)
}

/// Draws `row` over `rect`, which reaches [`GAP_L`] beyond its texts at both sides. The selected
/// one has a tint and its actions.
fn list_row(
    ui: &Ui,
    t: &PanelTheme,
    live: &Live<'_>,
    draft: &Draft,
    row: &Row,
    rect: Rect,
) -> Option<Asked> {
    let open = draft
        .selected()
        .is_some_and(|selected| selected.id == row.id);
    let id = ui.scope_id().with(("row", row.id));
    let response = hit_at(ui, rect, id, true);
    let lit = ui
        .ctx()
        .animate_bool_with_time(id.with("lit"), response.hovered(), EASE);
    let fill = if open {
        t.lit(t.selected, lit)
    } else {
        t.lit_step(lit).gamma_multiply(lit)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, t.px(CARD_RADIUS), fill);
    let mut asked = (response.clicked() && !open).then_some(Asked::Select(row.id));

    let column = rect.x_range().shrink(t.px(GAP_L));
    let [first, second, third] = LINES_AT.map(|at| rect.top() + t.px(at));
    let used = row.kind == Kind::Used;
    let tag = match (used, row.edited()) {
        (true, true) => "In use, edited",
        (true, false) => "In use",
        (false, true) => "Edited",
        (false, false) => "",
    };
    let mut end = column.max;
    if !tag.is_empty() {
        let tag = painter.layout_no_wrap(tag.to_owned(), small_bold_font(t), t.accent);
        end -= tag.size().x;
        let at = Pos2::new(end, first - tag.size().y / 2.0);
        painter.galley(at, tag, t.accent);
        end -= t.px(GAP_M);
    }
    let room = end - column.min;
    let title = elided(painter, &row.title, control_font(t), t.heading, room);
    let by = column.min + title.size().x + t.px(GAP_S);
    let at = Pos2::new(column.min, first - title.size().y / 2.0);
    let whole = !title.elided;
    painter.galley(at, title, t.heading);
    let across = Rangef::new(by, end);
    if whole && !row.artist.is_empty() && across.span() > t.px(GAP_XL) {
        let color = t.quiet(open);
        one_line(painter, &row.artist, small_font(t), color, across, first);
    }

    let info = live.shown.info.as_deref().filter(|_| used);
    let timing = info.map(|info| (info.adjustments, info.can_stretch));
    let facts = row_facts(row, timing);
    one_line(painter, &facts, small_font(t), t.body, column, second);
    let performers = performers_label(info);
    let ask = draft.ask.filter(|_| open && used);
    let (text, color) = match (ask, &performers) {
        (Some(Ask::Delete), _) => ("Delete the saved lyrics?", t.warning),
        (Some(Ask::Performers), Some(who)) => (&who[..], t.text),
        _ => (&row.about().first[..], t.quiet(open)),
    };
    one_line(painter, text, small_font(t), color, column, third);
    if !open {
        return asked;
    }

    let singers = info.is_some_and(|info| info.singers.is_some());
    let mut actions = vec![];
    match ask {
        Some(Ask::Delete) => {
            actions.push(("Delete", Asked::Delete, "Look the song up again"));
            actions.push(("Keep", Asked::Ask(None), ""));
        }
        Some(Ask::Performers) if performers.is_some() => {
            let paste = if singers { "Paste again" } else { "Paste" };
            let tip = "Copy the lyrics from the song's Genius page first";
            actions.push((paste, Asked::Paste, tip));
            if singers {
                actions.push(("Remove", Asked::RemovePerformers, ""));
            }
            actions.push(("Back", Asked::Ask(None), ""));
        }
        _ => {
            actions.push(("Copy", Asked::Copy, "Copy the text in the editor"));
            if used {
                let tip = "Show the lines earlier or later";
                actions.push(("Timing", Asked::Timing, tip));
            }
            if performers.is_some() {
                let tip = "Who sings which line";
                actions.push(("Performers", Asked::Ask(Some(Ask::Performers)), tip));
            }
            if used && live.shown.has_override {
                let tip = "Delete the saved lyrics";
                actions.push(("Delete", Asked::Ask(Some(Ask::Delete)), tip));
            }
        }
    }
    let mut left = column.min - t.px(GAP_S);
    for (text, does, tip) in actions {
        let size = text_button_size(painter, t, text, true);
        let at = Pos2::new(left, rect.top() + t.px(ACTIONS_AT));
        let place = Align2::LEFT_CENTER.anchor_size(at, size);
        let mut button = text_button(ui, t, place, id.with(text), text, true, true);
        if !tip.is_empty() {
            button = button.on_hover_text(tip);
        }
        if button.clicked() {
            asked = Some(does);
        }
        left = place.right() + t.px(GAP_S);
    }
    asked
}

/// The id of the text field for the editor's text in `draft`.
fn editor_id(draft: &Draft) -> Id {
    Id::unique(("lyrics-editor", draft.editor_id()))
}

/// How many bytes of `line` its times and other tags take, with the spaces after them.
fn tags(line: &str) -> usize {
    let mut end = 0;
    while line[end..].starts_with('[') {
        match line[end..].find(']') {
            Some(close) => end += close + 1,
            None => break,
        }
    }
    if end > 0 {
        end += line[end..].len() - line[end..].trim_start_matches(' ').len();
    }
    end
}

/// The editor's text: the times small and quiet, and the line with the cursor, whose first
/// character is `cursor` at most, bold with its time in the accent.
fn editor_job(
    painter: &Painter,
    text: &str,
    t: &PanelTheme,
    cursor: Option<usize>,
    width: f32,
) -> LayoutJob {
    let mut job = LayoutJob {
        wrap: TextWrapping::wrap_at_width(width),
        ..LayoutJob::default()
    };
    let mut from = 0;
    for line in text.split_inclusive('\n') {
        let next = from + line.chars().count();
        let last = !line.ends_with('\n');
        let here = cursor.is_some_and(|at| from <= at && (at < next || (last && at == next)));
        from = next;
        let (time, words) = line.split_at(tags(line));
        let (ink, color) = if here {
            (t.accent, t.heading)
        } else {
            (t.muted, t.text)
        };
        // The words of all lines begin at the same place, or right after a longer time.
        let room = if time.is_empty() {
            0.0
        } else {
            let time = painter.layout_no_wrap(time.to_owned(), small_font(t), ink);
            (t.px(WORDS_X) - time.size().x).max(0.0)
        };
        for (text, font, color, room) in [
            (time, small_font(t), ink, 0.0),
            (words, line_font(t, here), color, room),
        ] {
            if !text.is_empty() {
                let format = TextFormat {
                    line_height: Some(t.px(LINE_HEIGHT)),
                    ..TextFormat::simple(font, color)
                };
                job.append(text, room, format);
            }
        }
    }
    job
}

/// The text field over `well`, which scrolls and fades towards its ends.
fn editor(ui: &mut Ui, t: &PanelTheme, draft: &mut Draft, well: Rect, here: bool) {
    let id = editor_id(draft);
    let cursor = TextEditState::load(ui.ctx(), id).and_then(|state| state.cursor.char_range());
    let cursor = cursor.map(|range| range.primary.index.0);
    let mut text = draft.text().to_owned();
    let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, width: f32| {
        let job = editor_job(ui.painter(), text.as_str(), t, cursor, width);
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };
    let area = ScrollArea::vertical()
        .id_salt(draft.editor_id())
        .auto_shrink(false);
    area.show_viewport(ui, |ui, shown| {
        let before = next_shape(ui);
        let hint = egui::RichText::new(EDITOR_HINT)
            .font(body_font(t))
            .color(t.muted);
        let field = TextEdit::multiline(&mut text)
            .id(id)
            .interactive(here)
            .layouter(&mut layouter)
            .hint_text(hint)
            .desired_width(well.width())
            .min_size(well.size())
            .frame(Frame::new().inner_margin(kit::margin(t, WELL_REACH, TEXT_PAD)))
            .show(ui)
            .response
            .response;
        let fade = Fade::new(t, well, shown.min.y, field.rect.height());
        fade_texts(ui, &fade, before..next_shape(ui));
        if field.changed() {
            draft.edit(text);
        }
    });
}

/// The index that the next shape in the layer of `ui` gets.
fn next_shape(ui: &Ui) -> usize {
    ui.ctx()
        .graphics_mut(|g| g.entry(ui.layer_id()).next_idx().0)
}

/// Fades the rows of the texts among the `shapes` of the layer of `ui`.
fn fade_texts(ui: &Ui, fade: &Fade, shapes: std::ops::Range<usize>) {
    ui.ctx().graphics_mut(|graphics| {
        let layer = graphics.entry(ui.layer_id());
        for i in shapes {
            layer.mutate_shape(ShapeIdx(i), |clipped| {
                let Shape::Text(text) = &mut clipped.shape else {
                    return;
                };
                let top = text.pos.y;
                let opacity = |row: &egui::epaint::text::PlacedRow| {
                    fade.at(top + row.pos.y + row.row.size.y / 2.0)
                };
                if text.galley.rows.iter().all(|row| opacity(row) >= 1.0) {
                    return;
                }
                for row in &mut Arc::make_mut(&mut text.galley).rows {
                    let opacity = opacity(row);
                    if opacity < 1.0 {
                        let mesh = &mut Arc::make_mut(&mut row.row).visuals.mesh;
                        for vertex in &mut mesh.vertices {
                            vertex.color = vertex.color.gamma_multiply(opacity);
                        }
                    }
                }
            });
        }
    });
}

impl Draft {
    /// Paints what the editor shows into the two lines `head` above it.
    fn name_selected(&self, ui: &Ui, t: &PanelTheme, head: Rect) {
        let row = self.selected();
        let name = row.map_or("New lyrics", |row| &row.title);
        let (facts, color) = match row {
            None => ("Paste or type them below".to_owned(), t.muted),
            Some(row) if row.about().any => (editor_facts(row), t.body),
            Some(row) if row.text().trim().is_empty() => ("Empty".to_owned(), t.body),
            Some(_) => ("No lyric lines".to_owned(), t.warning),
        };
        name_lyrics(ui, t, head, name, &facts, color);
    }

    /// Puts the timestamp of the playback position into the editor at its cursor and gives the
    /// editor the keyboard, with the cursor after the timestamp.
    fn insert_time(&mut self, ctx: &Context, live: &Live<'_>) {
        let Some(elapsed) = live.elapsed else {
            return;
        };
        let state = TextEditState::load(ctx, editor_id(self));
        let cursor = state.as_ref().and_then(|s| s.cursor.char_range());
        let cursor = cursor.map(|range| range.as_sorted_char_range().start.0);
        let doc = SyncDoc::parse(self.text());
        let clock = doc.clock(live.shown.adjustments, self.song().duration);
        let (text, index) = insert_stamp(self.text(), cursor, clock.file_time(elapsed));
        self.edit(text);
        let id = editor_id(self);
        let mut state = state.unwrap_or_default();
        let cursor = CCursorRange::one(CCursor::new(index));
        state.cursor.set_char_range(Some(cursor));
        state.store(ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
    }
}

/// Covers the page and asks for the file while lyrics files are dragged over the window.
fn drop_hint(ctx: &Context, t: &PanelTheme, rect: Rect) {
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("lyrics-drop")));
    painter.rect(
        rect,
        t.px(WINDOW_RADIUS),
        with_alpha(t.base, DROP_ALPHA),
        Stroke::new(t.px(DROP_EDGE), t.accent),
        StrokeKind::Inside,
    );
    let [icon, title, types] = DROP_AT.map(|y| rect.center() + Vec2::new(0.0, t.px(y)));
    let icon = Rect::from_center_size(icon, Vec2::splat(t.px(DROP_ICON)));
    Icon::Plus.paint(&painter, icon, t.accent);
    let texts = [
        (title, "Drop to add lyrics", title_font(t), t.heading),
        (types, ".lrc or .txt", body_font(t), t.muted),
    ];
    for (at, text, font, color) in texts {
        painter.text(at, Align2::CENTER_TOP, text, font, color);
    }
}

/// Lyrics for the tests of the page and for pictures of it. Nothing here leaves this machine.
#[cfg(test)]
pub mod samples {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::LazyLock;
    use std::time::Instant;

    use encore::lyrics::lrc::parse_lrc;
    use encore::lyrics::search::{Candidate, ProviderError, SearchOutcome, SearchState};
    use encore::lyrics::{sources, LyricsConfig, Provider};

    use super::*;

    /// A song for the tests of the rules.
    pub fn song(title: &str) -> SongInfo {
        SongInfo {
            id: 1,
            file: format!("{title}.flac"),
            title: title.into(),
            artist: "Marlow Fern".into(),
            album: "Slow Harbour".into(),
            duration: Some(Duration::from_secs(203)),
            origin: crate::player::Origin::Mpd,
        }
    }

    /// Lyrics of a song that nobody sings, with a time for each line.
    pub fn sung() -> String {
        let lines = [
            "Lanterns over water",
            "Paper boats are leaving",
            "Nobody remembers the harbour",
            "",
            "Leave a light on for the tide",
            "I kept your letters dry",
            "Would you wait for me where the paper boats go sailing?",
        ];
        let line = |i: usize| {
            let at = 640 + 412 * i;
            let (minutes, seconds, rest) = (at / 6000, at / 100 % 60, at % 100);
            let text = lines[i % lines.len()];
            format!("[{minutes:02}:{seconds:02}.{rest:02}]{text}\n")
        };
        (0..58).map(line).collect()
    }

    pub fn candidate(provider: Provider, title: &str, artist: &str, text: &str) -> Candidate {
        Candidate {
            provider,
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            duration: Some(Duration::from_secs(205)),
            text: text.into(),
            lyrics: Arc::new(parse_lrc(text)),
            score: 1.0,
            duration_diff: None,
        }
    }

    /// Has `draft` take `outcome` for a search that it started.
    pub fn found(draft: &mut Draft, outcome: SearchOutcome) {
        draft.searching(u64::MAX);
        draft.poll_search(&SearchState::Done(u64::MAX, Arc::new(outcome)));
    }

    /// Two results: one with times and one without.
    pub fn results() -> SearchOutcome {
        let plain = "Lanterns over water\nPaper boats are leaving\nCome home";
        SearchOutcome {
            candidates: vec![
                candidate(
                    Provider::Kugou,
                    "Lanterns Over Water",
                    "Marlow Fern",
                    &sung(),
                ),
                candidate(Provider::Lrclib, "Lanterns Over Water", "Ada Quill", plain),
                candidate(
                    Provider::Lrclib,
                    "Lanterns Over Water (Live at the Aldermoor Tidal Festival)",
                    "Marlow Fern, the Aldermoor Tidal Choir and Friends",
                    "[00:12.00]Lanterns, lanterns",
                ),
            ],
            ..SearchOutcome::default()
        }
    }

    /// A provider that asks nothing online, on a folder of its own that goes with it.
    pub struct Store {
        pub provider: LyricsProvider,
        pub dir: PathBuf,
    }

    impl Store {
        pub fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "encore-lyrics-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let dir = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("cache")).expect("a folder");
            Self {
                provider: provider(&dir),
                dir,
            }
        }

        /// Puts `text` where the lyrics that LRCLIB had for the song `key` are.
        pub fn cache(&self, key: &SongKey, text: &str) {
            let name = format!("{}.lrc", sources::cache_key(key));
            let text = format!("[source:lrclib]\n{text}");
            std::fs::write(self.dir.join("cache").join(name), text).expect("a file");
        }

        /// Waits until it is known what lyrics the song `key` has.
        pub fn wait(&self, key: &SongKey) {
            self.provider.request(key);
            let start = Instant::now();
            while matches!(self.provider.get(key), LyricsState::Loading) {
                assert!(start.elapsed() < Duration::from_secs(10), "no answer");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    impl Drop for Store {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn provider(dir: &Path) -> LyricsProvider {
        let config = LyricsConfig {
            music_dir: None,
            local_dir: dir.join("local"),
            manual_dir: dir.join("manual"),
            cache_dir: Some(dir.join("cache")),
            online: false,
        };
        LyricsProvider::new(config, Box::new(|| {}))
    }

    /// A provider that has no lyrics for any song, on a folder that does not exist.
    pub fn nothing() -> &'static LyricsProvider {
        static NOTHING: LazyLock<LyricsProvider> = LazyLock::new(|| {
            let name = format!("encore-no-lyrics-{}", std::process::id());
            provider(&std::env::temp_dir().join(name))
        });
        &NOTHING
    }

    impl LyricsPage {
        /// The draft, which there is once the page has shown with a song.
        pub fn draft(&mut self) -> &mut Draft {
            self.draft.as_mut().expect("a draft")
        }

        /// The ids of the search field and the editor.
        pub fn fields(&self) -> [Id; 2] {
            let editor = self.draft.as_ref().map(editor_id);
            [Id::unique("lyrics-search-field"), editor.expect("a draft")]
        }

        /// Answers the file dialog as if it were open.
        pub fn pick(&mut self, path: &Path, shows: bool) {
            self.picked(PickResult::Picked(path.to_owned()), shows);
        }

        /// Puts the page into the states that `given` names, for a picture.
        pub fn pose(&mut self, given: &str) {
            let draft = self.draft();
            let has = |state: &str| given.split(',').any(|given| given == state);
            if has("results") {
                found(draft, results());
            }
            if has("searching") {
                draft.searching(1);
            }
            if has("nothing") {
                found(draft, SearchOutcome::default());
            }
            if has("failed") {
                let failures = [Provider::Lrclib, Provider::Kugou].map(|provider| ProviderError {
                    provider,
                    message: "timeout: global".into(),
                });
                let failures = failures.to_vec();
                found(
                    draft,
                    SearchOutcome {
                        failures,
                        ..SearchOutcome::default()
                    },
                );
            }
            if has("file") {
                draft.add_file("slow-harbour.txt", "One line\nAnother one".into(), true);
            }
            if has("edited") {
                let text = draft.text().replacen("Paper boats", "Little boats", 1);
                draft.edit(text);
            }
            if has("second") {
                let id = draft.rows()[1].id;
                draft.select(id);
            }
            if has("performers") {
                draft.ask = Some(Ask::Performers);
            }
            if has("delete") {
                draft.ask = Some(Ask::Delete);
            }
            if has("error") {
                draft.error = Some("Couldn't read slow-harbour.txt: permission denied".into());
            }
            draft.timing = has("timing");
            if has("syncing") {
                let plain: Vec<String> = sung()
                    .lines()
                    .map(|line| line[tags(line)..].to_owned())
                    .collect();
                draft.edit(plain.join("\n"));
                draft.start_sync();
                let sync = draft.sync.as_mut().expect("a pass");
                for i in 0..9 {
                    sync.session.stamp(Duration::from_millis(6400 + 4120 * i));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use encore::lyrics::lrc::parse_lrc;
    use encore::lyrics::{Origin, PasteError};

    use super::samples::song;
    use super::sync::{sync_key, SyncKey};
    use super::*;

    fn press(key: Key, repeat: bool, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers,
        }
    }

    #[test]
    fn playback_keys_by_view() {
        use PlaybackKey::*;
        let none = Modifiers::NONE;
        let alt = Modifiers::ALT;
        let keys = [
            (Key::ArrowLeft, SeekBack),
            (Key::ArrowRight, SeekForward),
            (Key::P, TogglePause),
        ];
        for typing in [false, true] {
            for (key, does) in keys {
                // Alt works whether or not a text field has the keyboard.
                assert_eq!(playback_key(key, alt, typing), Some(does));
                // Alone they act only while none has it.
                let alone = (!typing).then_some(does);
                assert_eq!(playback_key(key, none, typing), alone);
                // Other combinations are left alone: Shift selects, Ctrl moves by word.
                for m in [Modifiers::SHIFT, Modifiers::CTRL, Modifiers::COMMAND] {
                    assert_eq!(playback_key(key, m, typing), None, "{key:?} {m:?}");
                }
            }
            assert_eq!(playback_key(Key::Y, alt, typing), None);
            assert_eq!(playback_key(Key::Space, none, typing), None);
        }
        // The sync view has its own keys and steps.
        assert_eq!(sync_key(Key::ArrowLeft), Some(SyncKey::SeekBack));
        assert_eq!(sync_key(Key::ArrowRight), Some(SyncKey::SeekForward));
        assert_eq!(sync_key(Key::P), Some(SyncKey::TogglePause));
        assert!(crate::ui::SYNC_STEP < SEEK_STEP);
    }

    #[test]
    fn a_playback_key_is_taken_whole() {
        let mut events = vec![
            press(Key::P, false, Modifiers::ALT),
            Event::Text("p".into()),
            press(Key::P, true, Modifiers::ALT),
            Event::Text("p".into()),
            press(Key::A, false, Modifiers::NONE),
            Event::Text("a".into()),
            press(Key::P, false, Modifiers::NONE),
            Event::Text("p".into()),
        ];
        let kept = events[4..].to_vec();
        let keys = take_playback_keys(&mut events, true);
        assert_eq!(keys, [PlaybackKey::TogglePause]);
        assert_eq!(events, kept);
    }

    #[test]
    fn positions_and_offsets() {
        let ms = Duration::from_millis;
        assert_eq!(fmt_position(ms(62_345)), "01:02.35");
        assert_eq!(fmt_position(ms(62_344)), "01:02.34");
        assert_eq!(fmt_offset(0), "0.0 s");
        assert_eq!(fmt_offset(300), "+0.3 s");
        assert_eq!(fmt_offset(-1250), "−1.25 s");
        assert_eq!(fmt_offset(-5), "−0.005 s");
    }

    #[test]
    fn what_a_row_says() {
        let mut draft = Draft::new(song("A"));
        samples::found(&mut draft, samples::results());
        let row = &draft.rows()[0];
        assert_eq!(row_facts(row, None), "KuGou, synced, 3:25");
        let adjustments = Adjustments {
            offset_ms: 300,
            stretch: true,
        };
        let facts = row_facts(row, Some((adjustments, true)));
        assert_eq!(facts, "KuGou, synced, 3:25, +0.3 s, stretched");
        let facts = row_facts(row, Some((adjustments, false)));
        assert_eq!(facts, "KuGou, synced, 3:25, +0.3 s");
        assert_eq!(editor_facts(row), "KuGou, synced, 50 lines");

        draft.add_file("a.lrc", "One\n\nTwo".into(), true);
        let row = draft.selected().expect("the file");
        assert_eq!(row_facts(row, None), "Plain, 2 lines");
        draft.edit("One".into());
        let row = draft.selected().expect("the file");
        assert_eq!(editor_facts(row), "Plain, 1 line, edited");
        draft.edit("[ar:x]\n  ".into());
        let row = draft.selected().expect("the file");
        assert_eq!(row_facts(row, None), "No lyric lines");
    }

    #[test]
    fn tags_end_where_the_words_begin() {
        for (line, words) in [
            ("[00:01.00]One", "One"),
            ("[00:01.00][00:09.00]  One [two]", "One [two]"),
            ("  One", "  One"),
            ("[00:01", "[00:01"),
            ("[00:01.00]", ""),
        ] {
            assert_eq!(&line[tags(line)..], words, "{line}");
        }
    }

    const LRC: &str = "[00:01.00]Lanterns over water\n[00:02.00]Paper boats are leaving\n\
        [00:03.00]Sing the harbour home\n[00:04.00]Every window burning\n";

    #[test]
    fn performer_texts() {
        let singers = |pasted: &str| {
            let singers = Singers::from_pasted(pasted, &parse_lrc(LRC));
            singers.expect("performers")
        };
        let info = |synced, singers: Option<Singers>| LyricsInfo {
            origin: Origin::Manual,
            synced,
            text: Arc::from(LRC),
            adjustments: Adjustments::default(),
            length: None,
            can_stretch: false,
            singers: singers.map(Arc::new),
        };
        let label = |singers| performers_label(Some(&info(true, singers)));
        assert_eq!(label(None).as_deref(), Some("Signed by the song's artist"));
        let one = singers(
            "[Verse: Ana]\nLanterns over water\nPaper boats are leaving\n\
             Sing the harbour home\nEvery window burning",
        );
        assert_eq!(performers_summary(&one), "1 section: Ana");
        let many = singers(
            "[A: Ana]\nLanterns over water\n[B: Bo & Cy]\nPaper boats are leaving\n\
             [C: Ana]\nSing the harbour home\n[D: Dee]\nEvery window burning",
        );
        assert_eq!(performers_summary(&many), "4 sections: Ana, Bo & Cy, Dee");
        let named = label(Some(many));
        assert_eq!(named.as_deref(), Some("Performers: Ana, Bo & Cy, Dee"));
        // Lyrics without times, and none at all, have no performers.
        assert_eq!(performers_label(Some(&info(false, None))), None);
        assert_eq!(performers_label(None), None);

        for (error, text) in [
            (
                SaveError::Paste(PasteError::NoHeadings),
                "No headings like [Verse 1: Name] in the pasted text",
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

    #[test]
    fn a_draft_has_a_position_only_while_its_song_is_the_players() {
        let draft = Draft::new(song("A"));
        let (a, b) = (song("A"), song("B"));
        let elapsed = |song| {
            let now = Now {
                song,
                position: Duration::from_secs(9),
                playing: true,
                typing: false,
            };
            now.elapsed(&draft)
        };
        assert_eq!(elapsed(Some(&a)), Some(Duration::from_secs(9)));
        assert_eq!(elapsed(Some(&b)), None);
        assert_eq!(elapsed(None), None);
    }
}
