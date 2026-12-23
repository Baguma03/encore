//! What Genius says about a song: its About text, and annotations on single lines.
//!
//! [`Genius`] asks for a song once per session, keeps the answers in the cache folder
//! ([`crate::paths::genius_cache_dir`]) and places the annotations on the lyrics that are
//! shown, all on background threads. Songs that are not wanted any more before their turn has
//! come are never asked for. Without a token it does nothing.

pub mod client;
pub mod schedule;
pub mod text;

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::lyrics::align::{self, without_brackets, words};
use crate::lyrics::sources::{artists, cache_key, derive_title};
use crate::lyrics::{singers, Lyrics, SongKey};
use client::{Annotation, Api, Client, Error, Fetched, Token};

/// Format of the cache files; one of another version is not read.
const CACHE_VERSION: u32 = 1;
const DAY: u64 = 24 * 60 * 60;
/// Seconds for which a cached answer is used without asking again.
const FRESH: u64 = 30 * DAY;
/// The same for a song that Genius does not have.
const FRESH_MISS: u64 = 7 * DAY;
/// Delay before a song is asked for again after a failure.
const RETRY_FAILED: Duration = Duration::from_secs(2 * 60);
/// Delay before anything is sent again after Genius had too many requests.
const RETRY_BUSY: Duration = Duration::from_secs(10 * 60);
/// Finished pages that are kept.
const MAX_PAGES: usize = 8;
/// Words of an annotated fragment that are looked up in the lyrics.
const MAX_FRAGMENT: usize = 40;
/// Characters of a note's lemma.
const MAX_LEMMA: usize = 60;

/// The texts about one song, with the annotations placed on its lyrics.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// Differs between any two pages built.
    pub id: u64,
    /// The address of the song's page on genius.com.
    pub url: Option<String>,
    pub about: Vec<Paragraph>,
    /// Ordered by line.
    pub notes: Vec<Note>,
}

impl Page {
    /// Whether it has neither an About text nor notes.
    pub fn is_empty(&self) -> bool {
        self.about.is_empty() && self.notes.is_empty()
    }
}

/// The sentences of a paragraph.
pub type Paragraph = Vec<String>;

/// An annotation on a line of the lyrics.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// Counted as [`sung`](crate::lyrics::singers::sung) lists the lines.
    pub line: usize,
    /// The words it explains.
    pub lemma: String,
    pub text: Vec<Paragraph>,
    /// Written or confirmed by the artist.
    pub verified: bool,
    pub votes: i64,
}

// ---------------------------------------------------------------------------------------------
// Building a page

impl Page {
    /// Only synced lyrics get notes.
    fn new(fetched: &Fetched, lyrics: Option<&Lyrics>) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            // It can come from a cache file, which may hold anything.
            url: fetched
                .url
                .as_deref()
                .and_then(client::page_address)
                .map(str::to_owned),
            about: text::paragraphs(&fetched.about),
            notes: lyrics
                .filter(|lyrics| lyrics.is_synced())
                .map(|lyrics| place(&fetched.notes, lyrics))
                .unwrap_or_default(),
        }
    }
}

/// The words of a song and the line each of them is in.
#[derive(Default)]
struct SungWords {
    words: Vec<String>,
    lines: Vec<usize>,
}

impl SungWords {
    fn new(lines: impl Iterator<Item = Vec<String>>) -> Self {
        let mut all = Self::default();
        for (line, words) in lines.enumerate() {
            all.lines.extend(words.iter().map(|_| line));
            all.words.extend(words);
        }
        all
    }

    /// The line in which `fragment` starts.
    fn find(&self, fragment: &str) -> Option<usize> {
        let mut fragment = words(fragment);
        fragment.truncate(MAX_FRAGMENT);
        let found = align::find(&fragment, &self.words, &self.lines)?;
        self.lines.get(found.start).copied()
    }
}

/// Whether a line holds nothing but a heading such as `[Chorus]`.
fn is_heading(line: &str) -> bool {
    let line = line.trim();
    line.starts_with('[') && line.ends_with(']') && without_brackets(line).trim().is_empty()
}

/// Whether at least half the words of `line`, with or without its brackets, are among the words
/// of a line of the lyrics.
fn is_in(line: &str, sung: &[String]) -> bool {
    [line.to_owned(), without_brackets(line)]
        .iter()
        .map(|line| words(line))
        .any(|line| !line.is_empty() && align::align(&line, sung).len() * 2 >= line.len())
}

/// The annotations that have a text and whose fragment is in the lyrics, by line.
fn place(annotations: &[Annotation], lyrics: &Lyrics) -> Vec<Note> {
    let sung = singers::sung(lyrics);
    let whole = SungWords::new(sung.iter().map(|(_, line)| words(line)));
    // Sources differ in whether they write ad-libs down.
    let bare = SungWords::new(sung.iter().map(|(_, line)| words(&without_brackets(line))));
    let mut notes: Vec<Note> = annotations
        .iter()
        .filter_map(|annotation| {
            let text = text::paragraphs(&annotation.text);
            if text.is_empty() {
                return None;
            }
            let lines = annotation.fragment.lines();
            let lines: Vec<&str> = lines.filter(|line| !is_heading(line)).collect();
            let first = lines.iter().find(|line| !words(line).is_empty())?;
            let fragment = lines.join("\n");
            let line = whole
                .find(&fragment)
                .or_else(|| bare.find(&without_brackets(&fragment)))?;
            // The line it stands beside should have the words of the heading, which can differ
            // from the start of the fragment.
            let sung = words(sung[line].1);
            let heading = lines.iter().find(|line| is_in(line, &sung));
            Some(Note {
                line,
                lemma: lemma(heading.unwrap_or(first)),
                text,
                verified: annotation.verified,
                votes: annotation.votes,
            })
        })
        .collect();
    notes.sort_by_key(|note| note.line);
    notes
}

/// `line` shortened to [`MAX_LEMMA`] characters.
fn lemma(line: &str) -> String {
    let line = vec![vec![line.trim().to_owned()]];
    let (short, _) = text::excerpt(&line, 0, MAX_LEMMA, MAX_LEMMA);
    short.into_iter().flatten().collect()
}

// ---------------------------------------------------------------------------------------------
// The cache

/// What tells songs apart: all that [`client::find_song`] looks at. The first artist and the
/// title are not enough, since albums share titles such as "Intro", and artists record
/// a song alone and together.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Identity {
    /// The whole artist tag.
    artist: String,
    title: String,
    album: String,
}

impl Identity {
    /// `None` for a song without an artist or a title, which cannot be looked up.
    fn new(key: &SongKey) -> Option<Self> {
        let title = derive_title(key).to_lowercase();
        let has_artist = artists(&key.artist).iter().any(|name| !name.is_empty());
        (has_artist && !title.is_empty()).then(|| Self {
            artist: key.artist.trim().to_lowercase(),
            title,
            album: key.album.trim().to_lowercase(),
        })
    }

    /// 64-bit FNV-1a, which gives the same value in every build.
    fn hash(&self) -> u64 {
        // A byte that does not occur in UTF-8.
        const END_OF_PART: u8 = 0xFF;
        [&self.artist, &self.title, &self.album]
            .into_iter()
            .flat_map(|part| part.bytes().chain([END_OF_PART]))
            .fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
            })
    }
}

/// Where the answer about the song `key` is cached. The hash keeps songs apart that share
/// a [`cache_key`].
fn cache_file(dir: &Path, key: &SongKey, song: &Identity) -> PathBuf {
    dir.join(format!("{}.{:016x}.json", cache_key(key), song.hash()))
}

fn unix_time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// An answer about a song as it is cached: the texts as Genius has them, so that how they are
/// cleaned and placed can change without asking again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Stored {
    version: u32,
    /// Unix time in seconds.
    fetched: u64,
    /// The song's id on Genius; `None` when it is not there, and the texts are empty then.
    song: Option<u64>,
    #[serde(flatten)]
    texts: Fetched,
}

impl Stored {
    fn new(found: Option<(u64, Fetched)>, fetched: u64) -> Self {
        let (song, texts) = found.map_or_else(Default::default, |(id, texts)| (Some(id), texts));
        Self {
            version: CACHE_VERSION,
            fetched,
            song,
            texts,
        }
    }

    /// The answer in `path`, or `None` when there is none that is usable at the time `now`.
    fn read(path: &Path, now: u64) -> Option<Self> {
        let json = match fs::read(path) {
            Ok(json) => json,
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    log::warn!("failed to read {}: {e}", path.display());
                }
                return None;
            }
        };
        match serde_json::from_slice::<Self>(&json) {
            Ok(stored) => {
                (stored.version == CACHE_VERSION && stored.fetched <= now).then_some(stored)
            }
            Err(e) => {
                log::debug!("ignoring {}: {e}", path.display());
                None
            }
        }
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        let json = serde_json::to_vec(self).map_err(io::Error::other)?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut part = path.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        let result = fs::write(&part, json).and_then(|()| fs::rename(&part, path));
        if result.is_err() {
            let _ = fs::remove_file(&part);
        }
        result
    }

    /// Whether the answer still counts at the time `now` without asking again. One about a song
    /// that does not tell whether its page has an address is to be completed.
    fn is_fresh(&self, now: u64) -> bool {
        if self.song.is_some() && self.texts.url.is_none() {
            return false;
        }
        let limit = if self.song.is_some() {
            FRESH
        } else {
            FRESH_MISS
        };
        now.checked_sub(self.fetched).is_some_and(|age| age < limit)
    }

    /// The texts, or `None` when Genius does not have the song.
    fn into_texts(self) -> Option<Fetched> {
        self.song.map(|_| self.texts)
    }
}

// ---------------------------------------------------------------------------------------------
// Keeping the pages

/// Whether Genius can be asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    /// The token has not been read yet.
    Unknown,
    /// There is no token.
    Off,
    On,
    /// The token was not accepted. Cached answers are still used.
    Refused,
}

/// How far the lookup of a song is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Waits for its cache file to be read.
    ToRead,
    Reading,
    /// Waits for its turn to be asked for.
    ToAsk,
    Asking,
    /// Finished; asked for again when requested after this instant, or never.
    Done(Option<Instant>),
}

/// What Genius wrote about a song.
#[derive(Clone)]
struct Texts {
    /// Differs between any two answers.
    number: u64,
    fetched: Arc<Fetched>,
}

struct Song {
    key: SongKey,
    /// When it was last requested, as a count of all requests.
    requested: u64,
    step: Step,
    /// The answer is known, or asking has failed for now. It stays set while asking again.
    settled: bool,
    /// `None` when Genius does not have the song, or nothing is known. An outdated answer is
    /// here before the song is settled, in case that asking again fails.
    texts: Option<Texts>,
}

/// What a page is made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Source {
    /// The number of the [`Texts`].
    texts: u64,
    /// The fingerprint of synced lyrics, which leaves out all that does not matter for
    /// placing. `None` for other lyrics or none at all: their pages are the same.
    lyrics: Option<u64>,
}

impl Source {
    fn new(texts: &Texts, lyrics: Option<&Arc<Lyrics>>) -> Self {
        let synced = lyrics.filter(|lyrics| lyrics.is_synced());
        Self {
            texts: texts.number,
            lyrics: synced.map(|lyrics| singers::fingerprint(lyrics)),
        }
    }
}

/// A page to be built.
struct Job {
    source: Source,
    fetched: Arc<Fetched>,
    lyrics: Option<Arc<Lyrics>>,
}

struct State {
    access: Access,
    /// Genius had too many requests: nothing is sent before this instant.
    busy_until: Option<Instant>,
    songs: HashMap<Identity, Song>,
    /// Requests so far.
    requests: u64,
    /// Answers so far.
    answers: u64,
    /// Pages to be built, the most urgent last.
    jobs: Vec<Job>,
    /// The page that is being built.
    building: Option<Source>,
    /// The last [`MAX_PAGES`] pages, the most recently used last.
    pages: Vec<(Source, Arc<Page>)>,
    shutdown: bool,
}

impl State {
    /// The most recently requested song at one of `steps`.
    fn latest(&self, steps: &[Step]) -> Option<(&Identity, &Song)> {
        self.songs
            .iter()
            .filter(|(_, song)| steps.contains(&song.step))
            .max_by_key(|(_, song)| song.requested)
    }

    /// Takes the next song to read from the cache.
    fn next_to_read(&mut self) -> Option<(Identity, SongKey)> {
        let (id, _) = self.latest(&[Step::ToRead])?;
        self.take(id.clone(), Step::Reading)
    }

    /// Takes the next song to ask for. One that was requested after all of them and is still
    /// looked for in the cache is waited for, since it goes first if it is not there.
    fn next_to_ask(&mut self) -> Option<(Identity, SongKey)> {
        let (id, song) = self.latest(&[Step::ToRead, Step::Reading, Step::ToAsk])?;
        if song.step != Step::ToAsk {
            return None;
        }
        self.take(id.clone(), Step::Asking)
    }

    fn take(&mut self, id: Identity, step: Step) -> Option<(Identity, SongKey)> {
        let song = self.songs.get_mut(&id)?;
        song.step = step;
        let key = song.key.clone();
        Some((id, key))
    }

    /// Replaces what is known about a song. The same texts keep their pages.
    fn set_texts(&mut self, id: &Identity, fetched: Option<Fetched>) {
        let Some(song) = self.songs.get_mut(id) else {
            return;
        };
        let known = song.texts.as_ref().map(|texts| &*texts.fetched);
        if known == fetched.as_ref() {
            return;
        }
        self.answers += 1;
        song.texts = fetched.map(|fetched| Texts {
            number: self.answers,
            fetched: Arc::new(fetched),
        });
    }

    /// Ends the lookup of a song for now.
    fn finish(&mut self, id: &Identity, retry: Option<Instant>) {
        if let Some(song) = self.songs.get_mut(id) {
            song.step = Step::Done(retry);
            song.settled = true;
        }
    }

    /// Ends the lookup of every song that is asked for or waits for that.
    fn stop_asking(&mut self, retry: Option<Instant>) {
        for song in self.songs.values_mut() {
            if matches!(song.step, Step::ToAsk | Step::Asking) {
                song.step = Step::Done(retry);
                song.settled = true;
            }
        }
    }

    /// Until when nothing is sent, if `now` is before that.
    fn busy(&self, now: Instant) -> Option<Instant> {
        self.busy_until.filter(|until| now < *until)
    }
}

type Clock = Box<dyn Fn() -> Instant + Send + Sync>;

struct Shared {
    /// Never held during network or disk access, placing, or a call of `on_ready`.
    state: Mutex<State>,
    wake: Condvar,
    cache: Option<PathBuf>,
    clock: Clock,
    on_ready: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits until `next` finds something to do; `None` when the thread has to end.
    fn wait_for<T>(&self, mut next: impl FnMut(&mut State) -> Option<T>) -> Option<T> {
        let mut state = self.lock();
        loop {
            if state.shutdown || state.access == Access::Off {
                return None;
            }
            if state.access != Access::Unknown {
                if let Some(work) = next(&mut state) {
                    return Some(work);
                }
            }
            state = self.wake.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Changes the state and lets the threads look for work in it.
    fn update(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.lock());
        self.wake.notify_all();
    }

    /// Changes what [`Genius::settled`], [`Genius::is_off`], [`Genius::page`] or
    /// [`Genius::has_nothing`] answer.
    fn publish(&self, change: impl FnOnce(&mut State)) {
        self.update(change);
        self.notify();
    }

    /// Calls `on_ready` unless the owner is gone.
    fn notify(&self) {
        let shutdown = self.lock().shutdown;
        if !shutdown {
            (self.on_ready)();
        }
    }

    /// Without a token nothing is looked up and nothing is shown.
    fn turn_off(&self) {
        self.publish(|state| {
            state.access = Access::Off;
            state.songs.clear();
        });
    }
}

/// Looks up what Genius says about songs and keeps the pages made from it.
///
/// One thread reads the token and asks Genius, a second one reads cached answers and builds
/// pages, so that a slow request never holds up a page that needs none. Both serve the most
/// recently requested song first. All methods return at once and can be called for every
/// frame.
pub struct Genius {
    shared: Arc<Shared>,
}

impl Genius {
    /// `token` is the file with the access token; without one nothing is ever sent or shown.
    /// Answers are kept in the folder `cache`.
    ///
    /// `on_ready` is called from the threads whenever [`Self::settled`], [`Self::is_off`],
    /// [`Self::page`] or [`Self::has_nothing`] can give a new answer.
    pub fn new(
        token: Option<PathBuf>,
        cache: Option<PathBuf>,
        on_ready: Box<dyn Fn() + Send + Sync>,
    ) -> Self {
        let connect = move || -> Option<Box<dyn Api>> {
            let token = Token::read(&token?)?;
            Some(Box::new(Client::new(token)))
        };
        Self::start(connect, cache, Box::new(Instant::now), on_ready)
    }

    /// `connect` is called on the thread that asks; `None` turns everything off.
    fn start(
        connect: impl FnOnce() -> Option<Box<dyn Api>> + Send + 'static,
        cache: Option<PathBuf>,
        clock: Clock,
        on_ready: Box<dyn Fn() + Send + Sync>,
    ) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                access: Access::Unknown,
                busy_until: None,
                songs: HashMap::new(),
                requests: 0,
                answers: 0,
                jobs: Vec::new(),
                building: None,
                pages: Vec::new(),
                shutdown: false,
            }),
            wake: Condvar::new(),
            cache,
            clock,
            on_ready,
        });
        let asking = Arc::clone(&shared);
        let placing = Arc::clone(&shared);
        let spawned = thread::Builder::new()
            .name("genius-notes".into())
            .spawn(move || read_and_place(&placing))
            .and_then(|_| {
                thread::Builder::new()
                    .name("genius".into())
                    .spawn(move || match connect() {
                        Some(api) => ask(&asking, &*api),
                        None => asking.turn_off(),
                    })
            });
        if let Err(e) = spawned {
            log::warn!("failed to start a Genius thread: {e}");
            shared.turn_off();
        }
        Self { shared }
    }

    /// Looks the song up unless that has been done or is under way. After a failure it is
    /// asked for again once some minutes have passed. When Genius had too many requests, that
    /// goes for every song.
    pub fn request(&self, key: &SongKey) {
        let Some(id) = Identity::new(key) else {
            return;
        };
        let mut state = self.shared.lock();
        let state = &mut *state;
        if state.access == Access::Off {
            return;
        }
        state.requests += 1;
        let requested = state.requests;
        let now = (self.shared.clock)();
        let can_ask = state.access == Access::On && state.busy(now).is_none();
        match state.songs.get_mut(&id) {
            Some(song) => {
                song.requested = requested;
                match song.step {
                    Step::Done(Some(at)) if can_ask && now >= at => song.step = Step::ToAsk,
                    _ => return,
                }
            }
            None => {
                let song = Song {
                    key: key.clone(),
                    requested,
                    step: Step::ToRead,
                    settled: false,
                    texts: None,
                };
                state.songs.insert(id, song);
            }
        }
        self.shared.wake.notify_all();
    }

    /// Withdraws every song that still waits for its turn, except `wanted`, so that it is not
    /// asked for unless it is requested again. A song that is being asked for is finished, and
    /// finished ones stay. To be called before the requests of a frame, with the same songs.
    pub fn keep_waiting(&self, wanted: &[SongKey]) {
        let wanted: Vec<Identity> = wanted.iter().filter_map(Identity::new).collect();
        let now = (self.shared.clock)();
        let mut withdrawn = false;
        self.shared.lock().songs.retain(|id, song| {
            if matches!(song.step, Step::Asking | Step::Done(_)) || wanted.contains(id) {
                return true;
            }
            withdrawn = true;
            // One that waits to be asked for again keeps what is known about it.
            song.step = Step::Done(Some(now));
            song.settled
        });
        // A song may have waited for one that is gone, see `State::next_to_ask`.
        if withdrawn {
            self.shared.wake.notify_all();
        }
    }

    /// Whether it is known what Genius has about a requested song, or asking has failed for
    /// now. Always true without a token, and for a song that cannot be looked up because it
    /// has no artist or title.
    pub fn settled(&self, key: &SongKey) -> bool {
        let Some(id) = Identity::new(key) else {
            return true;
        };
        let state = self.shared.lock();
        state.access == Access::Off || state.songs.get(&id).is_some_and(|song| song.settled)
    }

    /// Whether there is no token, so that nothing is ever looked up. False until it is known.
    pub fn is_off(&self) -> bool {
        self.shared.lock().access == Access::Off
    }

    /// The page of a requested song for `lyrics`: with notes for synced ones, else with the
    /// About text alone. `None` when Genius does not have the song or the page is not ready;
    /// it is built in the background then.
    pub fn page(&self, key: &SongKey, lyrics: Option<&Arc<Lyrics>>) -> Option<Arc<Page>> {
        let id = Identity::new(key)?;
        let texts = {
            let state = self.shared.lock();
            let song = state.songs.get(&id).filter(|song| song.settled)?;
            song.texts.clone()?
        };
        let lyrics = lyrics.filter(|lyrics| lyrics.is_synced());
        let source = Source::new(&texts, lyrics);

        let mut state = self.shared.lock();
        if let Some(at) = state.pages.iter().position(|(s, _)| *s == source) {
            let found = state.pages.remove(at);
            let page = Arc::clone(&found.1);
            state.pages.push(found);
            return Some(page);
        }
        if state.building == Some(source) || state.jobs.iter().any(|job| job.source == source) {
            return None;
        }
        // The display and the export panel can want two pages of one song at a time. Those for any
        // other lyrics are not wanted any more.
        let is_same_song = |job: &Job| job.source.texts == source.texts;
        if state.jobs.iter().filter(|job| is_same_song(job)).count() > 1 {
            if let Some(oldest) = state.jobs.iter().position(is_same_song) {
                state.jobs.remove(oldest);
            }
        }
        state.jobs.push(Job {
            source,
            fetched: texts.fetched,
            lyrics: lyrics.cloned(),
        });
        self.shared.wake.notify_all();
        None
    }

    /// Whether there is a token, accepted or not, and still no text for the page that
    /// [`Self::page`] gives for the same song and lyrics: the song cannot be looked up, Genius
    /// does not have it, asking has failed, or the finished page is empty. Not while the song is
    /// first asked for or its page is built. It starts neither of these.
    pub fn has_nothing(&self, key: &SongKey, lyrics: Option<&Arc<Lyrics>>) -> bool {
        let id = Identity::new(key);
        let state = self.shared.lock();
        if matches!(state.access, Access::Unknown | Access::Off) {
            return false;
        }
        let Some(id) = id else {
            return true;
        };
        let Some(song) = state.songs.get(&id).filter(|song| song.settled) else {
            return false;
        };
        let Some(texts) = &song.texts else {
            return true;
        };
        state.pages.iter().any(|(source, page)| {
            source.texts == texts.number && page.is_empty() && *source == Source::new(texts, lyrics)
        })
    }
}

impl Drop for Genius {
    fn drop(&mut self) {
        self.shared.update(|state| state.shutdown = true);
    }
}

/// The thread that asks Genius. It ends when the token is refused.
fn ask(shared: &Shared, api: &dyn Api) {
    // There is nothing for a song that cannot be looked up from here on.
    shared.publish(|state| state.access = Access::On);
    while let Some((id, key)) = shared.wait_for(State::next_to_ask) {
        let error = match look_up(api, &key) {
            Ok(found) => {
                let answer = Stored::new(found, unix_time());
                if let Some(dir) = &shared.cache {
                    let path = cache_file(dir, &key, &id);
                    if let Err(e) = answer.write(&path) {
                        log::warn!("failed to save {}: {e}", path.display());
                    }
                }
                shared.publish(|state| {
                    state.set_texts(&id, answer.into_texts());
                    state.finish(&id, None);
                });
                continue;
            }
            Err(Error::Refused) => {
                log::warn!("Genius did not accept the token; nothing more is asked");
                shared.publish(|state| {
                    state.access = Access::Refused;
                    state.stop_asking(None);
                });
                return;
            }
            Err(e) => e,
        };
        log::warn!(
            "Genius lookup failed for {:?} by {:?}: {error}",
            derive_title(&key),
            key.artist
        );
        let now = (shared.clock)();
        shared.publish(|state| {
            if matches!(error, Error::Busy) {
                // Songs that are still looked for in the cache follow in `read`.
                let until = Some(now + RETRY_BUSY);
                state.busy_until = until;
                state.stop_asking(until);
            } else {
                state.finish(&id, Some(now + RETRY_FAILED));
            }
        });
    }
}

/// The song's id and texts, or `None` when Genius does not have it.
fn look_up(api: &dyn Api, key: &SongKey) -> Result<Option<(u64, Fetched)>, Error> {
    let Some(id) = client::find_song(api, key)? else {
        return Ok(None);
    };
    Ok(client::fetch(api, id)?.map(|texts| (id, texts)))
}

/// The thread that reads cached answers and builds pages.
fn read_and_place(shared: &Shared) {
    enum Work {
        Read(Identity, SongKey),
        Place(Job),
    }
    let next = |state: &mut State| {
        if let Some((id, key)) = state.next_to_read() {
            return Some(Work::Read(id, key));
        }
        let job = state.jobs.pop()?;
        state.building = Some(job.source);
        Some(Work::Place(job))
    };
    while let Some(work) = shared.wait_for(next) {
        match work {
            Work::Read(id, key) => read(shared, &id, &key),
            Work::Place(job) => {
                let page = Arc::new(Page::new(&job.fetched, job.lyrics.as_deref()));
                shared.publish(|state| {
                    state.building = None;
                    if state.pages.len() >= MAX_PAGES {
                        state.pages.remove(0);
                    }
                    state.pages.push((job.source, page));
                });
            }
        }
    }
}

/// Takes the answer about a song from the cache, or passes the song on to be asked for. While
/// nothing may be sent, an outdated answer or none has to do.
fn read(shared: &Shared, id: &Identity, key: &SongKey) {
    let now = unix_time();
    let cached = shared
        .cache
        .as_ref()
        .and_then(|dir| Stored::read(&cache_file(dir, key, id), now));
    let is_fresh = cached.as_ref().is_some_and(|cached| cached.is_fresh(now));
    let texts = cached.and_then(Stored::into_texts);
    let mut settled = false;
    shared.update(|state| {
        // The song may have been withdrawn meanwhile. If it was requested again since, it waits
        // to be read anew.
        let song = state.songs.get(id);
        if song.is_none_or(|song| song.step != Step::Reading) {
            return;
        }
        state.set_texts(id, texts);
        let busy = state.busy((shared.clock)());
        settled = is_fresh || state.access == Access::Refused || busy.is_some();
        if settled {
            state.finish(id, busy.filter(|_| !is_fresh));
        } else if let Some(song) = state.songs.get_mut(id) {
            song.step = Step::ToAsk;
        }
    });
    if settled {
        shared.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::{mpsc, OnceLock, Weak};

    use percent_encoding::percent_decode_str;
    use serde_json::json;

    use super::client::Reply;
    use super::*;
    use crate::lyrics::sources::tests::temp_dir;
    use crate::lyrics::LyricLine;

    /// Only a test that fails waits this long.
    const PATIENCE: Duration = Duration::from_secs(60);

    const LINES: [&str; 6] = [
        "Paper boats are drifting under the old stone bridge",
        "Lanterns lean toward the quiet harbour wall",
        "My brother keeps a compass in his winter coat",
        "It never points to anywhere at all",
        "Lanterns lean toward the quiet harbour wall",
        "Count the gulls (one by one) before the morning",
    ];

    fn key(artist: &str, title: &str, album: &str) -> SongKey {
        SongKey {
            file: String::new(),
            artist: artist.into(),
            title: title.into(),
            album: album.into(),
            duration: None,
        }
    }

    /// A song by the artist that [`Fake`] knows.
    fn by_nora(title: &str) -> SongKey {
        key("Nora Vale", title, "Tides")
    }

    fn synced<'a>(lines: impl IntoIterator<Item = &'a str>) -> Arc<Lyrics> {
        let lines = lines.into_iter().zip(1..).map(|(text, i)| LyricLine {
            time: Duration::from_secs(10 * i),
            text: text.into(),
        });
        Arc::new(Lyrics::Synced(lines.collect()))
    }

    fn annotation(fragment: &str, text: &str) -> Annotation {
        Annotation {
            id: 1,
            fragment: fragment.into(),
            text: text.into(),
            verified: false,
            votes: 3,
        }
    }

    /// The address of the page of the song with this About text.
    fn page_url(about: &str) -> String {
        format!("https://genius.com/{}-lyrics", about.len())
    }

    fn texts(about: &str) -> Fetched {
        Fetched {
            url: Some(page_url(about)),
            about: about.into(),
            notes: vec![annotation(
                "It never points to anywhere",
                "The compass broke.",
            )],
        }
    }

    fn about(page: &Page) -> String {
        page.about.concat().join(" ")
    }

    /// The line and lemma of each note.
    fn placed(notes: &[Note]) -> Vec<(usize, &str)> {
        notes.iter().map(|n| (n.line, n.lemma.as_str())).collect()
    }

    fn place_one(fragment: &str, lines: &[&str]) -> Option<(usize, String)> {
        let lyrics = synced(lines.iter().copied());
        let notes = place(&[annotation(fragment, "A note.")], &lyrics);
        assert!(notes.len() <= 1);
        notes.into_iter().next().map(|n| (n.line, n.lemma))
    }

    // Placing

    #[test]
    fn notes_are_placed_by_line() {
        let notes = [
            Annotation {
                verified: true,
                votes: -2,
                ..annotation(
                    "It never points to anywhere",
                    "The compass broke. It is old.",
                )
            },
            annotation("Paper boats are drifting", "A game.\n\nPlayed in spring."),
        ];
        // Lines without words are not counted.
        let mut lines = LINES.to_vec();
        lines.insert(1, "");
        lines.insert(2, "♪");
        assert_eq!(
            place(&notes, &synced(lines)),
            [
                Note {
                    line: 0,
                    lemma: "Paper boats are drifting".into(),
                    text: vec![vec!["A game.".into()], vec!["Played in spring.".into()]],
                    verified: false,
                    votes: 3,
                },
                Note {
                    line: 3,
                    lemma: "It never points to anywhere".into(),
                    text: vec![vec!["The compass broke.".into(), "It is old.".into()]],
                    verified: true,
                    votes: -2,
                },
            ]
        );
    }

    #[test]
    fn heading_lines_of_a_fragment_are_dropped() {
        let line = |fragment| place_one(fragment, &LINES);
        let expected = Some((2, "My brother keeps a compass".to_owned()));
        assert_eq!(
            line("[Verse 2: Nora]\nMy brother keeps a compass"),
            expected
        );
        assert_eq!(
            line(" [Hook] [x2] \n\nMy brother keeps a compass"),
            expected
        );
        assert_eq!(
            line("My brother keeps a compass\n[Verse: [Nora]]"),
            expected
        );
        // Nothing but a heading, though the lyrics have the word.
        assert_eq!(line("[Lanterns]"), None);
        assert_eq!(line(""), None);

        for heading in ["[Chorus]", "  [Verse 1: Nora & Ilse] ", "[?]"] {
            assert!(is_heading(heading), "{heading}");
        }
        for sung in ["[Hey] you", "you [hey]", "[Hey] you [hey]", "(hey)", "["] {
            assert!(!is_heading(sung), "{sung}");
        }
    }

    #[test]
    fn brackets_are_left_out_in_a_second_try() {
        // Written down in the fragment only, then in the lyrics only.
        assert_eq!(
            place_one("Winter (oh oh oh) coat", &LINES),
            Some((2, "Winter (oh oh oh) coat".into()))
        );
        assert_eq!(
            place_one("Count the gulls before the", &LINES),
            Some((5, "Count the gulls before the".into()))
        );
        // With them it fits as it is.
        assert_eq!(
            place_one("(one by one) before", &LINES).map(|n| n.0),
            Some(5)
        );
    }

    #[test]
    fn unmatched_fragments_are_dropped() {
        assert_eq!(place_one("Nobody ever sang these words here", &LINES), None);
        assert_eq!(place_one("(la la la)", &LINES), None);
        // In lines that read differently.
        assert_eq!(place_one("the", &LINES), None);
        // The first of two equal lines.
        assert_eq!(place_one(LINES[1], &LINES).map(|n| n.0), Some(1));
    }

    #[test]
    fn long_fragments_are_found_by_their_first_words() {
        let sung: Vec<String> = (0..60).map(|i| format!("word{i}x{i}")).collect();
        let sung = sung.join(" ");
        let other = "none of this is in the song ".repeat(20);
        let start = |n: usize| sung.split(' ').take(n).collect::<Vec<_>>().join(" ");
        assert_eq!(
            place_one(&format!("{}\n{other}", start(40)), &["Hello", &sung]).map(|n| n.0),
            Some(1)
        );
        assert_eq!(
            place_one(&format!("{}\n{other}", start(20)), &["Hello", &sung]),
            None
        );
    }

    #[test]
    fn notes_without_text_are_dropped() {
        let notes = ["?", " \n", "https://example.com/a", "Real."]
            .map(|text| annotation("Paper boats are drifting", text));
        let notes = place(&notes, &synced(LINES));
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].text, [["Real."]]);
    }

    #[test]
    fn lemma_is_the_first_line_cut_at_a_word() {
        assert_eq!(
            place_one("♪\n  Paper boats are drifting \nunder the old", &LINES),
            Some((0, "Paper boats are drifting".into()))
        );
        let sixty = "123456789 ".repeat(6).trim_end().to_owned() + "0";
        assert_eq!(sixty.chars().count(), 60);
        assert_eq!(lemma(&sixty), sixty);
        assert_eq!(
            lemma(&format!("{sixty}1")),
            "123456789 123456789 123456789 123456789 123456789…"
        );
        assert_eq!(lemma(&"é".repeat(70)), "é".repeat(59) + "…");
    }

    #[test]
    fn the_lemma_is_a_line_of_the_lyrics() {
        let compass = "My brother keeps a compass";
        for start in [
            "(Hey, hey)",
            "Hey, hey",
            "Hello out there",
            // One word of four.
            "Tell me about winter",
            "♪",
        ] {
            let end = "in his winter coat, it never points";
            assert_eq!(
                place_one(&format!("{start}\n{compass}\n{end}"), &LINES),
                Some((2, compass.to_owned())),
                "{start}"
            );
        }
        // Both are in the line, also with a slip of spelling or an ad-lib.
        for first in [
            compass,
            "My brothers keeps a compas",
            "My brother (my brother, oh, my only brother) keeps a compass",
        ] {
            assert_eq!(
                place_one(&format!("{first}\nin his winter coat"), &LINES),
                Some((2, lemma(first)))
            );
        }
        // Half of the words are enough.
        assert_eq!(
            place_one(
                &format!(
                    "Oh now, my brother\n{compass} in his winter coat\nIt never points to anywhere"
                ),
                &LINES
            ),
            Some((2, "Oh now, my brother".into()))
        );
        // No line has half of its words in the line where the fragment starts.
        assert_eq!(
            place_one(
                "wall my brother keeps a\ncompass in his winter coat",
                &["Quiet harbour wall", LINES[2]]
            ),
            Some((0, "wall my brother keeps a".into()))
        );
    }

    #[test]
    fn only_synced_lyrics_get_notes() {
        let fetched = texts("About the sea.");
        let plain = Lyrics::Plain(LINES.map(String::from).to_vec());
        let pages = [
            Page::new(&fetched, None),
            Page::new(&fetched, Some(&plain)),
            Page::new(&fetched, Some(&synced(LINES))),
        ];
        assert_eq!(pages.each_ref().map(|p| p.notes.len()), [0, 0, 1]);
        for page in &pages {
            assert_eq!(page.about, [["About the sea."]]);
        }
        let ids: HashSet<u64> = pages.iter().map(|page| page.id).collect();
        assert_eq!(ids.len(), 3);
    }

    // Songs and the cache

    #[test]
    fn songs_are_told_apart() {
        let intro = key("Nora Vale, Ilse", "Intro", "Tides");
        let id = Identity::new(&intro).unwrap();
        let dir = Path::new("cache");
        let file = |key: &SongKey| cache_file(dir, key, &Identity::new(key).unwrap());

        for same in [
            key(" NORA vale, ilse ", " INTRO", "tides "),
            SongKey {
                file: "other/file.flac".into(),
                duration: Some(PATIENCE),
                ..intro.clone()
            },
        ] {
            assert_eq!(Identity::new(&same), Some(id.clone()));
            assert_eq!(file(&same), file(&intro));
        }
        for other in [
            key("Nora Vale, Ilse", "Intro", "Harbours"),
            key("Nora Vale, Ilse", "Intro", ""),
            key("Nora Vale", "Intro", "Tides"),
            key("Nora Vale, Otto", "Intro", "Tides"),
        ] {
            assert_eq!(cache_key(&other), cache_key(&intro));
            assert_ne!(Identity::new(&other), Some(id.clone()));
            assert_ne!(file(&other), file(&intro));
        }
        // The parts are separated.
        let hash = |title, album| Identity::new(&key("A", title, album)).unwrap().hash();
        assert_ne!(hash("bc", "d"), hash("b", "cd"));

        let stem = SongKey {
            file: "a/Harbour Song.flac".into(),
            ..key("Nora Vale", " ", "")
        };
        assert_eq!(Identity::new(&stem).unwrap().title, "harbour song");
        for unknown in [
            key(" ", "Intro", "Tides"),
            key(" / ", "Intro", "Tides"),
            key("Nora Vale", " ", "Tides"),
        ] {
            assert_eq!(Identity::new(&unknown), None);
        }
    }

    #[test]
    fn cache_file_names_are_the_same_in_every_build() {
        let key = key("A & B", "C/d", "E");
        let expected = b"a & b\xFFc/d\xFFe\xFF"
            .iter()
            .fold(0xcbf29ce484222325_u64, |hash, &byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            });
        assert_eq!(
            cache_file(Path::new("x"), &key, &Identity::new(&key).unwrap()),
            Path::new("x").join(format!("a - c_d.{expected:016x}.json"))
        );
    }

    #[test]
    fn cached_answers() {
        const NOW: u64 = 2_000_000_000;
        let dir = temp_dir("genius-stored");
        let path = dir.join("new/song.json");
        assert_eq!(Stored::read(&path, NOW), None);

        let found = Stored::new(Some((7, texts("About."))), NOW);
        found.write(&path).unwrap();
        assert_eq!(Stored::read(&path, NOW), Some(found.clone()));
        let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            json,
            json!({"version": 1, "fetched": NOW, "song": 7, "url": page_url("About."),
                "about": "About.", "notes": [{
                "id": 1,
                "fragment": "It never points to anywhere",
                "text": "The compass broke.",
                "verified": false,
                "votes": 3,
            }]})
        );

        let missed = Stored::new(None, NOW);
        for (answer, days) in [(&found, 30), (&missed, 7)] {
            assert!(answer.is_fresh(NOW));
            assert!(answer.is_fresh(NOW + days * DAY - 1));
            assert!(!answer.is_fresh(NOW + days * DAY));
        }
        assert_eq!(found.clone().into_texts(), Some(texts("About.")));
        assert_eq!(missed.clone().into_texts(), None);

        // From the future.
        assert_eq!(Stored::read(&path, NOW - 1), None);
        // The next answer goes through a file left over from one that was interrupted.
        let part = dir.join("new/song.json.part");
        fs::write(&part, "{\"version\"").unwrap();
        assert_eq!(Stored::read(&path, NOW), Some(found.clone()));
        missed.write(&path).unwrap();
        assert_eq!(Stored::read(&path, NOW), Some(missed));
        assert!(!part.exists());

        let other = Stored {
            version: 2,
            ..found
        };
        other.write(&path).unwrap();
        assert_eq!(Stored::read(&path, NOW), None);
        for broken in ["", "{", "[]", "{\"version\": 1}"] {
            fs::write(&path, broken).unwrap();
            assert_eq!(Stored::read(&path, NOW), None, "{broken}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    // The keeper

    /// Genius without a network. It knows the songs of one artist, whose About texts are
    /// their titles.
    struct Fake {
        replies: Mutex<Replies>,
        changed: Condvar,
        events: mpsc::Sender<()>,
    }

    #[derive(Default)]
    struct Replies {
        /// Titles with their ids and texts.
        songs: Vec<(String, u64, Fetched)>,
        /// Status of all answers, unless 0.
        status: u16,
        /// Requests with this text in their path are not answered.
        hanging: Option<String>,
        /// The queries of all searches.
        searches: Vec<String>,
        /// All requests.
        sent: usize,
    }

    impl Fake {
        fn lock(&self) -> MutexGuard<'_, Replies> {
            self.replies.lock().unwrap()
        }
    }

    impl Api for Arc<Fake> {
        fn get(&self, path: &str) -> Result<Reply, Error> {
            let path = percent_decode_str(path).decode_utf8().unwrap().into_owned();
            let mut replies = self.lock();
            replies.sent += 1;
            if let Some(query) = path.strip_prefix("/search?q=") {
                replies.searches.push(query.to_owned());
            }
            let _ = self.events.send(());
            while replies.hanging.as_ref().is_some_and(|h| path.contains(h)) {
                replies = self.changed.wait(replies).unwrap();
            }
            if replies.status != 0 {
                return Ok(Reply {
                    status: replies.status,
                    body: String::new(),
                });
            }
            let artist = json!({"name": "Nora Vale"});
            let song = |id: u64| {
                let song = replies.songs.iter().find(|(_, i, _)| *i == id);
                song.map(|(.., texts)| texts)
            };
            let id = |path: &str| path.split(['?', '&']).next()?.parse().ok();
            let response = if path.starts_with("/search") {
                let hits = replies.songs.iter().map(|(title, id, _)| {
                    json!({"type": "song",
                        "result": {"id": id, "title": title, "primary_artist": artist}})
                });
                Some(json!({"hits": hits.collect::<Vec<_>>()}))
            } else if let Some(rest) = path.strip_prefix("/songs/") {
                id(rest)
                    .and_then(song)
                    .map(|texts| json!({"song": {"url": texts.url, "description": {"plain": texts.about}}}))
            } else {
                let rest = path.strip_prefix("/referents?song_id=").unwrap();
                id(rest).and_then(song).map(|texts| {
                    let referents = texts.notes.iter().map(|note| {
                        json!({"fragment": note.fragment, "annotations": [{
                            "id": note.id,
                            "state": "accepted",
                            "body": {"plain": note.text},
                            "votes_total": note.votes,
                        }]})
                    });
                    json!({"referents": referents.collect::<Vec<_>>()})
                })
            };
            Ok(match response {
                Some(response) => Reply {
                    status: 200,
                    body: json!({ "response": response }).to_string(),
                },
                None => Reply {
                    status: 404,
                    body: String::new(),
                },
            })
        }
    }

    /// For changes that `on_ready` does not tell about.
    fn poll_until(mut is_so: impl FnMut() -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !is_so() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// Reports when it is dropped.
    struct Gone(mpsc::Sender<()>);

    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }

    /// A keeper on top of [`Fake`], with a clock that only moves when told to.
    struct Rig {
        genius: Option<Genius>,
        fake: Arc<Fake>,
        /// One for each request and each call of `on_ready`.
        events: mpsc::Receiver<()>,
        ready: Arc<AtomicU64>,
        now: Arc<Mutex<Instant>>,
        /// Lets the token be read.
        token: mpsc::Sender<bool>,
        gone: mpsc::Receiver<()>,
        dir: PathBuf,
    }

    impl Rig {
        fn new() -> Self {
            let rig = Self::without_token();
            rig.token.send(true).unwrap();
            rig
        }

        /// The token is not read before [`Self::token`] says whether there is one.
        fn without_token() -> Self {
            let dir = temp_dir("genius");
            let cache = dir.join("cache");
            Self::with_cache(dir, Some(cache))
        }

        fn with_cache(dir: PathBuf, cache: Option<PathBuf>) -> Self {
            let (events_tx, events) = mpsc::channel();
            let (token, has_token) = mpsc::channel();
            let (gone_tx, gone) = mpsc::channel();
            let fake = Arc::new(Fake {
                replies: Mutex::default(),
                changed: Condvar::new(),
                events: events_tx.clone(),
            });
            let now = Arc::new(Mutex::new(Instant::now()));
            let ready = Arc::new(AtomicU64::new(0));
            let shared: Arc<OnceLock<Weak<Shared>>> = Arc::default();

            let api = Arc::clone(&fake);
            let connect = move || -> Option<Box<dyn Api>> {
                has_token
                    .recv()
                    .unwrap_or(false)
                    .then(|| Box::new(api) as _)
            };
            let clock = Arc::clone(&now);
            let (calls, state) = (Arc::clone(&ready), Arc::clone(&shared));
            let gone_tx = Gone(gone_tx);
            let on_ready = move || {
                let _ = &gone_tx;
                // Never returns when the caller holds the lock.
                if let Some(shared) = state.get().and_then(Weak::upgrade) {
                    drop(shared.lock());
                }
                calls.fetch_add(1, Ordering::SeqCst);
                let _ = events_tx.send(());
            };
            let genius = Genius::start(
                connect,
                cache,
                Box::new(move || *clock.lock().unwrap()),
                Box::new(on_ready),
            );
            shared.set(Arc::downgrade(&genius.shared)).unwrap();
            Self {
                genius: Some(genius),
                fake,
                events,
                ready,
                now,
                token,
                gone,
                dir,
            }
        }

        fn genius(&self) -> &Genius {
            self.genius.as_ref().unwrap()
        }

        fn add(&self, title: &str, about: &str) {
            let mut replies = self.fake.lock();
            let id = replies.songs.len() as u64 + 1;
            replies.songs.push((title.into(), id, texts(about)));
        }

        fn set_status(&self, status: u16) {
            self.fake.lock().status = status;
        }

        /// Holds back the answers to requests with `path` in them, or lets all of them go.
        fn hang(&self, path: Option<&str>) {
            self.fake.lock().hanging = path.map(str::to_owned);
            self.fake.changed.notify_all();
        }

        fn searches(&self) -> Vec<String> {
            self.fake.lock().searches.clone()
        }

        fn advance(&self, by: Duration) {
            *self.now.lock().unwrap() += by;
        }

        fn wait_until(&self, what: &str, mut is_so: impl FnMut() -> bool) {
            let deadline = Instant::now() + PATIENCE;
            while !is_so() {
                let left = deadline.saturating_duration_since(Instant::now());
                assert!(self.events.recv_timeout(left).is_ok(), "waiting for {what}");
            }
        }

        /// Whether nothing is queued or under way.
        fn is_idle(&self) -> bool {
            let state = self.genius().shared.lock();
            let mut songs = state.songs.values();
            songs.all(|song| matches!(song.step, Step::Done(_)))
                && state.jobs.is_empty()
                && state.building.is_none()
        }

        /// What the app does in a frame that can show the notes of `songs`.
        fn frame(&self, songs: &[&SongKey]) {
            let songs: Vec<SongKey> = songs.iter().map(|&song| song.clone()).collect();
            self.genius().keep_waiting(&songs);
            songs.iter().for_each(|song| self.genius().request(song));
        }

        fn step(&self, key: &SongKey) -> Option<Step> {
            let state = self.genius().shared.lock();
            let song = state.songs.get(&Identity::new(key).unwrap());
            song.map(|song| song.step)
        }

        /// Waits until the song is not in the cache and waits to be asked for.
        fn wait_until_queued(&self, key: &SongKey) {
            poll_until(|| self.step(key) == Some(Step::ToAsk));
        }

        /// Requests a song and waits until its search is sent, which has to hang.
        fn start_asking(&self, key: &SongKey) {
            let before = self.searches().len();
            self.frame(&[key]);
            self.wait_until("the search", || self.searches().len() > before);
        }

        /// Requests a song and waits for its outcome.
        fn look_up(&self, key: &SongKey) {
            self.genius().request(key);
            self.wait_until("an outcome", || {
                self.is_idle() && self.genius().settled(key)
            });
        }

        fn page(&self, key: &SongKey, lyrics: Option<&Arc<Lyrics>>) -> Arc<Page> {
            let mut page = None;
            self.wait_until("a page", || {
                page = self.genius().page(key, lyrics);
                page.is_some()
            });
            page.unwrap()
        }

        fn cache_path(&self, key: &SongKey) -> PathBuf {
            let id = Identity::new(key).unwrap();
            cache_file(&self.dir.join("cache"), key, &id)
        }

        /// Puts an answer that is `days` old into the cache.
        fn cache(&self, key: &SongKey, about: Option<&str>, days: u64) {
            let found = about.map(|about| (99, texts(about)));
            let answer = Stored::new(found, unix_time() - days * DAY);
            answer.write(&self.cache_path(key)).unwrap();
        }

        fn ready(&self) -> u64 {
            self.ready.load(Ordering::SeqCst)
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            if self.genius.is_none() {
                let _ = fs::remove_dir_all(&self.dir);
                return;
            }
            self.hang(None);
            let _ = self.token.send(false);
            self.genius = None;
            // No thread is left that could still write.
            let gone = self.gone.recv_timeout(PATIENCE);
            let _ = fs::remove_dir_all(&self.dir);
            if !thread::panicking() {
                assert!(gone.is_ok(), "the threads go on");
            }
        }
    }

    #[test]
    fn a_song_is_asked_for_once_and_cached() {
        let rig = Rig::new();
        rig.add("Harbour", "About the harbour.");
        let song = by_nora("Harbour");
        let genius = rig.genius();
        assert!(!genius.settled(&song));
        assert_eq!(genius.page(&song, None), None);
        rig.hang(Some("/referents"));
        genius.request(&song);
        for _ in 0..3 {
            genius.request(&song);
            assert!(!genius.settled(&song));
            assert_eq!(genius.page(&song, None), None);
        }
        rig.hang(None);
        rig.look_up(&song);
        assert_eq!(about(&rig.page(&song, None)), "About the harbour.");
        rig.advance(Duration::from_secs(365 * DAY));
        genius.request(&by_nora(" HARBOUR "));
        assert!(rig.is_idle());
        assert_eq!(rig.searches(), ["Nora Vale harbour"]);
        assert_eq!(rig.fake.lock().sent, 3);

        // The texts are cached as they came.
        let stored = Stored::read(&rig.cache_path(&song), unix_time()).unwrap();
        assert_eq!(stored.song, Some(1));
        assert_eq!(stored.texts, texts("About the harbour."));
    }

    #[test]
    fn albums_and_artist_tags_are_asked_for_apart() {
        let rig = Rig::new();
        rig.add("Harbour", "About the harbour.");
        let songs = [
            key("Nora Vale", "Harbour", "Tides"),
            key("Nora Vale", "Harbour", "Live"),
            key("Nora Vale, Ilse", "Harbour", "Tides"),
        ];
        for (i, song) in songs.iter().enumerate() {
            assert!(!rig.genius().settled(song));
            rig.look_up(song);
            assert_eq!(rig.searches().len(), i + 1);
            assert!(rig.cache_path(song).exists());
        }
        // The song of both is not that of one.
        assert_eq!(about(&rig.page(&songs[1], None)), "About the harbour.");
        assert_eq!(rig.genius().page(&songs[2], None), None);
        assert_eq!(fs::read_dir(rig.dir.join("cache")).unwrap().count(), 3);
    }

    #[test]
    fn misses_are_settled_and_cached() {
        let rig = Rig::new();
        rig.add("Harbour", "About the harbour.");
        let absent = by_nora("Lighthouse");
        rig.look_up(&absent);
        assert_eq!(rig.genius().page(&absent, None), None);
        let stored = Stored::read(&rig.cache_path(&absent), unix_time()).unwrap();
        assert_eq!((stored.song, stored.texts), (None, Fetched::default()));

        // Found by the search, gone afterwards.
        let gone = by_nora("Harbour");
        rig.hang(Some("/songs/1"));
        rig.genius().request(&gone);
        rig.wait_until("the song's request", || rig.fake.lock().sent == 3);
        rig.fake.lock().songs[0].1 = 2;
        rig.hang(None);
        rig.look_up(&gone);
        assert_eq!(rig.genius().page(&gone, None), None);
        let stored = Stored::read(&rig.cache_path(&gone), unix_time()).unwrap();
        assert_eq!(stored.song, None);
    }

    #[test]
    fn fresh_answers_are_not_asked_for() {
        let rig = Rig::new();
        let (found, missed) = (by_nora("Harbour"), by_nora("Lighthouse"));
        rig.add("Harbour", "New.");
        rig.add("Lighthouse", "New.");
        rig.cache(&found, Some("Cached."), 29);
        rig.cache(&missed, None, 6);
        rig.look_up(&found);
        rig.look_up(&missed);
        assert_eq!(about(&rig.page(&found, None)), "Cached.");
        assert_eq!(rig.genius().page(&missed, None), None);
        assert_eq!(rig.fake.lock().sent, 0);
    }

    #[test]
    fn unusable_answers_are_asked_for_again() {
        let rig = Rig::new();
        let titles = ["Stale", "Stale miss", "Future", "Version", "Broken"];
        let songs = titles.map(by_nora);
        for title in titles {
            rig.add(title, "New.");
        }
        rig.cache(&songs[0], Some("Old."), 31);
        rig.cache(&songs[1], None, 8);
        let now = unix_time();
        let answer = |fetched| Stored::new(Some((99, texts("Old."))), fetched);
        answer(now + DAY).write(&rig.cache_path(&songs[2])).unwrap();
        let other = Stored {
            version: 2,
            ..answer(now)
        };
        other.write(&rig.cache_path(&songs[3])).unwrap();
        fs::write(rig.cache_path(&songs[4]), "{").unwrap();
        for song in &songs {
            rig.look_up(song);
            assert_eq!(about(&rig.page(song, None)), "New.", "{}", song.title);
            let stored = Stored::read(&rig.cache_path(song), unix_time()).unwrap();
            assert_eq!(stored.texts.about, "New.", "{}", song.title);
        }
        assert_eq!(rig.searches().len(), songs.len());
    }

    #[test]
    fn an_answer_without_an_address_is_completed_once() {
        let song = by_nora("Harbour");
        // A cache file of the song that lacks the field, a day old.
        let cache_old = |rig: &Rig| {
            let old = json!({"version": 1, "fetched": unix_time() - DAY, "song": 99,
                "about": "About.", "notes": []});
            fs::create_dir_all(rig.dir.join("cache")).unwrap();
            fs::write(rig.cache_path(&song), old.to_string()).unwrap();
        };
        // The song's page has an address, or none that is usable.
        let good = page_url("About.");
        for (url, expected) in [
            (Some(good.clone()), Some(good.clone())),
            (Some("https://genius.com.example/".into()), None),
            (None, None),
        ] {
            let rig = Rig::new();
            cache_old(&rig);
            rig.add("Harbour", "About.");
            rig.fake.lock().songs[0].2.url = url;
            rig.look_up(&song);
            assert_eq!(rig.page(&song, None).url, expected);
            assert_eq!(rig.searches().len(), 1);
            let stored = Stored::read(&rig.cache_path(&song), unix_time()).unwrap();
            assert_eq!(stored.texts.url, Some(expected.unwrap_or_default()));
            assert!(stored.is_fresh(unix_time()));

            // The next start finds nothing to ask for.
            let next = Rig::new();
            fs::create_dir_all(next.dir.join("cache")).unwrap();
            fs::copy(rig.cache_path(&song), next.cache_path(&song)).unwrap();
            next.look_up(&song);
            assert_eq!(about(&next.page(&song, None)), "About.");
            assert_eq!(next.fake.lock().sent, 0);
        }

        // It stays in use when asking fails, and is completed later.
        let rig = Rig::new();
        cache_old(&rig);
        rig.add("Harbour", "About.");
        rig.set_status(500);
        rig.look_up(&song);
        let old = rig.page(&song, None);
        assert_eq!((about(&old).as_str(), &old.url), ("About.", &None));
        rig.genius().request(&song);
        assert!(rig.is_idle());
        assert_eq!(rig.searches().len(), 1);
        rig.set_status(0);
        rig.advance(RETRY_FAILED);
        rig.look_up(&song);
        assert_eq!(rig.page(&song, None).url, Some(good));
        assert_eq!(rig.searches().len(), 2);
    }

    #[test]
    fn a_bad_address_in_a_cache_file_is_not_used() {
        let rig = Rig::new();
        let song = by_nora("Harbour");
        let mut texts = texts("About.");
        texts.url = Some("file:///etc/hosts".into());
        let answer = Stored::new(Some((99, texts)), unix_time());
        answer.write(&rig.cache_path(&song)).unwrap();
        rig.look_up(&song);
        let page = rig.page(&song, None);
        assert_eq!((about(&page).as_str(), &page.url), ("About.", &None));
    }

    #[test]
    fn outdated_page_is_shown_when_asking_fails() {
        let rig = Rig::new();
        let song = by_nora("Harbour");
        let other = by_nora("Lighthouse");
        rig.cache(&song, Some("Old."), 31);
        rig.cache(&other, Some("Old too."), 31);
        rig.set_status(500);
        rig.hang(Some("/search"));
        rig.genius().request(&song);
        rig.wait_until("the search", || !rig.searches().is_empty());
        assert!(!rig.genius().settled(&song));
        assert_eq!(rig.genius().page(&song, None), None);
        {
            // Nor is one on the way.
            let state = rig.genius().shared.lock();
            assert!(state.jobs.is_empty() && state.building.is_none() && state.pages.is_empty());
        }
        rig.hang(None);
        rig.look_up(&song);
        let old = rig.page(&song, None);
        assert_eq!(about(&old), "Old.");

        // It stays while Genius is asked again, and after the same answer.
        rig.set_status(0);
        rig.add("Harbour", "Old.");
        rig.hang(Some("/search"));
        rig.advance(RETRY_FAILED);
        rig.genius().request(&song);
        assert!(!rig.is_idle());
        assert!(rig.genius().settled(&song));
        assert_eq!(rig.page(&song, None), old);
        rig.hang(None);
        rig.look_up(&song);
        assert_eq!(rig.page(&song, None), old);
        assert_eq!(rig.searches().len(), 2);

        // An answer that differs replaces it.
        rig.set_status(500);
        rig.look_up(&other);
        assert_eq!(about(&rig.page(&other, None)), "Old too.");
        rig.set_status(0);
        rig.add("Lighthouse", "New.");
        rig.advance(RETRY_FAILED);
        rig.look_up(&other);
        assert_eq!(about(&rig.page(&other, None)), "New.");
    }

    #[test]
    fn failures_are_retried_after_their_time() {
        let minutes = |n: u64| Duration::from_secs(n * 60);
        for (status, wait) in [(500, minutes(2)), (429, minutes(10))] {
            let rig = Rig::new();
            rig.add("Harbour", "About.");
            rig.set_status(status);
            let song = by_nora("Harbour");
            rig.look_up(&song);
            assert_eq!(rig.genius().page(&song, None), None);
            assert!(!rig.cache_path(&song).exists());

            rig.advance(wait - Duration::from_secs(1));
            rig.genius().request(&song);
            assert!(rig.is_idle());
            assert_eq!(rig.searches().len(), 1);

            // It fails once more, then works.
            rig.advance(Duration::from_secs(1));
            rig.look_up(&song);
            assert_eq!(rig.searches().len(), 2);
            rig.genius().request(&song);
            assert!(rig.is_idle());
            rig.set_status(0);
            rig.advance(wait);
            rig.look_up(&song);
            assert_eq!(about(&rig.page(&song, None)), "About.");
            assert_eq!(rig.searches().len(), 3);
        }
    }

    #[test]
    fn refused_token_stops_all_requests() {
        for status in [401, 403] {
            let rig = Rig::new();
            let failed = by_nora("Failed");
            rig.set_status(500);
            rig.look_up(&failed);

            rig.set_status(status);
            rig.hang(Some("/search"));
            let stale = by_nora("Stale");
            rig.cache(&stale, Some("Old."), 31);
            rig.genius().request(&stale);
            rig.wait_until("the search", || rig.searches().len() == 2);
            // Waits for its turn.
            let waiting = by_nora("Waiting");
            rig.genius().request(&waiting);
            poll_until(|| {
                let state = rig.genius().shared.lock();
                state.latest(&[Step::ToAsk]).is_some()
            });
            rig.hang(None);
            rig.look_up(&waiting);
            rig.look_up(&stale);
            assert_eq!(rig.genius().page(&waiting, None), None);
            assert_eq!(about(&rig.page(&stale, None)), "Old.");

            // Only the cache answers from now on.
            rig.advance(Duration::from_secs(DAY));
            let cached = by_nora("Cached");
            rig.cache(&cached, Some("Cached."), 1);
            let outdated = by_nora("Outdated");
            rig.cache(&outdated, Some("Outdated."), 31);
            let new = by_nora("New");
            for song in [&failed, &waiting, &stale, &cached, &outdated, &new] {
                rig.look_up(song);
            }
            assert_eq!(about(&rig.page(&cached, None)), "Cached.");
            assert_eq!(about(&rig.page(&outdated, None)), "Outdated.");
            assert_eq!(rig.genius().page(&new, None), None);
            assert_eq!(rig.fake.lock().sent, 2);
        }
    }

    #[test]
    fn nothing_happens_without_a_token() {
        let rig = Rig::without_token();
        let song = by_nora("Harbour");
        rig.add("Harbour", "About.");
        rig.cache(&song, Some("Cached."), 1);
        rig.genius().request(&song);
        // Time for a thread to do what it must not.
        thread::sleep(Duration::from_millis(50));
        assert!(!rig.genius().settled(&song));
        assert!(!rig.genius().is_off(), "that is not known yet");
        assert_eq!(rig.genius().page(&song, None), None);
        assert_eq!(rig.ready(), 0);

        rig.token.send(false).unwrap();
        rig.wait_until("the token", || rig.ready() > 0);
        assert!(rig.genius().is_off());
        assert!(rig.genius().settled(&song));
        rig.genius().request(&song);
        assert!(rig.is_idle());
        assert!(rig.genius().settled(&by_nora("Never requested")));
        assert_eq!(rig.genius().page(&song, Some(&synced(LINES))), None);
        assert!(rig.is_idle());
        assert_eq!(rig.fake.lock().sent, 0);
        // The threads have ended.
        poll_until(|| Arc::strong_count(&rig.genius().shared) == 1);
    }

    #[test]
    fn token_file_turns_it_on() {
        let dir = temp_dir("genius-new");
        let (tx, rx) = mpsc::channel();
        let start = |token: Option<PathBuf>| {
            let tx = tx.clone();
            let on_ready = Box::new(move || tx.send(()).unwrap());
            Genius::new(token, Some(dir.join("cache")), on_ready)
        };
        let song = by_nora("Harbour");
        for token in [None, Some(dir.join("absent"))] {
            let genius = start(token);
            rx.recv_timeout(PATIENCE).unwrap();
            assert!(genius.settled(&song));
        }

        // No song is requested, so nothing is sent.
        let path = dir.join("token");
        fs::write(&path, "invented-Token_123\n").unwrap();
        let genius = start(Some(path));
        poll_until(|| genius.shared.lock().access != Access::Unknown);
        assert_eq!(genius.shared.lock().access, Access::On);
        assert!(!genius.is_off());
        assert!(!genius.settled(&song));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn songs_without_artist_or_title_are_settled() {
        let rig = Rig::without_token();
        for song in [key("", "Harbour", "Tides"), key("Nora Vale", "", "Tides")] {
            rig.genius().request(&song);
            assert!(rig.genius().settled(&song));
            assert_eq!(rig.genius().page(&song, None), None);
        }
        assert!(rig.genius().shared.lock().songs.is_empty());
        assert!(!rig.dir.join("cache").exists());
    }

    #[test]
    fn there_is_nothing_for_a_song_that_genius_does_not_have() {
        let rig = Rig::new();
        rig.add("Harbour", "About.");
        let (absent, cached) = (by_nora("Lighthouse"), by_nora("Cached"));
        rig.cache(&cached, None, 1);
        let nothing = |song: &SongKey| {
            [None, Some(synced(LINES))]
                .map(|lyrics| rig.genius().has_nothing(song, lyrics.as_ref()))
        };
        rig.hang(Some("/search"));
        assert_eq!(nothing(&absent), [false; 2], "never requested");
        rig.start_asking(&absent);
        assert_eq!(nothing(&absent), [false; 2], "first asked for");
        rig.hang(None);
        rig.look_up(&absent);
        assert_eq!(nothing(&absent), [true; 2]);
        rig.look_up(&cached);
        assert_eq!(nothing(&cached), [true; 2]);
        // It does not matter whether the song is still wanted.
        rig.frame(&[]);
        assert_eq!(nothing(&absent), [true; 2]);
    }

    #[test]
    fn there_is_nothing_after_a_failure_until_texts_are_there() {
        for (status, wait) in [(500, RETRY_FAILED), (429, RETRY_BUSY)] {
            let rig = Rig::new();
            rig.add("Harbour", "About.");
            rig.set_status(status);
            let song = by_nora("Harbour");
            let nothing = || rig.genius().has_nothing(&song, None);
            rig.hang(Some("/search"));
            rig.start_asking(&song);
            assert!(!nothing());
            rig.hang(None);
            rig.look_up(&song);
            assert!(nothing());

            // Asked for again, once in vain.
            for (status, found) in [(status, false), (0, true)] {
                rig.advance(wait);
                rig.hang(Some("/search"));
                rig.start_asking(&song);
                assert_eq!(rig.step(&song), Some(Step::Asking));
                assert!(nothing());
                rig.set_status(status);
                rig.hang(None);
                rig.wait_until("the answer", || rig.is_idle());
                assert_eq!(nothing(), !found);
            }
            // Neither while the page is built nor with it.
            assert_eq!(rig.genius().page(&song, None), None);
            assert!(!nothing());
            assert_eq!(about(&rig.page(&song, None)), "About.");
            assert!(!nothing());
        }
    }

    #[test]
    fn an_outdated_answer_with_texts_counts_when_asking_fails() {
        for status in [500, 429, 401] {
            let rig = Rig::new();
            let (song, missed) = (by_nora("Harbour"), by_nora("Lighthouse"));
            rig.cache(&song, Some("Old."), 31);
            rig.cache(&missed, None, 8);
            rig.set_status(status);
            for (song, nothing) in [(&song, false), (&missed, true)] {
                rig.look_up(song);
                assert_eq!(rig.genius().has_nothing(song, None), nothing, "{status}");
            }
            assert_eq!(about(&rig.page(&song, None)), "Old.");
            assert!(!rig.genius().has_nothing(&song, None));
        }
    }

    #[test]
    fn there_is_nothing_new_with_a_refused_token() {
        let rig = Rig::new();
        rig.set_status(401);
        let (first, later) = (by_nora("Harbour"), by_nora("Lighthouse"));
        let cached = by_nora("Cached");
        rig.cache(&cached, Some("Cached."), 1);
        for song in [&first, &later, &cached] {
            assert!(!rig.genius().has_nothing(song, None));
            rig.look_up(song);
        }
        assert!(rig.genius().has_nothing(&first, None) && rig.genius().has_nothing(&later, None));
        assert!(!rig.genius().has_nothing(&cached, None));
        assert!(rig.genius().has_nothing(&key("", "Harbour", ""), None));
        assert_eq!(rig.searches().len(), 1);
    }

    #[test]
    fn there_is_nothing_for_songs_that_cannot_be_looked_up_once_the_token_is_read() {
        let songs = [key("", "Harbour", "Tides"), key("Nora Vale", "", "Tides")];
        for has_token in [true, false] {
            let rig = Rig::without_token();
            let nothing = || songs.each_ref().map(|s| rig.genius().has_nothing(s, None));
            assert_eq!(nothing(), [false; 2]);
            assert_eq!(rig.ready(), 0);
            rig.token.send(has_token).unwrap();
            // Told by `on_ready`, as nothing else follows.
            rig.wait_until("the token", || rig.ready() == 1);
            assert_eq!(nothing(), [has_token; 2]);
            // Without a token there never is an answer.
            let song = by_nora("Harbour");
            rig.look_up(&song);
            assert_eq!(rig.genius().has_nothing(&song, None), has_token);
        }
    }

    #[test]
    fn there_is_nothing_with_an_empty_page_for_the_lyrics() {
        let rig = Rig::new();
        let song = by_nora("Harbour");
        rig.add("Harbour", "");
        rig.look_up(&song);
        let nothing = |lyrics| rig.genius().has_nothing(&song, lyrics);
        let (noted, other) = (synced(LINES), synced(["Nobody sings this"]));
        // Asking builds no page.
        for lyrics in [None, Some(&noted), Some(&other)] {
            assert!(!nothing(lyrics));
        }
        assert!(rig.is_idle() && rig.genius().shared.lock().pages.is_empty());

        // Its only annotation is on a line of one of them.
        assert_eq!(rig.page(&song, Some(&noted)).notes.len(), 1);
        assert!(!nothing(Some(&noted)) && !nothing(Some(&other)) && !nothing(None));
        assert!(rig.page(&song, Some(&other)).is_empty());
        assert!(nothing(Some(&other)) && !nothing(Some(&noted)) && !nothing(None));
        assert!(rig.page(&song, None).is_empty());
        assert!(nothing(None) && !nothing(Some(&noted)));
        // Plain lyrics have the page without any.
        let plain = Arc::new(Lyrics::Plain(LINES.map(String::from).to_vec()));
        assert!(nothing(Some(&plain)));
        assert!(rig.is_idle());

        // Dropped from the kept pages, it is one to be built.
        rig.genius().shared.lock().pages.clear();
        assert!(!nothing(None));
        assert_eq!(rig.genius().page(&song, None), None);
        assert!(rig.page(&song, None).is_empty() && nothing(None));

        // The About text alone is enough.
        let about = by_nora("About");
        rig.cache(&about, Some("About."), 1);
        rig.look_up(&about);
        assert!(rig.page(&about, Some(&other)).notes.is_empty());
        assert!(!rig.genius().has_nothing(&about, Some(&other)));
    }

    #[test]
    fn latest_request_goes_first() {
        let rig = Rig::without_token();
        for title in ["One", "Two", "Three", "Four"] {
            rig.genius().request(&by_nora(title));
        }
        // Asked for again while it waits.
        rig.genius().request(&by_nora("Two"));
        rig.token.send(true).unwrap();
        rig.wait_until("all songs", || rig.is_idle());
        assert_eq!(
            rig.searches(),
            [
                "Nora Vale two",
                "Nora Vale four",
                "Nora Vale three",
                "Nora Vale one"
            ]
        );
    }

    #[test]
    fn latest_request_is_waited_for_while_its_cache_file_is_read() {
        // The threads take no songs yet.
        let rig = Rig::without_token();
        let titles = ["First", "Second"].map(by_nora);
        let ids = titles.each_ref().map(|key| Identity::new(key).unwrap());
        titles.iter().for_each(|key| rig.genius().request(key));
        let mut state = rig.genius().shared.lock();
        state.songs.get_mut(&ids[0]).unwrap().step = Step::ToAsk;
        assert_eq!(state.next_to_ask(), None);
        assert_eq!(state.next_to_read().unwrap().0, ids[1]);
        assert_eq!(state.next_to_ask(), None);
        state.finish(&ids[1], None);
        assert_eq!(state.next_to_ask().unwrap().0, ids[0]);
        assert_eq!(state.next_to_ask(), None);
    }

    #[test]
    fn cached_pages_do_not_wait_for_a_request() {
        let rig = Rig::new();
        rig.hang(Some("/search"));
        let slow = by_nora("Slow");
        rig.genius().request(&slow);
        rig.wait_until("the search", || !rig.searches().is_empty());

        let cached = by_nora("Cached");
        rig.cache(&cached, Some("Cached."), 1);
        rig.genius().request(&cached);
        rig.wait_until("the cached song", || rig.genius().settled(&cached));
        let page = rig.page(&cached, Some(&synced(LINES)));
        assert_eq!(placed(&page.notes), [(3, "It never points to anywhere")]);
        assert!(!rig.genius().settled(&slow));
        assert_eq!(rig.searches().len(), 1);
    }

    #[test]
    fn songs_passed_by_are_not_asked_for() {
        for last_is_wanted in [true, false] {
            let rig = Rig::new();
            let titles: Vec<String> = (0..11).map(|i| format!("Song{i:02}")).collect();
            titles.iter().for_each(|title| rig.add(title, title));
            let songs: Vec<SongKey> = titles.iter().map(|title| by_nora(title)).collect();
            rig.hang(Some("/search"));
            rig.start_asking(&songs[0]);
            for (i, song) in songs.iter().enumerate().skip(1) {
                rig.frame(&[song]);
                // Some are passed by while they are looked for in the cache, others later.
                if i % 2 == 0 {
                    rig.wait_until_queued(song);
                }
                rig.frame(&[song]);
            }
            let mut expected = vec!["Nora Vale song00"];
            if last_is_wanted {
                expected.push("Nora Vale song10");
            } else {
                rig.frame(&[]);
            }
            rig.hang(None);
            rig.wait_until("the lookups", || rig.is_idle());
            assert_eq!(rig.searches(), expected);

            // The one that was being asked for is finished.
            assert!(rig.genius().settled(&songs[0]));
            assert!(rig.cache_path(&songs[0]).exists());
            assert_eq!(about(&rig.page(&songs[0], None)), "Song00");
            assert_eq!(rig.genius().settled(&songs[10]), last_is_wanted);
            assert!(!rig.genius().settled(&songs[5]));

            // One that was passed by is asked for when it comes up again.
            rig.look_up(&songs[5]);
            expected.push("Nora Vale song05");
            assert_eq!(rig.searches(), expected);
        }
    }

    #[test]
    fn withdrawn_song_is_asked_for_once_when_requested_again() {
        let rig = Rig::new();
        rig.add("Harbour", "About.");
        let (slow, song) = (by_nora("Slow"), by_nora("Harbour"));
        rig.hang(Some("/search"));
        rig.start_asking(&slow);
        for _ in 0..3 {
            rig.frame(&[&song]);
            rig.wait_until_queued(&song);
            rig.frame(&[]);
            assert_eq!(rig.step(&song), None);
            assert!(!rig.genius().settled(&song));
        }
        // The one being asked for is not asked for twice either.
        rig.frame(&[&slow]);
        rig.frame(&[&song]);
        rig.hang(None);
        rig.wait_until("the lookups", || rig.is_idle());
        assert_eq!(rig.searches(), ["Nora Vale slow", "Nora Vale harbour"]);
        assert_eq!(about(&rig.page(&song, None)), "About.");
    }

    #[test]
    fn song_withdrawn_while_its_cache_file_is_read_is_asked_for_once() {
        for days in [None, Some(31), Some(1)] {
            // The threads take no songs yet.
            let rig = Rig::without_token();
            rig.add("Harbour", "New.");
            let song = by_nora("Harbour");
            let id = Identity::new(&song).unwrap();
            if let Some(days) = days {
                rig.cache(&song, Some("Old."), days);
            }
            let shared = &rig.genius().shared;
            rig.frame(&[&song]);
            assert!(shared.lock().next_to_read().is_some());
            rig.frame(&[]);
            assert_eq!(rig.step(&song), None);
            read(shared, &id, &song);
            assert_eq!(rig.step(&song), None);

            // The first read ends after the song was requested again, at whatever step it is.
            rig.frame(&[&song]);
            for step in [Step::ToAsk, Step::Asking, Step::Done(None), Step::ToRead] {
                shared.lock().songs.get_mut(&id).unwrap().step = step;
                read(shared, &id, &song);
                assert_eq!(rig.step(&song), Some(step));
                assert!(!rig.genius().settled(&song));
                assert!(shared.lock().songs[&id].texts.is_none());
            }
            assert_eq!(rig.ready(), 0);

            rig.token.send(true).unwrap();
            rig.look_up(&song);
            let is_fresh = days == Some(1);
            assert_eq!(rig.searches().len(), usize::from(!is_fresh));
            let expected = if is_fresh { "Old." } else { "New." };
            assert_eq!(about(&rig.page(&song, None)), expected);
        }
    }

    #[test]
    fn a_waiting_song_goes_on_when_the_one_before_it_is_withdrawn() {
        let rig = Rig::new();
        let (wanted, passed) = (by_nora("Wanted"), by_nora("Passed"));
        // As if the cache file of a song requested later were being read all the time.
        let reading = Song {
            key: passed.clone(),
            requested: u64::MAX,
            step: Step::Reading,
            settled: false,
            texts: None,
        };
        let id = Identity::new(&passed).unwrap();
        rig.genius().shared.lock().songs.insert(id, reading);
        rig.genius().request(&wanted);
        rig.wait_until_queued(&wanted);
        // Time for the thread to find that it has to wait.
        thread::sleep(Duration::from_millis(20));
        assert!(rig.searches().is_empty());
        rig.frame(&[&wanted]);
        rig.wait_until("the lookup", || rig.is_idle());
        assert_eq!(rig.searches(), ["Nora Vale wanted"]);
    }

    #[test]
    fn finished_songs_stay_when_they_are_not_wanted() {
        let rig = Rig::new();
        rig.add("Harbour", "About.");
        let (found, missed, failed) = (by_nora("Harbour"), by_nora("Absent"), by_nora("Failed"));
        rig.look_up(&found);
        rig.look_up(&missed);
        rig.cache(&failed, Some("Old."), 31);
        rig.set_status(500);
        rig.look_up(&failed);
        let pages = [&found, &failed].map(|song| rig.page(song, None));
        let is_unchanged = || {
            assert!([&found, &missed, &failed].map(|s| rig.genius().settled(s)) == [true; 3]);
            assert_eq!(rig.genius().page(&found, None), Some(pages[0].clone()));
            assert_eq!(rig.genius().page(&failed, None), Some(pages[1].clone()));
        };
        for _ in 0..3 {
            rig.frame(&[]);
            is_unchanged();
            rig.frame(&[&found, &missed, &failed]);
            is_unchanged();
            assert!(rig.is_idle());
        }
        assert_eq!(rig.searches().len(), 3);

        // Nor is anything forgotten about one that waits to be asked for again.
        rig.hang(Some("/search"));
        rig.start_asking(&by_nora("Slow"));
        let ready = rig.ready();
        rig.advance(RETRY_FAILED);
        for _ in 0..3 {
            rig.frame(&[&failed]);
            assert_eq!(rig.step(&failed), Some(Step::ToAsk));
            is_unchanged();
            rig.frame(&[]);
            assert!(matches!(rig.step(&failed), Some(Step::Done(Some(_)))));
            is_unchanged();
        }
        // The frames themselves call for no others.
        assert_eq!(rig.ready(), ready);
        rig.hang(None);
        rig.wait_until("the lookup", || rig.is_idle());
        assert_eq!(rig.searches().len(), 4);
    }

    #[test]
    fn the_next_song_stays_queued_while_it_is_wanted() {
        let rig = Rig::new();
        rig.add("Next", "About.");
        let (current, next) = (by_nora("Current"), by_nora("Next"));
        rig.cache(&current, Some("Cached."), 1);
        rig.hang(Some("/search"));
        rig.start_asking(&by_nora("Slow"));
        rig.frame(&[&current]);
        rig.wait_until("the cached song", || rig.genius().settled(&current));
        rig.frame(&[&current, &next]);
        rig.wait_until_queued(&next);
        let ready = rig.ready();
        for _ in 0..100 {
            rig.frame(&[&current, &next]);
            assert!(rig.genius().settled(&current));
            assert_eq!(rig.step(&next), Some(Step::ToAsk));
        }
        assert_eq!(rig.ready(), ready);
        rig.hang(None);
        rig.wait_until("the lookups", || rig.is_idle());
        assert_eq!(rig.searches(), ["Nora Vale slow", "Nora Vale next"]);
        assert_eq!(about(&rig.page(&next, None)), "About.");
    }

    #[test]
    fn too_many_requests_hold_back_every_song() {
        let rig = Rig::new();
        let titles = ["Failed", "First", "Second", "Stale", "New", "Fresh"];
        let songs = titles.map(by_nora);
        titles.iter().for_each(|title| rig.add(title, "New."));
        let [failed, first, second, stale, new, fresh] = &songs;
        rig.cache(second, Some("Old."), 31);
        rig.cache(stale, Some("Old."), 31);
        rig.cache(fresh, Some("Cached."), 1);
        rig.set_status(500);
        rig.look_up(failed);

        rig.set_status(429);
        rig.hang(Some("/search"));
        rig.start_asking(first);
        rig.frame(&[first, second]);
        rig.wait_until_queued(second);
        rig.hang(None);
        rig.wait_until("the answer", || rig.is_idle());
        assert!(rig.genius().settled(first) && rig.genius().settled(second));
        assert_eq!(rig.genius().page(first, None), None);
        assert_eq!(about(&rig.page(second, None)), "Old.");
        assert_eq!(rig.searches().len(), 2);

        // Songs that come up during the wait.
        rig.set_status(0);
        for song in [stale, new, fresh] {
            rig.frame(&[song]);
            rig.wait_until("the cache", || rig.genius().settled(song));
            assert!(rig.is_idle());
        }
        assert_eq!(about(&rig.page(stale, None)), "Old.");
        assert_eq!(rig.genius().page(new, None), None);
        assert_eq!(about(&rig.page(fresh, None)), "Cached.");

        // The time of the song that failed before is over sooner, but it has to wait too.
        rig.advance(RETRY_BUSY - Duration::from_secs(1));
        for song in &songs {
            rig.frame(&[song]);
            assert!(rig.is_idle() && rig.genius().settled(song));
        }
        assert_eq!(rig.searches().len(), 2);

        rig.advance(Duration::from_secs(1));
        for song in [new, stale, second, first, failed] {
            rig.frame(&[song]);
            rig.wait_until("the lookup", || rig.is_idle());
            assert_eq!(about(&rig.page(song, None)), "New.", "{}", song.title);
        }
        rig.look_up(fresh);
        assert_eq!(rig.searches().len(), 7);
    }

    #[test]
    fn too_many_requests_hold_back_a_song_whose_cache_file_is_read() {
        for days in [None, Some(31), Some(1)] {
            let rig = Rig::new();
            rig.add("Harbour", "New.");
            let (slow, song) = (by_nora("Slow"), by_nora("Harbour"));
            let id = Identity::new(&song).unwrap();
            if let Some(days) = days {
                rig.cache(&song, Some("Old."), days);
            }
            rig.set_status(429);
            rig.hang(Some("/search"));
            rig.start_asking(&slow);
            // Read by the test instead of the thread.
            let reading = Song {
                key: song.clone(),
                requested: u64::MAX,
                step: Step::Reading,
                settled: false,
                texts: None,
            };
            let shared = &rig.genius().shared;
            shared.lock().songs.insert(id.clone(), reading);
            rig.hang(None);
            rig.wait_until("the answer", || rig.genius().settled(&slow));
            assert_eq!(rig.step(&song), Some(Step::Reading));
            read(shared, &id, &song);
            assert!(rig.is_idle() && rig.genius().settled(&song));
            match days {
                Some(_) => assert_eq!(about(&rig.page(&song, None)), "Old."),
                None => assert_eq!(rig.genius().page(&song, None), None),
            }

            rig.set_status(0);
            rig.advance(RETRY_BUSY);
            rig.look_up(&song);
            let is_fresh = days == Some(1);
            assert_eq!(rig.searches().len(), if is_fresh { 1 } else { 2 });
        }
    }

    #[test]
    fn a_failure_holds_back_only_its_song() {
        let rig = Rig::new();
        let songs = ["Failed", "Waiting", "New"].map(by_nora);
        rig.set_status(500);
        rig.hang(Some("/search"));
        rig.start_asking(&songs[0]);
        rig.frame(&[&songs[1]]);
        rig.wait_until_queued(&songs[1]);
        rig.hang(None);
        rig.wait_until("the lookups", || rig.is_idle());
        rig.look_up(&songs[2]);
        rig.look_up(&songs[0]);
        assert_eq!(
            rig.searches(),
            ["Nora Vale failed", "Nora Vale waiting", "Nora Vale new"]
        );
    }

    #[test]
    fn answers_survive_a_cache_that_cannot_be_written() {
        let dir = temp_dir("genius-no-cache");
        let file = dir.join("file");
        fs::write(&file, "").unwrap();
        for cache in [None, Some(file.join("cache"))] {
            let rig = Rig::with_cache(temp_dir("genius"), cache);
            rig.token.send(true).unwrap();
            rig.add("Harbour", "About.");
            let song = by_nora("Harbour");
            rig.look_up(&song);
            assert_eq!(about(&rig.page(&song, None)), "About.");
            rig.look_up(&song);
            assert_eq!(rig.searches().len(), 1);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn page_is_built_once_for_the_same_words() {
        let rig = Rig::new();
        rig.add("Harbour", "About.");
        let song = by_nora("Harbour");
        rig.look_up(&song);
        let lyrics = synced(LINES);
        let page = rig.page(&song, Some(&lyrics));
        assert_eq!(placed(&page.notes), [(3, "It never points to anywhere")]);

        let Lyrics::Synced(lines) = &*lyrics else {
            unreachable!()
        };
        let mut later = lines.clone();
        for line in &mut later {
            line.time += Duration::from_millis(1500);
        }
        let blank = LyricLine {
            time: Duration::ZERO,
            text: String::new(),
        };
        let mut more = lines.clone();
        more.insert(1, blank.clone());
        let mut fewer = more.clone();
        fewer.remove(1);
        more.insert(0, blank);
        for lines in [later, more, fewer] {
            let lyrics = Lyrics::Synced(lines);
            let line = singers::sung(&lyrics)[page.notes[0].line].1;
            assert_eq!(line, LINES[3]);
            let again = rig.genius().page(&song, Some(&Arc::new(lyrics)));
            assert!(Arc::ptr_eq(&again.unwrap(), &page));
        }
        assert!(rig.is_idle());
        assert_eq!(rig.genius().shared.lock().pages.len(), 1);
    }

    #[test]
    fn other_lyrics_get_a_page_of_their_own() {
        let rig = Rig::new();
        rig.add("Harbour", "About.");
        let song = by_nora("Harbour");
        rig.look_up(&song);
        let bare = rig.page(&song, None);
        assert_eq!((about(&bare).as_str(), bare.notes.len()), ("About.", 0));
        let plain = Arc::new(Lyrics::Plain(LINES.map(String::from).to_vec()));
        assert_eq!(rig.page(&song, Some(&plain)), bare);

        let page = rig.page(&song, Some(&synced(LINES)));
        assert_ne!(page.id, bare.id);
        assert_eq!(about(&page), "About.");
        assert_eq!(placed(&page.notes), [(3, "It never points to anywhere")]);

        let other = rig.page(&song, Some(&synced(LINES[2..].iter().copied())));
        assert_ne!(other.id, page.id);
        assert_eq!(placed(&other.notes), [(1, "It never points to anywhere")]);
        assert_eq!(rig.page(&song, Some(&synced(LINES))), page);
        assert_eq!(rig.searches().len(), 1);
    }

    /// A song whose answer is known while the threads wait for the token, so that its pages stay
    /// queued.
    fn known_before_the_token(rig: &Rig) -> SongKey {
        let song = by_nora("Harbour");
        rig.genius().request(&song);
        let id = Identity::new(&song).unwrap();
        let mut state = rig.genius().shared.lock();
        state.set_texts(&id, Some(texts("About.")));
        state.finish(&id, None);
        drop(state);
        song
    }

    /// Whether the queued pages have notes, in the order they were queued.
    fn queued(rig: &Rig) -> Vec<bool> {
        let state = rig.genius().shared.lock();
        let jobs = state.jobs.iter();
        jobs.map(|job| job.source.lyrics.is_some()).collect()
    }

    #[test]
    fn two_pages_of_a_song_wanted_at_a_time_are_both_built() {
        let rig = Rig::without_token();
        let song = known_before_the_token(&rig);
        let lyrics = synced(LINES);
        // Each frame asks for both, and neither takes the other's place.
        for _ in 0..5 {
            assert_eq!(rig.genius().page(&song, None), None);
            assert_eq!(rig.genius().page(&song, Some(&lyrics)), None);
            assert_eq!(queued(&rig), [false, true]);
        }
        rig.token.send(true).unwrap();
        let (bare, noted) = (rig.page(&song, None), rig.page(&song, Some(&lyrics)));
        assert_eq!((bare.notes.len(), noted.notes.len()), (0, 1));
        for _ in 0..5 {
            let again = rig.genius().page(&song, None);
            assert!(Arc::ptr_eq(&again.unwrap(), &bare));
            let again = rig.genius().page(&song, Some(&lyrics));
            assert!(Arc::ptr_eq(&again.unwrap(), &noted));
        }
        assert!(rig.is_idle());
        assert_eq!(rig.genius().shared.lock().pages.len(), 2);
        assert_eq!(rig.fake.lock().sent, 0);
    }

    #[test]
    fn pages_for_lyrics_that_are_gone_do_not_pile_up() {
        let rig = Rig::without_token();
        let song = known_before_the_token(&rig);
        for i in 0..5 {
            let lyrics = synced([format!("Version {i}").as_str()]);
            for _ in 0..2 {
                assert_eq!(rig.genius().page(&song, None), None);
                assert_eq!(rig.genius().page(&song, Some(&lyrics)), None);
            }
            let mut queued = queued(&rig);
            queued.sort();
            assert_eq!(queued, [false, true]);
            let state = rig.genius().shared.lock();
            let wanted = Some(singers::fingerprint(&lyrics));
            assert!(state.jobs.iter().any(|job| job.source.lyrics == wanted));
        }
    }

    #[test]
    fn replaced_lyrics_do_not_get_the_page_under_way() {
        let rig = Rig::new();
        rig.add("Harbour", "About.");
        let song = by_nora("Harbour");
        rig.look_up(&song);
        let genius = rig.genius();
        let texts = genius
            .shared
            .lock()
            .songs
            .values()
            .next()
            .unwrap()
            .texts
            .clone();
        let number = texts.unwrap().number;
        let source = |lyrics: &Lyrics| Source {
            texts: number,
            lyrics: Some(singers::fingerprint(lyrics)),
        };
        // As if the page for the first lyrics were being built.
        let (first, second) = (synced(LINES), synced(LINES[2..].iter().copied()));
        genius.shared.lock().building = Some(source(&first));
        assert_eq!(genius.page(&song, Some(&first)), None);
        assert!(genius.shared.lock().jobs.is_empty());
        let page = rig.page(&song, Some(&second));
        assert_eq!(placed(&page.notes), [(1, "It never points to anywhere")]);
    }

    #[test]
    fn the_last_pages_are_kept() {
        let rig = Rig::new();
        rig.add("Harbour", "About.");
        let song = by_nora("Harbour");
        rig.look_up(&song);
        let shown = synced(LINES);
        let versions: Vec<_> = (0..8)
            .map(|i| synced([format!("Version {i}").as_str()]))
            .collect();
        let page = rig.page(&song, Some(&shown));
        let first = rig.page(&song, Some(&versions[0]));
        for lyrics in &versions[1..] {
            rig.page(&song, Some(lyrics));
            // In use all the time, so it stays.
            assert_eq!(rig.genius().page(&song, Some(&shown)), Some(page.clone()));
        }
        assert_eq!(rig.genius().shared.lock().pages.len(), 8);
        assert_eq!(rig.genius().page(&song, Some(&versions[0])), None);
        assert_ne!(rig.page(&song, Some(&versions[0])).id, first.id);
    }

    #[test]
    fn dropping_it_ends_the_threads() {
        let mut rig = Rig::new();
        rig.look_up(&by_nora("Harbour"));
        rig.hang(Some("/search"));
        rig.genius().request(&by_nora("Slow"));
        rig.wait_until("the search", || rig.searches().len() == 2);
        rig.genius().request(&by_nora("Never asked for"));
        // The token and the song.
        rig.wait_until("the first song", || rig.ready() == 2);
        rig.genius = None;
        rig.hang(None);
        rig.gone.recv_timeout(PATIENCE).unwrap();
        assert_eq!(rig.searches().len(), 2);
        assert_eq!(rig.ready(), 2);
    }
}
