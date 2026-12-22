//! Lyrics lookup, parsing and caching.

pub mod align;
pub mod lrc;
pub mod manual;
pub mod search;
pub mod singers;
pub mod sources;
pub mod sync_edit;
pub mod timing;

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

pub use manual::read_lyrics_file;
pub use singers::{PasteError, Singers};
pub use timing::Adjustments;

use timing::{stretch_factor, Timing};

/// Delays before the automatic retries of a requested song whose lookup failed on a network
/// error. While they are pending the song reports `Loading`.
const RETRY_BACKOFF: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(6),
    Duration::from_secs(20),
];
/// Delay before a lookup that failed on a network error may be requested again once the
/// automatic retries are used up.
const RETRY_AFTER: Duration = Duration::from_secs(60);
/// Lookup threads. With two, a slow prefetch never holds up the current song.
const WORKERS: usize = 2;

/// Identifies a song for lyrics lookup.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SongKey {
    /// MPD-relative file path, an absolute path for a local file played by another player, or
    /// a URL or other identifier for a track with no local file.
    pub file: String,
    pub artist: String,
    pub title: String,
    pub album: String,
    pub duration: Option<Duration>,
}

/// A timestamped lyric line. Empty text marks an instrumental gap.
#[derive(Clone, Debug, PartialEq)]
pub struct LyricLine {
    pub time: Duration,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lyrics {
    Synced(Vec<LyricLine>),
    Plain(Vec<String>),
}

impl Lyrics {
    /// Index of the line active at `elapsed` (last line with time <= elapsed).
    /// None before the first line or for plain lyrics.
    pub fn current_line(&self, elapsed: Duration) -> Option<usize> {
        match self {
            Lyrics::Synced(lines) => lines.partition_point(|l| l.time <= elapsed).checked_sub(1),
            Lyrics::Plain(_) => None,
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Lyrics::Synced(lines) => lines.len(),
            Lyrics::Plain(lines) => lines.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn is_synced(&self) -> bool {
        matches!(self, Lyrics::Synced(_))
    }
}

/// Lyrics state of a song. `Found` lyrics have the song's timing adjustments applied.
#[derive(Clone, Debug)]
pub enum LyricsState {
    Loading,
    Found(Arc<Lyrics>),
    NotFound,
}

/// An online lyrics service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provider {
    Lrclib,
    Kugou,
}

impl Provider {
    pub fn name(self) -> &'static str {
        match self {
            Provider::Lrclib => "LRCLIB",
            Provider::Kugou => "KuGou",
        }
    }

    /// Identifier stored in cache files.
    pub(crate) fn tag(self) -> &'static str {
        match self {
            Provider::Lrclib => "lrclib",
            Provider::Kugou => "kugou",
        }
    }

    pub(crate) fn from_tag(tag: &str) -> Option<Self> {
        [Provider::Lrclib, Provider::Kugou]
            .into_iter()
            .find(|p| p.tag().eq_ignore_ascii_case(tag.trim()))
    }
}

impl fmt::Display for Provider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Where the shown lyrics came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Saved through the manual lyrics store.
    Manual,
    /// A `.lrc`/`.txt` file next to the audio file.
    Sidecar,
    /// The local lyrics folder.
    Local,
    /// The on-disk cache of an earlier download.
    Cache(Provider),
    /// Downloaded for this lookup.
    Online(Provider),
}

impl fmt::Display for Origin {
    /// "Manual", "Sidecar", "Local", "Cache (LRCLIB)", "LRCLIB", "KuGou".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Origin::Manual => f.write_str("Manual"),
            Origin::Sidecar => f.write_str("Sidecar"),
            Origin::Local => f.write_str("Local"),
            Origin::Cache(p) => write!(f, "Cache ({p})"),
            Origin::Online(p) => f.write_str(p.name()),
        }
    }
}

/// Details of a song's found lyrics.
#[derive(Clone, Debug, PartialEq)]
pub struct LyricsInfo {
    pub origin: Origin,
    pub synced: bool,
    /// The text the lyrics were parsed from (LRC or plain), without timing adjustments.
    pub text: Arc<str>,
    pub adjustments: Adjustments,
    /// The `[length:]` tag.
    pub length: Option<Duration>,
    /// Stretching has an effect: the lyrics are synced, carry a `[length:]` tag and the
    /// song's duration is known.
    pub can_stretch: bool,
    /// Who sings which line; None when no performers are saved for these lyrics.
    pub singers: Option<Arc<Singers>>,
}

/// Why the performers of a song were not saved.
#[derive(Debug)]
pub enum SaveError {
    Paste(PasteError),
    Io(io::Error),
    /// The song's lyrics are not loaded, or there are none.
    NoLyrics,
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaveError::Paste(e) => e.fmt(f),
            SaveError::Io(e) => e.fmt(f),
            SaveError::NoLyrics => f.write_str("The song has no lyrics yet"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct LyricsConfig {
    /// MPD music root; enables sidecar `.lrc`/`.txt` lookup next to MPD's audio files. Songs
    /// with an absolute path get the lookup without it.
    pub music_dir: Option<PathBuf>,
    /// Folder of `<artist> - <title>.lrc` files.
    pub local_dir: PathBuf,
    /// Folder of lyrics saved in the lyrics manager, per-song timing adjustments and
    /// performers.
    pub manual_dir: PathBuf,
    /// Cache of downloaded lyrics and not-found markers.
    pub cache_dir: Option<PathBuf>,
    /// Enables online lookups.
    pub online: bool,
}

impl LyricsConfig {
    /// `<cache dir>/encore/lyrics`. Cache files from the legacy `mpd-display-rs` folder are
    /// copied over when the new folder does not exist yet.
    pub fn default_cache_dir() -> Option<PathBuf> {
        let base = dirs::cache_dir()?;
        let dir = base.join("encore").join("lyrics");
        migrate_legacy_cache(&base.join("mpd-display-rs").join("lyrics"), &dir);
        Some(dir)
    }
}

/// Copies the files of `old` into `new` when `old` exists and `new` does not. `old` is left intact.
fn migrate_legacy_cache(old: &Path, new: &Path) {
    if new.exists() || !old.is_dir() {
        return;
    }
    let result = std::fs::create_dir_all(new).and_then(|()| {
        for entry in std::fs::read_dir(old)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                std::fs::copy(entry.path(), new.join(entry.file_name()))?;
            }
        }
        Ok(())
    });
    if let Err(e) = result {
        log::warn!(
            "failed to copy the lyrics cache from {}: {e}",
            old.display()
        );
    }
}

/// Found lyrics before timing adjustments.
struct Raw {
    lyrics: Arc<Lyrics>,
    origin: Origin,
    text: Arc<str>,
    /// The saved performers of the song, which may have been made for other lyrics.
    singers: Option<Arc<Singers>>,
}

impl Raw {
    /// The adjusted lyrics and their details.
    fn present(&self, key: &SongKey, adj: Adjustments) -> (LyricsState, Arc<LyricsInfo>) {
        let length = lrc::length_tag(&self.text);
        let timing = Timing::new(adj, length, key.duration);
        let lyrics = if timing.is_identity() {
            Arc::clone(&self.lyrics)
        } else {
            Arc::new(timing.apply(&self.lyrics))
        };
        let synced = self.lyrics.is_synced();
        let info = LyricsInfo {
            origin: self.origin,
            synced,
            text: Arc::clone(&self.text),
            adjustments: adj,
            length,
            can_stretch: synced && stretch_factor(length, key.duration).is_some(),
            singers: self.singers.clone().filter(|s| s.fits(&self.lyrics)),
        };
        (LyricsState::Found(lyrics), Arc::new(info))
    }
}

struct Slot {
    state: LyricsState,
    raw: Option<Raw>,
    info: Option<Arc<LyricsInfo>>,
    /// Set after a transient failure; the key may be looked up again after this instant.
    retry_at: Option<Instant>,
    /// The failure happened in a prefetch, so a request retries at once.
    retry_on_request: bool,
    /// Consecutive transient failures of requested lookups.
    failures: u32,
    /// Lookup results for an older generation are discarded.
    generation: u64,
}

impl Slot {
    fn loading(generation: u64, failures: u32) -> Self {
        Self {
            state: LyricsState::Loading,
            raw: None,
            info: None,
            retry_at: None,
            retry_on_request: false,
            failures,
            generation,
        }
    }

    /// Replaces the saved performers of found lyrics. `singers` is what the file holds, for
    /// whichever lyrics it was made.
    fn set_singers(&mut self, key: &SongKey, singers: Option<Arc<Singers>>) {
        if let (Some(raw), Some(info)) = (&mut self.raw, &mut self.info) {
            raw.singers = singers;
            *info = raw.present(key, info.adjustments).1;
        }
    }
}

#[derive(Default)]
struct Queue {
    slots: HashMap<SongKey, Slot>,
    /// Requested songs, most recent first.
    high: VecDeque<SongKey>,
    low: VecDeque<SongKey>,
    /// Automatic retries of failed requests.
    delayed: Vec<(Instant, SongKey)>,
    next_generation: u64,
    shutdown: bool,
}

impl Queue {
    fn generation(&mut self) -> u64 {
        self.next_generation += 1;
        self.next_generation
    }

    fn unqueue(&mut self, key: &SongKey) {
        self.high.retain(|k| k != key);
        self.low.retain(|k| k != key);
        self.delayed.retain(|(_, k)| k != key);
    }

    /// Next key to look up and whether it was requested; moves due retries into `high`.
    fn pop(&mut self, now: Instant) -> Option<(SongKey, bool)> {
        let (due, waiting) = std::mem::take(&mut self.delayed)
            .into_iter()
            .partition(|(at, _)| *at <= now);
        self.delayed = waiting;
        self.high.extend(due.into_iter().map(|(_, k)| k));
        self.high
            .pop_front()
            .map(|k| (k, true))
            .or_else(|| self.low.pop_front().map(|k| (k, false)))
    }
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
    /// Held from reading or changing a performers file until the slot shows its contents, so
    /// that a lookup never brings back performers that were replaced or deleted meanwhile.
    /// Taken before `queue`, never while holding it.
    singers_files: Mutex<()>,
    config: LyricsConfig,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_singers_files(&self) -> MutexGuard<'_, ()> {
        self.singers_files.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Looks up lyrics on background threads and keeps results in memory.
///
/// Requests are served before prefetches, the most recently requested song first. A
/// requested song whose online lookup fails transiently is retried automatically after
/// [`RETRY_BACKOFF`] while it reports `Loading`.
pub struct LyricsProvider {
    shared: Arc<Shared>,
}

impl LyricsProvider {
    /// `on_ready` is called from a worker thread whenever a lookup finishes.
    pub fn new(config: LyricsConfig, on_ready: Box<dyn Fn() + Send + Sync>) -> Self {
        let agent = config.online.then(sources::new_agent);
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::default()),
            wake: Condvar::new(),
            singers_files: Mutex::new(()),
            config,
        });
        let on_ready: Arc<dyn Fn() + Send + Sync> = Arc::from(on_ready);
        for i in 0..WORKERS {
            let worker = Arc::clone(&shared);
            let on_ready = Arc::clone(&on_ready);
            let agent = agent.clone();
            let spawned = thread::Builder::new()
                .name(format!("lyrics-{i}"))
                .spawn(move || worker_loop(&worker, agent.as_ref(), &*on_ready));
            if let Err(e) = spawned {
                log::warn!("failed to start lyrics worker: {e}");
            }
        }
        Self { shared }
    }

    /// Queues a high-priority lookup unless the song is already known or in flight. The most
    /// recent request is served first.
    pub fn request(&self, key: &SongKey) {
        self.enqueue(key, true);
    }

    /// Queues a low-priority lookup, served after all pending requests.
    pub fn prefetch(&self, key: &SongKey) {
        self.enqueue(key, false);
    }

    /// Current state for a song; unknown songs report `Loading`.
    pub fn get(&self, key: &SongKey) -> LyricsState {
        self.shared
            .lock()
            .slots
            .get(key)
            .map_or(LyricsState::Loading, |s| s.state.clone())
    }

    /// Origin, raw text and adjustments of the song's found lyrics; None while loading or
    /// when no lyrics were found.
    pub fn info(&self, key: &SongKey) -> Option<Arc<LyricsInfo>> {
        self.shared.lock().slots.get(key)?.info.clone()
    }

    /// Forgets the song's lyrics and looks them up again with high priority. A lookup in
    /// flight for the song is discarded.
    pub fn reload(&self, key: &SongKey) {
        let mut q = self.shared.lock();
        q.slots.remove(key);
        q.unqueue(key);
        drop(q);
        self.enqueue(key, true);
    }

    /// Whether the song has manually saved lyrics.
    pub fn has_override(&self, key: &SongKey) -> bool {
        manual::has_override(&self.shared.config.manual_dir, key)
    }

    /// Saves `text` (LRC or plain text) as the song's lyrics, ahead of every other source,
    /// and shows it at once with the song's timing adjustments. Fails when the text holds no
    /// lyrics or the file cannot be written.
    pub fn save_override(&self, key: &SongKey, text: &str) -> io::Result<()> {
        let dir = self.manual_dir();
        let lyrics = manual::write_override(dir, key, text)?;
        let adj = manual::read_adjustments(dir, key);
        let _files = self.shared.lock_singers_files();
        let raw = Raw {
            lyrics: Arc::new(lyrics),
            origin: Origin::Manual,
            text: Arc::from(text),
            singers: singers::read(dir, key).map(Arc::new),
        };
        let mut q = self.shared.lock();
        q.unqueue(key);
        let generation = q.generation();
        let mut slot = Slot::loading(generation, 0);
        let (state, info) = raw.present(key, adj);
        slot.state = state;
        slot.info = Some(info);
        slot.raw = Some(raw);
        q.slots.insert(key.clone(), slot);
        Ok(())
    }

    /// Removes the song's manual lyrics and looks the song up again.
    pub fn delete_override(&self, key: &SongKey) -> io::Result<()> {
        manual::delete_override(self.manual_dir(), key)?;
        self.reload(key);
        Ok(())
    }

    /// The song's timing adjustments; defaults when none are saved.
    pub fn adjustments(&self, key: &SongKey) -> Adjustments {
        if let Some(info) = self.info(key) {
            return info.adjustments;
        }
        manual::read_adjustments(self.manual_dir(), key)
    }

    /// Saves the song's timing adjustments and applies them to its shown lyrics at once.
    pub fn set_adjustments(&self, key: &SongKey, adj: Adjustments) -> io::Result<()> {
        manual::write_adjustments(self.manual_dir(), key, adj)?;
        let mut q = self.shared.lock();
        if let Some(slot) = q.slots.get_mut(key) {
            if let Some(raw) = &slot.raw {
                let (state, info) = raw.present(key, adj);
                slot.state = state;
                slot.info = Some(info);
            }
        }
        Ok(())
    }

    /// Reads who sings which line from the headings of `pasted`, the song's lyrics with
    /// headings such as `[Verse 1: Name]`, saves it and shows it at once. Only line numbers
    /// and names are saved, and they are shown only with the lyrics they were made for.
    pub fn save_singers(&self, key: &SongKey, pasted: &str) -> Result<Arc<Singers>, SaveError> {
        let lyrics = self
            .shared
            .lock()
            .slots
            .get(key)
            .and_then(|slot| slot.raw.as_ref())
            .map(|raw| Arc::clone(&raw.lyrics))
            .ok_or(SaveError::NoLyrics)?;
        let singers = Singers::from_pasted(pasted, &lyrics).map_err(SaveError::Paste)?;
        let singers = Arc::new(singers);

        let _files = self.shared.lock_singers_files();
        singers::write(self.manual_dir(), key, &singers).map_err(SaveError::Io)?;
        self.show_singers(key, Some(Arc::clone(&singers)));
        Ok(singers)
    }

    /// Removes the song's saved performers.
    pub fn delete_singers(&self, key: &SongKey) -> io::Result<()> {
        let _files = self.shared.lock_singers_files();
        singers::delete(self.manual_dir(), key)?;
        self.show_singers(key, None);
        Ok(())
    }

    /// Passes the contents of the song's performers file on to its slot. Lyrics that are still
    /// looked up read the file when they are found.
    fn show_singers(&self, key: &SongKey, singers: Option<Arc<Singers>>) {
        if let Some(slot) = self.shared.lock().slots.get_mut(key) {
            slot.set_singers(key, singers);
        }
    }

    fn manual_dir(&self) -> &Path {
        &self.shared.config.manual_dir
    }

    fn enqueue(&self, key: &SongKey, high: bool) {
        let mut q = self.shared.lock();
        let mut failures = 0;
        match q.slots.get(key) {
            Some(Slot {
                state: LyricsState::Loading,
                ..
            }) => {
                // Queued or in flight; move a queued key to the front of the requests.
                if high {
                    let queued = match q.low.iter().position(|k| k == key) {
                        Some(i) => q.low.remove(i),
                        None => match q.high.iter().position(|k| k == key) {
                            Some(i) if i > 0 => q.high.remove(i),
                            _ => None,
                        },
                    };
                    if let Some(k) = queued {
                        q.high.push_front(k);
                        self.shared.wake.notify_one();
                    }
                }
                return;
            }
            Some(slot) => {
                let retry = slot
                    .retry_at
                    .is_some_and(|at| Instant::now() >= at || (high && slot.retry_on_request));
                if !retry {
                    return;
                }
                failures = slot.failures;
            }
            None => {}
        }
        let generation = q.generation();
        q.slots
            .insert(key.clone(), Slot::loading(generation, failures));
        if high {
            q.high.push_front(key.clone());
        } else {
            q.low.push_back(key.clone());
        }
        self.shared.wake.notify_one();
    }
}

impl Drop for LyricsProvider {
    fn drop(&mut self) {
        self.shared.lock().shutdown = true;
        self.shared.wake.notify_all();
    }
}

fn worker_loop(shared: &Shared, agent: Option<&ureq::Agent>, on_ready: &(dyn Fn() + Send + Sync)) {
    let config = &shared.config;
    loop {
        let (key, high, generation) = {
            let mut q = shared.lock();
            loop {
                if q.shutdown {
                    return;
                }
                let now = Instant::now();
                if let Some((k, high)) = q.pop(now) {
                    match q.slots.get(&k) {
                        Some(s) if matches!(s.state, LyricsState::Loading) => {
                            break (k, high, s.generation);
                        }
                        _ => continue,
                    }
                }
                let next_retry = q.delayed.iter().map(|(at, _)| *at).min();
                q = match next_retry {
                    Some(at) => {
                        let wait = at.saturating_duration_since(now);
                        shared
                            .wake
                            .wait_timeout(q, wait)
                            .unwrap_or_else(|e| e.into_inner())
                            .0
                    }
                    None => shared.wake.wait(q).unwrap_or_else(|e| e.into_inner()),
                };
            }
        };

        let result = sources::lookup(config, &key, agent);
        let is_found = matches!(result, sources::Lookup::Found(_));
        let files = is_found.then(|| shared.lock_singers_files());
        let (adj, singers) = if is_found {
            (
                manual::read_adjustments(&config.manual_dir, &key),
                singers::read(&config.manual_dir, &key).map(Arc::new),
            )
        } else {
            (Adjustments::default(), None)
        };

        let mut q = shared.lock();
        let Some(slot) = q.slots.get_mut(&key).filter(|s| s.generation == generation) else {
            continue;
        };
        let mut retry = None;
        match result {
            sources::Lookup::Found(found) => {
                let raw = Raw {
                    lyrics: Arc::new(found.lyrics),
                    origin: found.origin,
                    text: Arc::from(found.text),
                    singers,
                };
                let (state, info) = raw.present(&key, adj);
                *slot = Slot::loading(generation, 0);
                slot.state = state;
                slot.info = Some(info);
                slot.raw = Some(raw);
            }
            sources::Lookup::NotFound => {
                *slot = Slot::loading(generation, 0);
                slot.state = LyricsState::NotFound;
            }
            sources::Lookup::Failed => {
                if high {
                    slot.failures += 1;
                }
                let backoff = high
                    .then(|| RETRY_BACKOFF.get(slot.failures as usize - 1))
                    .flatten();
                match backoff {
                    Some(delay) => retry = Some(Instant::now() + *delay),
                    None => {
                        slot.state = LyricsState::NotFound;
                        slot.retry_at = Some(Instant::now() + RETRY_AFTER);
                        slot.retry_on_request = !high;
                    }
                }
            }
        }
        if let Some(at) = retry {
            q.delayed.push((at, key));
            // Another worker may be waiting without a deadline.
            shared.wake.notify_all();
            continue;
        }
        drop(q);
        drop(files);
        on_ready();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(ms: u64, text: &str) -> LyricLine {
        LyricLine {
            time: Duration::from_millis(ms),
            text: text.into(),
        }
    }

    #[test]
    fn current_line() {
        let l = Lyrics::Synced(vec![line(1000, "a"), line(2000, "b"), line(3000, "c")]);
        let at = |ms| l.current_line(Duration::from_millis(ms));
        assert_eq!(at(0), None);
        assert_eq!(at(999), None);
        assert_eq!(at(1000), Some(0));
        assert_eq!(at(1500), Some(0));
        assert_eq!(at(2000), Some(1));
        assert_eq!(at(10_000), Some(2));
        assert_eq!(l.len(), 3);
        assert!(!l.is_empty());

        let p = Lyrics::Plain(vec!["x".into()]);
        assert_eq!(p.current_line(Duration::from_secs(5)), None);
        assert!(Lyrics::Synced(vec![]).is_empty());
    }

    #[test]
    fn origin_labels() {
        assert_eq!(Origin::Cache(Provider::Kugou).to_string(), "Cache (KuGou)");
        assert_eq!(Origin::Online(Provider::Lrclib).to_string(), "LRCLIB");
        assert_eq!(Origin::Manual.to_string(), "Manual");
        assert_eq!(Provider::from_tag(" KUGOU "), Some(Provider::Kugou));
        assert_eq!(Provider::from_tag("other"), None);
    }

    fn test_provider(dir: &Path) -> (LyricsProvider, std::sync::mpsc::Receiver<()>) {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let tx = Mutex::new(tx);
        let provider = LyricsProvider::new(
            LyricsConfig {
                music_dir: None,
                local_dir: dir.join("local"),
                manual_dir: dir.join("local/manual"),
                cache_dir: Some(dir.join("cache")),
                online: false,
            },
            Box::new(move || {
                let _ = tx.lock().unwrap().send(());
            }),
        );
        (provider, rx)
    }

    fn key(title: &str) -> SongKey {
        SongKey {
            file: format!("{title}.flac"),
            artist: "Artist".into(),
            title: title.into(),
            album: String::new(),
            duration: Some(Duration::from_secs(20)),
        }
    }

    #[test]
    fn provider_offline_lookup() {
        let dir = sources::tests::temp_dir("provider");
        let local = dir.join("local");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::write(local.join("Artist - Song.lrc"), "[00:01.00]hi").unwrap();

        let (provider, rx) = test_provider(&dir);
        let (hit, miss) = (key("Song"), key("Other"));
        assert!(matches!(provider.get(&hit), LyricsState::Loading));
        provider.prefetch(&miss);
        provider.request(&hit);
        provider.request(&hit);
        for _ in 0..2 {
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        assert!(matches!(provider.get(&hit), LyricsState::Found(l) if l.len() == 1));
        assert!(matches!(provider.get(&miss), LyricsState::NotFound));
        let info = provider.info(&hit).unwrap();
        assert_eq!(info.origin, Origin::Local);
        assert!(info.synced);
        assert_eq!(&*info.text, "[00:01.00]hi");
        assert!(provider.info(&miss).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn first_time(provider: &LyricsProvider, key: &SongKey) -> u64 {
        match provider.get(key) {
            LyricsState::Found(l) => match l.as_ref() {
                Lyrics::Synced(v) => v[0].time.as_millis() as u64,
                Lyrics::Plain(_) => panic!("expected synced"),
            },
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn overrides_and_adjustments() {
        let dir = sources::tests::temp_dir("overrides");
        let local = dir.join("local");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::write(local.join("Artist - Song.lrc"), "[00:01.00]local").unwrap();
        let (provider, rx) = test_provider(&dir);
        let k = key("Song");
        provider.request(&k);
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(first_time(&provider, &k), 1000);

        // An override is shown at once.
        provider
            .save_override(&k, "[length:00:10.00]\n[00:02.00]manual")
            .unwrap();
        assert!(provider.has_override(&k));
        let info = provider.info(&k).unwrap();
        assert_eq!(info.origin, Origin::Manual);
        assert!(info.can_stretch);
        assert_eq!(first_time(&provider, &k), 2000);

        // Adjustments apply to the shown lyrics at once: 2 s stretched 2x, then 500 ms later.
        let adj = Adjustments {
            offset_ms: 500,
            stretch: true,
        };
        provider.set_adjustments(&k, adj).unwrap();
        assert_eq!(first_time(&provider, &k), 4500);
        assert_eq!(provider.adjustments(&k), adj);

        // Deleting the override falls back to the local file, keeping the adjustments.
        provider.delete_override(&k).unwrap();
        assert!(!provider.has_override(&k));
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let info = provider.info(&k).unwrap();
        assert_eq!(info.origin, Origin::Local);
        assert!(!info.can_stretch);
        assert_eq!(first_time(&provider, &k), 1500);

        provider
            .set_adjustments(&k, Adjustments::default())
            .unwrap();
        assert_eq!(first_time(&provider, &k), 1000);
        assert!(provider.save_override(&k, "  ").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    const LRC: &str = "[00:01.00]Paper boats are drifting\n[00:02.00]Lanterns lean and glow\n\
        [00:03.00]Carry me over water\n[00:04.00]Nobody rows anymore";
    const OTHER_LRC: &str = "[00:01.00]Midnight trains keep rolling\n[00:02.00]Buttons made of tin";
    const PASTED: &str = "[Verse: Ana]\nPaper boats are drifting\nLanterns lean and glow\n\
        [Chorus: Bo]\nCarry me over water\nNobody rows anymore";

    /// The performers a song is shown with.
    fn shown(provider: &LyricsProvider, key: &SongKey) -> Option<Vec<String>> {
        let singers = provider.info(key)?.singers.clone()?;
        Some(singers.names().into_iter().map(str::to_owned).collect())
    }

    fn ana_and_bo() -> Option<Vec<String>> {
        Some(vec!["Ana".into(), "Bo".into()])
    }

    /// Looks the song up again and waits for the result.
    fn reload(provider: &LyricsProvider, rx: &std::sync::mpsc::Receiver<()>, key: &SongKey) {
        provider.reload(key);
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn performers_are_kept_with_their_lyrics() {
        let dir = sources::tests::temp_dir("performers");
        let local = dir.join("local");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::write(local.join("Artist - Song.lrc"), LRC).unwrap();
        let (provider, rx) = test_provider(&dir);
        let k = key("Song");
        assert!(matches!(
            provider.save_singers(&k, PASTED),
            Err(SaveError::NoLyrics)
        ));
        reload(&provider, &rx, &k);
        assert_eq!(shown(&provider, &k), None);

        // Saved performers show at once, and a refused text changes nothing.
        let saved = provider.save_singers(&k, PASTED).unwrap();
        assert_eq!(saved.at(2), Some("Bo"));
        assert_eq!(shown(&provider, &k), ana_and_bo());
        assert!(matches!(
            provider.save_singers(&k, "no headings"),
            Err(SaveError::Paste(PasteError::NoHeadings))
        ));
        assert_eq!(shown(&provider, &k), ana_and_bo());

        // They survive timing adjustments, which stay when performers are saved.
        let adj = Adjustments {
            offset_ms: 500,
            stretch: false,
        };
        provider.set_adjustments(&k, adj).unwrap();
        assert_eq!(shown(&provider, &k), ana_and_bo());
        provider.save_singers(&k, PASTED).unwrap();
        assert_eq!(provider.adjustments(&k), adj);
        assert_eq!(first_time(&provider, &k), 1500);

        // Another provider reads them from the folder.
        let (other, other_rx) = test_provider(&dir);
        reload(&other, &other_rx, &k);
        assert_eq!(shown(&other, &k), ana_and_bo());

        // Other lyrics hide them, also after a new lookup; the same words bring them back.
        provider.save_override(&k, OTHER_LRC).unwrap();
        assert_eq!(shown(&provider, &k), None);
        provider
            .set_adjustments(&k, Adjustments::default())
            .unwrap();
        assert_eq!(shown(&provider, &k), None);
        reload(&provider, &rx, &k);
        assert_eq!(shown(&provider, &k), None);
        provider
            .save_override(&k, &LRC.replace("[00:0", "[00:1"))
            .unwrap();
        assert_eq!(shown(&provider, &k), ana_and_bo());
        provider.save_override(&k, OTHER_LRC).unwrap();
        provider.delete_override(&k).unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(shown(&provider, &k), ana_and_bo());

        provider.delete_singers(&k).unwrap();
        assert_eq!(shown(&provider, &k), None);
        assert!(matches!(provider.get(&k), LyricsState::Found(_)));
        reload(&provider, &rx, &k);
        assert_eq!(shown(&provider, &k), None);
        provider.delete_singers(&k).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn performers_need_lyrics_with_times() {
        let dir = sources::tests::temp_dir("performers-none");
        let (provider, rx) = test_provider(&dir);
        let k = key("Song");
        reload(&provider, &rx, &k);
        assert!(matches!(provider.get(&k), LyricsState::NotFound));
        let error = provider.save_singers(&k, PASTED).unwrap_err();
        assert_eq!(error.to_string(), "The song has no lyrics yet");

        provider.save_override(&k, "Paper boats").unwrap();
        let error = provider.save_singers(&k, PASTED).unwrap_err();
        assert_eq!(error.to_string(), "These lyrics have no times");
        assert_eq!(
            singers::read(&dir.join("local/manual"), &k),
            None,
            "nothing is saved"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn performers_that_cannot_be_written_are_not_shown() {
        let dir = sources::tests::temp_dir("performers-io");
        let (provider, _rx) = test_provider(&dir);
        let k = key("Song");
        provider.save_override(&k, LRC).unwrap();
        // A folder where the file belongs.
        let file = dir.join("local/manual/artist - song.performers.json");
        std::fs::create_dir_all(file.join("x")).unwrap();
        assert!(matches!(
            provider.save_singers(&k, PASTED),
            Err(SaveError::Io(_))
        ));
        assert_eq!(shown(&provider, &k), None);
        assert!(provider.delete_singers(&k).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_running_lookup_shows_performers_changed_meanwhile() {
        let dir = sources::tests::temp_dir("performers-lookup");
        let (provider, rx) = test_provider(&dir);
        let k = key("Song");
        provider.save_override(&k, LRC).unwrap();
        provider.save_singers(&k, PASTED).unwrap();

        // The lookup cannot finish while a performers file is being changed.
        let files = provider.shared.lock_singers_files();
        provider.reload(&k);
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        singers::delete(&dir.join("local/manual"), &k).unwrap();
        drop(files);
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(provider.get(&k), LyricsState::Found(_)));
        assert_eq!(shown(&provider, &k), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn performers_and_lyrics_changed_at_the_same_time_stay_together() {
        let dir = sources::tests::temp_dir("performers-race");
        let (provider, _rx) = test_provider(&dir);
        let k = key("Song");
        provider.save_override(&k, LRC).unwrap();
        // Performers of the lyrics a song is shown with, never of others.
        let check = || {
            if let Some(info) = provider.info(&k) {
                if let Some(singers) = &info.singers {
                    assert!(singers.fits(&lrc::parse_lrc(&info.text)));
                }
            }
        };
        const ROUNDS: usize = 150;
        thread::scope(|scope| {
            scope.spawn(|| {
                for i in 0..ROUNDS {
                    let text = if i % 3 == 0 { OTHER_LRC } else { LRC };
                    provider.save_override(&k, text).unwrap();
                    check();
                    provider.reload(&k);
                    check();
                }
            });
            scope.spawn(|| {
                for i in 0..ROUNDS {
                    match provider.save_singers(&k, PASTED) {
                        Ok(_)
                        | Err(SaveError::NoLyrics)
                        | Err(SaveError::Paste(PasteError::OtherSong)) => {}
                        Err(e) => panic!("{e}"),
                    }
                    check();
                    if i % 2 == 0 {
                        provider.delete_singers(&k).unwrap();
                        check();
                    }
                }
            });
        });

        // The song is shown with what the folder holds in the end.
        let deadline = Instant::now() + Duration::from_secs(5);
        while matches!(provider.get(&k), LyricsState::Loading) {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(5));
        }
        let info = provider.info(&k).unwrap();
        let saved = singers::read(&dir.join("local/manual"), &k)
            .filter(|s| s.fits(&lrc::parse_lrc(&info.text)));
        assert_eq!(info.singers.as_deref(), saved.as_ref());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn requests_are_served_most_recent_first() {
        let mut q = Queue::default();
        q.high.push_front(key("a"));
        q.high.push_front(key("b"));
        q.low.push_back(key("c"));
        let now = Instant::now();
        q.delayed
            .push((now + Duration::from_secs(60), key("later")));
        q.delayed.push((now, key("due")));
        let order: Vec<(String, bool)> = std::iter::from_fn(|| q.pop(now))
            .map(|(k, high)| (k.title, high))
            .collect();
        let expected = [("b", true), ("a", true), ("due", true), ("c", false)];
        assert_eq!(order, expected.map(|(t, h)| (t.to_owned(), h)).to_vec());
        assert_eq!(q.delayed.len(), 1);
    }

    #[test]
    fn legacy_cache_is_copied_when_new_dir_is_missing() {
        let root = std::env::temp_dir().join(format!("encore-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (old, new) = (root.join("old"), root.join("new"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("a.json"), "one").unwrap();

        migrate_legacy_cache(&old, &new);
        assert_eq!(std::fs::read_to_string(new.join("a.json")).unwrap(), "one");
        assert!(old.join("a.json").exists());

        // An existing new folder is never touched.
        std::fs::write(old.join("b.json"), "two").unwrap();
        migrate_legacy_cache(&old, &new);
        assert!(!new.join("b.json").exists());

        // A missing old folder creates nothing.
        let none = root.join("none");
        migrate_legacy_cache(&root.join("absent"), &none);
        assert!(!none.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
