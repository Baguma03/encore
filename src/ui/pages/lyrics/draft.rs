//! What the Lyrics page works on: the lyrics found and written for one song, the edits of each and
//! which of them the editor shows. The rules here keep edits until they are saved or reset, or
//! another song takes their place.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use egui::Event;
use encore::lyrics::lrc::parse_lrc;
use encore::lyrics::search::{Candidate, SearchOutcome, SearchRequest, SearchState};
use encore::lyrics::sync_edit::{SyncDoc, SyncSession};
use encore::lyrics::{Lyrics, LyricsInfo, Origin, SongKey};

use crate::player::SongInfo;

/// How long the clipboard has to answer a request for the performers, in seconds.
pub const PASTE_WAIT: f64 = 2.0;
const NO_CLIPBOARD_TEXT: &str = "There is no text on the clipboard";

/// Where the lyrics of a row are from, in the order of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// The lyrics that the display shows.
    Used,
    /// Typed or pasted into the empty editor.
    Own,
    /// A file that was added.
    File,
    /// The result of a search.
    Found,
}

/// What there is to say about the text of some lyrics.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub synced: bool,
    /// How many lines have words.
    pub lines: usize,
    /// The first of them.
    pub first: String,
    /// There is a lyric line, which may be without words.
    pub any: bool,
}

impl About {
    pub fn of(text: &str) -> Self {
        let lyrics = parse_lrc(text);
        let texts: Vec<&str> = match &lyrics {
            Lyrics::Synced(lines) => lines.iter().map(|line| line.text.trim()).collect(),
            Lyrics::Plain(lines) => lines.iter().map(|line| line.trim()).collect(),
        };
        let mut words = texts.into_iter().filter(|text| !text.is_empty());
        let first = words.next().map(str::to_owned);
        Self {
            synced: matches!(lyrics, Lyrics::Synced(_)),
            lines: usize::from(first.is_some()) + words.count(),
            first: first.unwrap_or_default(),
            any: !lyrics.is_empty(),
        }
    }

    /// "synced" or "plain".
    pub fn kind(&self) -> &'static str {
        if self.synced {
            "synced"
        } else {
            "plain"
        }
    }

    /// "58 lines".
    pub fn count(&self) -> String {
        let s = if self.lines == 1 { "" } else { "s" };
        format!("{} line{s}", self.lines)
    }
}

/// Some lyrics in the list, with the text that the editor has for them.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// No other row of any song has it, so the editor's undo stays within the row.
    pub id: u64,
    pub kind: Kind,
    pub title: String,
    pub artist: String,
    /// What the lyrics are from, or nothing where the title says it.
    pub from: &'static str,
    pub length: Option<Duration>,
    /// The text as it is edited, and as it was before.
    text: String,
    original: String,
    about: About,
}

impl Row {
    fn new(kind: Kind, title: &str, text: String) -> Self {
        Self {
            id: next_id(),
            kind,
            title: title.trim().to_owned(),
            artist: String::new(),
            from: "",
            length: None,
            about: About::of(&text),
            original: text.clone(),
            text,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn about(&self) -> &About {
        &self.about
    }

    pub fn edited(&self) -> bool {
        self.text != self.original
    }

    fn set_text(&mut self, text: String) {
        self.about = About::of(&text);
        self.text = text;
    }
}

/// An id that nothing has had yet.
fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The lyrics that a song has now.
#[derive(Clone, Copy, Debug)]
pub enum InUse<'a> {
    /// They are still looked up.
    Unknown,
    None,
    Found(&'a LyricsInfo),
}

/// What `origin` is called in the list.
pub fn origin_name(origin: Origin) -> &'static str {
    match origin {
        Origin::Manual => "Saved lyrics",
        Origin::Sidecar => "File beside the song",
        Origin::Local => "Lyrics folder",
        Origin::Cache(provider) | Origin::Online(provider) => provider.name(),
    }
}

/// What the selected row asks before it does it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Whether to delete the saved lyrics.
    Delete,
    /// What to do about the performers.
    Performers,
}

/// What the last search came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Searched {
    /// Results, though maybe without those of a source that failed.
    Found(Option<String>),
    Nothing,
    Instrumental,
    /// No results, and what failed.
    Failed(String),
}

/// The state of the sync view.
pub struct SyncState {
    pub session: SyncSession,
    /// Scroll the next line to stamp into view on the next frame.
    pub scroll: bool,
}

/// The draft of the page for one song.
pub struct Draft {
    song: SongInfo,
    key: SongKey,
    pub query: String,
    /// The running search that was started for this draft.
    token: Option<u64>,
    searched: Option<Searched>,
    rows: Vec<Row>,
    /// The id of the row in the editor.
    selected: Option<u64>,
    /// The id of the editor while no row is selected, and of the row that its text gets.
    blank: u64,
    pub timing: bool,
    /// The pass of the sync view over the editor's text, while that is open.
    pub sync: Option<SyncState>,
    pub ask: Option<Ask>,
    /// When the request for the clipboard's text that is still open was made, in egui's time.
    paste: Option<f64>,
    pub error: Option<String>,
}

impl Draft {
    pub fn new(song: SongInfo) -> Self {
        Self {
            key: song.lyrics_key(),
            song,
            query: String::new(),
            token: None,
            searched: None,
            rows: vec![],
            selected: None,
            blank: next_id(),
            timing: false,
            sync: None,
            ask: None,
            paste: None,
            error: None,
        }
    }

    pub fn song(&self) -> &SongInfo {
        &self.song
    }

    pub fn key(&self) -> &SongKey {
        &self.key
    }

    /// Whether `song` is the one that the draft is for. The album and the length do not count, as a
    /// player may know them later than the rest.
    pub fn is_for(&self, song: &SongInfo) -> bool {
        let of = |song: &SongInfo| {
            let SongInfo {
                file,
                artist,
                title,
                ..
            } = song;
            [file, artist, title].map(String::clone)
        };
        of(&self.song) == of(song)
    }

    /// Takes over what is known of the song by now, which the draft has to be [for](Self::is_for).
    pub fn update_song(&mut self, song: &SongInfo) {
        let key = song.lyrics_key();
        if key != self.key {
            self.key = key;
            self.song = song.clone();
        }
    }

    /// "Artist - Title" of the song, the search field's hint and what Fill enters.
    pub fn song_query(&self) -> String {
        let parts = [self.song.artist.trim(), self.song.title.trim()];
        let parts = parts.into_iter().filter(|part| !part.is_empty());
        parts.collect::<Vec<_>>().join(" - ")
    }

    /// The search for the field's text, or for the song's own title and artist when it is blank.
    pub fn request(&self) -> SearchRequest {
        let mut request = SearchRequest::from_key(&self.key);
        let query = self.query.trim();
        if !query.is_empty() {
            request.query = Some(query.to_owned());
        }
        request
    }

    // ---------------------------------------------------------------------------------------------
    // The list

    /// Every row, in the order of the list.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn selected(&self) -> Option<&Row> {
        self.rows.iter().find(|row| Some(row.id) == self.selected)
    }

    fn selected_mut(&mut self) -> Option<&mut Row> {
        let selected = self.selected;
        self.rows.iter_mut().find(|row| Some(row.id) == selected)
    }

    /// Puts `row` after those of its kind and of the kinds before it.
    fn insert(&mut self, row: Row) {
        let at = self.rows.iter().position(|other| other.kind > row.kind);
        self.rows.insert(at.unwrap_or(self.rows.len()), row);
    }

    /// Shows the row `id` in the editor, with the edits that it has.
    pub fn select(&mut self, id: u64) {
        if self.selected == Some(id) || !self.rows.iter().any(|row| row.id == id) {
            return;
        }
        // One that was typed and is empty again has nothing to come back to.
        let left = self.selected.replace(id);
        self.rows
            .retain(|row| !(Some(row.id) == left && row.kind == Kind::Own && row.text.is_empty()));
        self.ask = None;
        self.error = None;
    }

    /// Follows the lyrics in use with their row, and selects it while there is nothing in the
    /// editor. Edits of them are kept: a [reset](Self::reset) then leads to what is in use now.
    /// While a sync pass is open nothing changes.
    pub fn refresh_used(&mut self, used: InUse<'_>) {
        let info = match used {
            InUse::Unknown => return,
            _ if self.sync.is_some() => return,
            InUse::None => None,
            InUse::Found(info) => Some(info),
        };
        let place = self.rows.iter().position(|row| row.kind == Kind::Used);
        match (info, place) {
            (Some(info), place) => {
                let place = place.unwrap_or_else(|| {
                    self.rows.insert(0, Row::new(Kind::Used, "", String::new()));
                    0
                });
                let row = &mut self.rows[place];
                row.title = self.song.title.trim().to_owned();
                row.artist = self.song.artist.trim().to_owned();
                row.from = origin_name(info.origin);
                row.length = info.length;
                if row.original != *info.text {
                    if !row.edited() {
                        // The editor has another text, which the undo of this one does not reach.
                        let id = next_id();
                        if self.selected == Some(row.id) {
                            self.selected = Some(id);
                        }
                        row.id = id;
                        row.set_text(info.text.to_string());
                    }
                    row.original = info.text.to_string();
                }
                self.selected.get_or_insert(row.id);
            }
            (None, Some(place)) if self.rows[place].edited() => {
                let mut row = self.rows.remove(place);
                row.kind = Kind::Own;
                row.from = "";
                row.length = None;
                row.original.clear();
                self.insert(row);
            }
            (None, Some(place)) => {
                let gone = self.rows.remove(place).id;
                if self.selected == Some(gone) {
                    self.selected = None;
                    self.ask = None;
                }
            }
            (None, None) => {}
        }
    }

    /// Adds the lyrics file `name`, and has the editor show it if `show` says so and no sync pass
    /// is open. It takes the place of the last one unless that has edits, or stays in the editor.
    pub fn add_file(&mut self, name: &str, text: String, show: bool) {
        let show = show && self.sync.is_none();
        let last = self.rows.iter().rposition(|row| row.kind == Kind::File);
        if let Some(last) = last {
            let row = &self.rows[last];
            if !row.edited() && (show || self.selected != Some(row.id)) {
                self.rows.remove(last);
            }
        }
        let row = Row::new(Kind::File, name, text);
        let id = row.id;
        self.insert(row);
        if show {
            self.select(id);
            self.timing = false;
            self.error = None;
        }
    }

    /// Records a started search. The rows of the one before go, but for those with edits and the
    /// selected one.
    pub fn searching(&mut self, token: u64) {
        self.token = Some(token);
        self.searched = None;
        let selected = self.selected;
        self.rows
            .retain(|row| row.kind != Kind::Found || row.edited() || Some(row.id) == selected);
    }

    pub fn is_searching(&self) -> bool {
        self.token.is_some()
    }

    /// What the last search came to, while no other runs.
    pub fn searched(&self) -> Option<&Searched> {
        self.searched.as_ref()
    }

    /// Takes the results of this draft's search from the searcher's state.
    pub fn poll_search(&mut self, state: &SearchState) {
        match state {
            SearchState::Done(token, outcome) if self.token == Some(*token) => {
                self.token = None;
                self.take_outcome(outcome);
            }
            // The search was cancelled.
            SearchState::Idle => self.token = None,
            _ => {}
        }
    }

    fn take_outcome(&mut self, outcome: &SearchOutcome) {
        let failures = outcome.failures.iter();
        let failures: Vec<String> = failures
            .map(|f| format!("{}: {}", f.provider, f.message))
            .collect();
        let failed = (!failures.is_empty()).then(|| failures.join(". "));
        self.searched = Some(match failed {
            failed if !outcome.candidates.is_empty() => Searched::Found(failed),
            _ if outcome.instrumental => Searched::Instrumental,
            Some(failed) => Searched::Failed(failed),
            None => Searched::Nothing,
        });
        for found in &outcome.candidates {
            let row = found_row(found);
            // One that is there from the search before is not listed twice.
            let kept = self.rows.iter().any(|kept| {
                kept.kind == Kind::Found
                    && (kept.from, &kept.title, &kept.artist, &kept.original)
                        == (row.from, &row.title, &row.artist, &row.original)
            });
            if !kept {
                self.rows.push(row);
            }
        }
    }

    // ---------------------------------------------------------------------------------------------
    // The editor

    /// The text in the editor.
    pub fn text(&self) -> &str {
        self.selected().map_or("", Row::text)
    }

    /// The id for the editor, which is the same as long as it is about the same lyrics.
    pub fn editor_id(&self) -> u64 {
        self.selected.unwrap_or(self.blank)
    }

    /// Takes over the editor's `text`. Text in an editor that has no row yet gets one.
    pub fn edit(&mut self, text: String) {
        if let Some(row) = self.selected_mut() {
            if row.text != text {
                row.set_text(text);
            }
            return;
        }
        if text.is_empty() {
            return;
        }
        let mut row = Row::new(Kind::Own, "Your text", String::new());
        row.id = std::mem::replace(&mut self.blank, next_id());
        row.set_text(text);
        self.selected = Some(row.id);
        self.insert(row);
    }

    /// Whether the text in the editor has edits.
    pub fn edited(&self) -> bool {
        self.selected().is_some_and(Row::edited)
    }

    /// Drops the edits of the selected row alone. Typed text goes with its row.
    pub fn reset(&mut self) {
        let Some(row) = self.selected_mut() else {
            return;
        };
        let text = row.original.clone();
        row.set_text(text);
        if row.kind == Kind::Own {
            let id = row.id;
            self.rows.retain(|row| row.id != id);
            self.selected = None;
        }
    }

    /// Whether the editor has at least one lyric line that is not in use as it is.
    pub fn can_save(&self) -> bool {
        self.selected()
            .is_some_and(|row| (row.kind != Kind::Used || row.edited()) && row.about.any)
    }

    /// Whether there are edits that saving the editor's text discards: those of the other rows.
    pub fn save_discards_edits(&self) -> bool {
        let mut others = self.rows.iter().filter(|row| Some(row.id) != self.selected);
        self.can_save() && others.any(Row::edited)
    }

    /// Whether the editor has lyric lines to time.
    pub fn can_sync(&self) -> bool {
        self.selected().is_some_and(|row| row.about.any)
    }

    /// Opens the sync view on the editor's text.
    pub fn start_sync(&mut self) {
        if self.can_sync() {
            self.sync = Some(SyncState {
                session: SyncSession::new(SyncDoc::parse(self.text())),
                scroll: true,
            });
            self.timing = false;
            self.ask = None;
            self.error = None;
        }
    }

    /// Closes the sync view, writing its lines back into the editor as LRC.
    pub fn apply_sync(&mut self) {
        if let Some(sync) = self.sync.take() {
            self.edit(sync.session.doc.to_text(self.song.duration));
        }
    }

    /// Closes the sync view and leaves the editor as it was.
    pub fn cancel_sync(&mut self) {
        self.sync = None;
    }

    // ---------------------------------------------------------------------------------------------
    // The clipboard

    /// Opens a request for the clipboard's text at the input time `now`. False while one is open
    /// already, whose answer is still to come.
    pub fn request_paste(&mut self, now: f64) -> bool {
        let free = self.paste.is_none();
        self.paste.get_or_insert(now);
        free
    }

    /// Takes the answer to the open request out of a frame's `events`: the first pasted text. Every
    /// other paste stays in the events for the text fields. A request without an answer ends after
    /// [`PASTE_WAIT`] with an error.
    pub fn take_paste(&mut self, events: &mut Vec<Event>, now: f64) -> Option<String> {
        if now - self.paste? >= PASTE_WAIT {
            self.paste = None;
            self.error = Some(NO_CLIPBOARD_TEXT.into());
            return None;
        }
        let index = events.iter().position(|e| matches!(e, Event::Paste(_)))?;
        let Event::Paste(text) = events.remove(index) else {
            return None;
        };
        self.paste = None;
        Some(text)
    }

    /// Time left at `now` for the open request's answer.
    pub fn paste_wait(&self, now: f64) -> Option<Duration> {
        let left = self.paste? + PASTE_WAIT - now;
        Some(Duration::from_secs_f64(left.max(0.0)))
    }

    /// Forgets the open request, without a word about it.
    pub fn drop_paste(&mut self) {
        self.paste = None;
    }
}

fn found_row(found: &Candidate) -> Row {
    let mut row = Row::new(Kind::Found, &found.title, found.text.clone());
    row.artist = found.artist.trim().to_owned();
    row.from = found.provider.name();
    row.length = found.duration;
    row
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use encore::lyrics::{Adjustments, Provider};

    use super::super::samples::{candidate, found, results, song};
    use super::*;

    fn info(text: &str) -> LyricsInfo {
        LyricsInfo {
            origin: Origin::Cache(Provider::Lrclib),
            synced: true,
            text: Arc::from(text),
            adjustments: Adjustments::default(),
            length: None,
            can_stretch: false,
            singers: None,
        }
    }

    fn used(draft: &mut Draft, text: &str) {
        draft.refresh_used(InUse::Found(&info(text)));
    }

    /// The kinds of the rows and their texts, in the order of the list.
    fn list(draft: &Draft) -> Vec<(Kind, &str)> {
        let rows = draft.rows().iter();
        rows.map(|row| (row.kind, row.text())).collect()
    }

    fn select(draft: &mut Draft, text: &str) {
        let row = draft.rows().iter().find(|row| row.text() == text);
        let id = row.expect(text).id;
        draft.select(id);
        assert_eq!(draft.text(), text);
    }

    fn outcome(texts: &[&str]) -> SearchOutcome {
        let candidates = texts.iter();
        let of = |text: &&str| candidate(Provider::Lrclib, "A", "Marlow Fern", text);
        SearchOutcome {
            candidates: candidates.map(of).collect(),
            ..SearchOutcome::default()
        }
    }

    #[test]
    fn requests_follow_the_field() {
        let mut d = Draft::new(song("Slow Harbour"));
        assert_eq!(d.song_query(), "Marlow Fern - Slow Harbour");
        let request = d.request();
        assert_eq!(request.query, None);
        assert_eq!(request.title, "Slow Harbour");
        assert_eq!(request.duration, Some(Duration::from_secs(203)));
        d.query = "  slow harbour  ".into();
        assert_eq!(d.request().query.as_deref(), Some("slow harbour"));
        d.query = "   ".into();
        assert_eq!(d.request().query, None);
    }

    #[test]
    fn search_outcomes_are_taken_by_token() {
        let mut d = Draft::new(song("A"));
        d.searching(4);
        d.poll_search(&SearchState::Searching(4));
        d.poll_search(&SearchState::Done(3, Arc::new(outcome(&["old"]))));
        assert!(d.is_searching() && d.rows().is_empty() && d.searched().is_none());
        d.poll_search(&SearchState::Done(4, Arc::new(outcome(&["one"]))));
        assert!(!d.is_searching());
        assert_eq!(list(&d), [(Kind::Found, "one")]);
        assert_eq!(d.searched(), Some(&Searched::Found(None)));
        d.searching(5);
        d.poll_search(&SearchState::Idle);
        assert!(!d.is_searching());
        found(&mut d, SearchOutcome::default());
        assert_eq!(d.searched(), Some(&Searched::Nothing));
    }

    #[test]
    fn the_list_has_one_order_and_each_row_can_be_selected_again() {
        let mut d = Draft::new(song("A"));
        found(&mut d, outcome(&["one", "two"]));
        d.add_file("a.lrc", "file".into(), false);
        // Nothing of that is in the editor until it is chosen.
        assert!(d.selected().is_none() && d.text().is_empty());
        d.edit("typed".into());
        used(&mut d, "used");
        let order = [
            (Kind::Used, "used"),
            (Kind::Own, "typed"),
            (Kind::File, "file"),
            (Kind::Found, "one"),
            (Kind::Found, "two"),
        ];
        assert_eq!(list(&d), order);
        assert_eq!(d.text(), "typed");
        for _ in 0..2 {
            for (_, text) in order {
                select(&mut d, text);
            }
        }
        assert_eq!(list(&d), order);
    }

    #[test]
    fn edits_survive_other_rows_and_a_new_search() {
        let mut d = Draft::new(song("A"));
        used(&mut d, "used");
        found(&mut d, outcome(&["one", "two", "three", "four"]));
        d.edit("used, mine".into());
        select(&mut d, "one");
        d.edit("one, mine".into());
        select(&mut d, "used, mine");
        select(&mut d, "one, mine");
        select(&mut d, "three");
        // The rows with edits and the selected one stand before the new results.
        d.searching(9);
        let kept = [
            (Kind::Used, "used, mine"),
            (Kind::Found, "one, mine"),
            (Kind::Found, "three"),
        ];
        assert_eq!(list(&d), kept);
        assert_eq!(d.text(), "three");
        found(&mut d, outcome(&["five", "three", "one"]));
        assert_eq!(list(&d)[..3], kept);
        // What is there already is not there twice.
        assert_eq!(list(&d)[3..], [(Kind::Found, "five")]);
        // Reset is for the selected one alone.
        select(&mut d, "used, mine");
        d.reset();
        assert_eq!((d.text(), d.edited()), ("used", false));
        select(&mut d, "one, mine");
        assert!(d.edited());
    }

    #[test]
    fn saving_discards_the_edits_of_the_other_rows_alone() {
        let mut d = Draft::new(song("A"));
        used(&mut d, "one");
        d.searching(1);
        d.poll_search(&SearchState::Done(1, outcome(&["two", "three"]).into()));
        assert!(!d.save_discards_edits());
        d.edit("one, edited".into());
        assert!(d.can_save() && !d.save_discards_edits());
        select(&mut d, "two");
        assert!(d.can_save() && d.save_discards_edits());
        d.edit("two, edited".into());
        assert!(d.save_discards_edits());
        // Nothing can be saved, so nothing goes.
        d.edit(String::new());
        assert!(!d.can_save() && !d.save_discards_edits());
        d.reset();
        select(&mut d, "one, edited");
        assert!(d.can_save() && !d.save_discards_edits());
        d.reset();
        select(&mut d, "two");
        assert!(d.can_save() && !d.save_discards_edits());
        // Those in use have no edits to save.
        d.edit("two, edited".into());
        select(&mut d, "one");
        assert!(!d.can_save() && !d.save_discards_edits());
    }

    #[test]
    fn typed_text_has_a_row_of_its_own() {
        let mut d = Draft::new(song("A"));
        d.edit(String::new());
        assert!(d.rows().is_empty());
        let editor = d.editor_id();
        d.edit("m".into());
        // The field stays the same one, with its keyboard and its undo.
        assert_eq!(d.editor_id(), editor);
        d.edit("mine".into());
        let row = d.selected().expect("a row");
        assert_eq!((row.kind, &row.title[..]), (Kind::Own, "Your text"));
        assert!(row.edited() && d.can_save());
        // Neither lyrics that are found meanwhile nor a search take its place.
        used(&mut d, "used");
        found(&mut d, outcome(&["one"]));
        assert_eq!(d.text(), "mine");
        select(&mut d, "one");
        select(&mut d, "mine");
        d.reset();
        assert!(d.text().is_empty() && !d.can_save());
        assert_eq!(list(&d), [(Kind::Used, "used"), (Kind::Found, "one")]);
        // What is typed next is another text with an undo of its own.
        assert_ne!(d.editor_id(), editor);
        d.edit("again".into());
        d.edit(String::new());
        assert_eq!(d.rows().len(), 3);
        select(&mut d, "one");
        assert_eq!(d.rows().len(), 2);
    }

    #[test]
    fn undo_stays_within_a_row() {
        let mut d = Draft::new(song("A"));
        let mut seen = vec![d.editor_id()];
        used(&mut d, "used");
        seen.push(d.editor_id());
        // The unedited lyrics are others now, and so is their undo.
        used(&mut d, "newer");
        seen.push(d.editor_id());
        d.add_file("a.lrc", "file".into(), true);
        seen.push(d.editor_id());
        let mut unique = seen.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), seen.len());
        select(&mut d, "newer");
        assert_eq!(d.editor_id(), seen[2]);
        d.edit("mine".into());
        used(&mut d, "newest");
        assert_eq!(d.editor_id(), seen[2]);
    }

    #[test]
    fn the_lyrics_in_use_follow_while_unedited() {
        let mut d = Draft::new(song("A"));
        used(&mut d, "one");
        used(&mut d, "two");
        assert_eq!(d.text(), "two");
        assert!(!d.can_save());
        d.refresh_used(InUse::Unknown);
        assert_eq!(d.text(), "two");
        d.refresh_used(InUse::None);
        assert!(d.selected().is_none() && d.rows().is_empty());
        used(&mut d, "three");
        d.edit("mine".into());
        assert!(d.can_save());
        used(&mut d, "four");
        assert_eq!(d.text(), "mine");
        // A reset leads to what is in use now.
        d.reset();
        assert_eq!(d.text(), "four");
        // Edits stay when the lyrics are deleted.
        d.edit("mine".into());
        d.refresh_used(InUse::None);
        assert_eq!(list(&d), [(Kind::Own, "mine")]);
        assert!(d.edited() && d.can_save());
        assert_eq!(d.text(), "mine");
        used(&mut d, "five");
        assert_eq!(d.text(), "mine");
    }

    #[test]
    fn a_file_takes_the_place_of_the_last_only_without_edits() {
        let mut d = Draft::new(song("A"));
        d.timing = true;
        d.add_file("a.lrc", "a".into(), true);
        assert!(!d.timing && d.can_save());
        assert_eq!(d.selected().expect("a row").title, "a.lrc");
        d.add_file("b.lrc", "b".into(), true);
        assert_eq!(list(&d), [(Kind::File, "b")]);
        d.edit("b, mine".into());
        d.add_file("c.lrc", "c".into(), true);
        assert_eq!(list(&d), [(Kind::File, "b, mine"), (Kind::File, "c")]);
        assert_eq!(d.text(), "c");
        d.add_file("d.lrc", "d".into(), true);
        assert_eq!(list(&d), [(Kind::File, "b, mine"), (Kind::File, "d")]);
        // One that comes while the page is hidden leaves the editor alone.
        d.timing = true;
        d.add_file("e.lrc", "e".into(), false);
        assert!(d.timing);
        assert_eq!(d.text(), "d");
        assert_eq!(list(&d)[1..], [(Kind::File, "d"), (Kind::File, "e")]);
    }

    #[test]
    fn a_song_is_another_by_file_artist_or_title() {
        let mut d = Draft::new(SongInfo {
            album: String::new(),
            duration: None,
            ..song("A")
        });
        d.edit("mine".into());
        // The album and the length come later, and the draft goes on for them.
        let known = song("A");
        assert!(d.is_for(&known));
        assert_ne!(*d.key(), known.lyrics_key());
        d.update_song(&known);
        assert_eq!(*d.key(), known.lyrics_key());
        assert_eq!(d.song().duration, known.duration);
        assert_eq!(d.text(), "mine");
        for other in [
            SongInfo {
                file: "other.flac".into(),
                ..song("A")
            },
            SongInfo {
                artist: "Ada Quill".into(),
                ..song("A")
            },
            SongInfo {
                title: "B".into(),
                ..song("A")
            },
        ] {
            assert!(!d.is_for(&other), "{other:?}");
        }
    }

    #[test]
    fn a_sync_pass_applies_or_leaves_the_editor() {
        let mut d = Draft::new(song("A"));
        d.start_sync();
        assert!(d.sync.is_none());
        d.add_file("a.txt", "One\nTwo".into(), true);
        d.timing = true;
        d.start_sync();
        assert!(!d.timing);
        let stamp = |d: &mut Draft, ms| {
            let sync = d.sync.as_mut().expect("a pass");
            sync.session.stamp(Duration::from_millis(ms));
        };
        stamp(&mut d, 1500);
        d.cancel_sync();
        assert!(d.sync.is_none() && !d.edited());
        assert_eq!(d.text(), "One\nTwo");
        d.start_sync();
        stamp(&mut d, 1500);
        stamp(&mut d, 3000);
        d.apply_sync();
        assert!(d.sync.is_none() && d.can_save());
        let timed = "[length:03:23.00]\n[00:01.50]One\n[00:03.00]Two\n";
        assert_eq!(d.text(), timed);
        d.reset();
        assert_eq!(d.text(), "One\nTwo");
    }

    #[test]
    fn nothing_reaches_an_open_sync_pass() {
        let mut d = Draft::new(song("A"));
        used(&mut d, "One\nTwo");
        d.start_sync();
        let sync = d.sync.as_mut().expect("a pass");
        sync.session.stamp(Duration::from_millis(1500));
        let before = d.selected().expect("a row").clone();
        used(&mut d, "Another\ntext");
        d.refresh_used(InUse::None);
        d.add_file("b.lrc", "b".into(), true);
        d.add_file("c.lrc", "c".into(), true);
        d.update_song(&SongInfo {
            duration: Some(Duration::from_secs(204)),
            ..song("A")
        });
        found(&mut d, results());
        assert_eq!(d.selected(), Some(&before));
        // The file is in the list, for later.
        assert_eq!(list(&d)[1], (Kind::File, "c"));
        d.apply_sync();
        assert!(d.text().contains("[00:01.50]One\nTwo"), "{}", d.text());
        // The lyrics in use follow again.
        used(&mut d, "Another");
        assert!(d.edited());
        d.reset();
        assert_eq!(d.text(), "Another");
    }

    #[test]
    fn what_can_be_saved_has_a_line() {
        let mut d = Draft::new(song("A"));
        d.add_file("a.lrc", "[ar:x]\n".into(), true);
        assert!(!d.can_save() && !d.can_sync());
        d.edit("[ar:x]\nOne".into());
        assert!(d.can_save() && d.can_sync());
        d.edit(String::new());
        assert!(!d.can_save() && !d.can_sync());
    }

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
        assert_eq!(taken.as_deref(), Some("first"));
        let left = [Event::Text("x".into()), Event::Paste("second".into())];
        assert_eq!(events, left);

        // The request is answered: the next one stays, and no error follows.
        assert_eq!(d.take_paste(&mut events, 20.0), None);
        assert_eq!(events, left);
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
        assert_eq!(d.error.as_deref(), Some(NO_CLIPBOARD_TEXT));
        assert_eq!(d.paste_wait(12.0), None);
        assert!(d.request_paste(12.0));
        // One that is dropped ends without a word.
        d.error = None;
        d.drop_paste();
        assert_eq!(d.take_paste(&mut events, 20.0), None);
        assert!(d.error.is_none());
    }
}
