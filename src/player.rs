mod mpris;

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use encore::lyrics::SongKey;
use log::{debug, info, warn};
use mpd::error::Error as MpdError;
use mpd::song::{Id, Song};
use mpd::status::State;
use mpd::Client;

use crate::config::{Config, Source};
use mpris::Mpris;

pub use mpris::file_url_path;

const POLL_INTERVAL: Duration = Duration::from_millis(250);
const RECONNECT_INTERVAL: Duration = Duration::from_secs(2);
/// Delay between MPD connection attempts in auto mode, which polls MPRIS players meanwhile.
const AUTO_RECONNECT_INTERVAL: Duration = Duration::from_secs(5);
const IO_TIMEOUT: Duration = Duration::from_secs(5);

/// How many songs of the queue are known on each side of the current one.
pub const NEIGHBOURS: usize = 2;
/// How many of the songs that played last are watched for leaving MPD's queue.
const WATCHED: usize = 4;

/// Where a song is played from, which decides where its cover and local files are found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Origin {
    /// `file` is relative to MPD's music directory, and MPD serves the cover.
    #[default]
    Mpd,
    /// An MPRIS player. `file` is the track's `file://` URL for a local file, otherwise a string
    /// unique to the track; the cover comes from the player's `mpris:artUrl`.
    Mpris { art_url: Option<String> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SongInfo {
    pub id: u32,
    pub file: String,
    /// Falls back to the file stem when the song has no title tag.
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: Option<Duration>,
    pub origin: Origin,
}

impl SongInfo {
    fn from_song(song: Song, fallback_id: u32) -> Self {
        let title = song.title.clone().unwrap_or_else(|| {
            Path::new(&song.file)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| song.file.clone())
        });
        let album = song
            .tags
            .iter()
            .find(|(k, _)| k == "Album")
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        Self {
            id: song.place.map_or(fallback_id, |p| p.id.0),
            title,
            artist: song.artist.unwrap_or_default(),
            album,
            duration: song.duration,
            file: song.file,
            origin: Origin::Mpd,
        }
    }

    /// The song's audio file on disk: under `music_dir` for MPD, the `file://` URL's path for an
    /// MPRIS player.
    pub fn local_path(&self, music_dir: Option<&Path>) -> Option<PathBuf> {
        match self.origin {
            Origin::Mpd => music_dir.map(|dir| dir.join(&self.file)),
            Origin::Mpris { .. } => file_url_path(&self.file),
        }
    }

    /// Key identifying this song to the lyrics provider.
    pub fn lyrics_key(&self) -> SongKey {
        let file = match self.origin {
            Origin::Mpd => self.file.clone(),
            // An absolute path makes the lookup search next to a local file.
            Origin::Mpris { .. } => file_url_path(&self.file)
                .map_or_else(|| self.file.clone(), |p| p.to_string_lossy().into_owned()),
        };
        SongKey {
            file,
            artist: self.artist.clone(),
            title: self.title.clone(),
            album: self.album.clone(),
            duration: self.duration,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayState {
    Playing,
    Paused,
    Stopped,
}

/// The songs around the current one in the player's queue, as far as the player tells them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Neighbours {
    /// The songs before the current one, nearest first, or `None` where the queue does not tell
    /// what played before: with shuffle, with songs removed after playing, and without a queue.
    pub before: Option<Vec<SongInfo>>,
    /// The songs that come next, nearest first. With shuffle only the first of them is known.
    pub after: Vec<SongInfo>,
    /// Ids of the songs that played last and are still in the queue, kept where `before` is `None`.
    pub played: Vec<u32>,
}

#[derive(Clone, Debug)]
pub struct PlayerState {
    pub connected: bool,
    pub current: Option<SongInfo>,
    pub next: Option<SongInfo>,
    pub neighbours: Arc<Neighbours>,
    pub state: PlayState,
    pub queue_len: u32,
    pub random: bool,
    pub repeat: bool,
    /// The player's volume in percent, or `None` when it has none that can be set.
    pub volume: Option<u8>,
    /// The player followed, such as `MPD` or `MPRIS: spotify`; `None` while there is none.
    pub source: Option<String>,
    /// Only MPD is followed, which changes the text shown while waiting for it.
    mpd_only: bool,
    elapsed_at_poll: Duration,
    /// When `elapsed_at_poll` was read; `None` freezes the elapsed time.
    polled_at: Option<Instant>,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            connected: false,
            current: None,
            next: None,
            neighbours: Arc::default(),
            state: PlayState::Stopped,
            queue_len: 0,
            random: false,
            repeat: false,
            volume: None,
            source: None,
            mpd_only: false,
            elapsed_at_poll: Duration::ZERO,
            polled_at: Some(Instant::now()),
        }
    }
}

impl PlayerState {
    /// A connected state showing `song` at exactly `elapsed`, which never advances on its own.
    pub fn snapshot(song: SongInfo, elapsed: Duration, state: PlayState) -> Self {
        Self {
            connected: true,
            current: Some(song),
            state,
            elapsed_at_poll: elapsed,
            polled_at: None,
            ..Self::default()
        }
    }

    /// Text shown while no player is connected.
    pub fn waiting_text(&self) -> &'static str {
        if self.mpd_only {
            "Connecting to MPD…"
        } else {
            "Waiting for a player…"
        }
    }

    /// Elapsed time of the current song, interpolated since the last poll while playing.
    pub fn elapsed(&self) -> Duration {
        let elapsed = match self.state {
            PlayState::Playing => {
                self.elapsed_at_poll + self.polled_at.map_or(Duration::ZERO, |t| t.elapsed())
            }
            _ => self.elapsed_at_poll,
        };
        match self.duration() {
            Some(d) => elapsed.min(d),
            None => elapsed,
        }
    }

    /// Fraction of the current song played, in `0.0..=1.0`.
    pub fn progress(&self) -> f32 {
        match self.duration() {
            Some(d) if !d.is_zero() => {
                (self.elapsed().as_secs_f32() / d.as_secs_f32()).clamp(0.0, 1.0)
            }
            _ => 0.0,
        }
    }

    fn duration(&self) -> Option<Duration> {
        self.current.as_ref().and_then(|s| s.duration)
    }

    /// The fields whose change warrants an immediate repaint.
    fn change_key(&self) -> impl PartialEq + use<'_> {
        (
            self.connected,
            self.source.as_deref(),
            self.current.as_ref().map(|s| (s.id, &s.origin)),
            self.next.as_ref().map(|s| s.id),
            &self.neighbours,
            self.state,
            self.queue_len,
            self.random,
            self.repeat,
            self.volume,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    TogglePause,
    Next,
    Previous,
    SeekTo(Duration),
    ToggleRandom,
    ToggleRepeat,
}

/// What the player's thread is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Request {
    Playback(Command),
    /// Sets the volume in percent, up to 100.
    Volume(u8),
    /// Plays the song of the queue that has this id.
    Song(u32),
}

/// The next of the requests in `queue`. A volume right before another is left out, as it would
/// only hold up the one that is wanted by now.
fn next_request(queue: &mut VecDeque<Request>) -> Option<Request> {
    loop {
        let request = queue.pop_front()?;
        let passed = matches!(request, Request::Volume(_))
            && matches!(queue.front(), Some(Request::Volume(_)));
        if !passed {
            return Some(request);
        }
    }
}

/// Polls MPD or an MPRIS player, as the config's source picks, on a background thread and
/// applies playback commands there.
pub struct Player {
    state: Arc<Mutex<PlayerState>>,
    tx: mpsc::Sender<Request>,
}

impl Player {
    pub fn spawn(cfg: &Config, on_change: Box<dyn Fn() + Send + Sync>) -> Self {
        let idle = PlayerState {
            mpd_only: cfg.source == Source::Mpd,
            ..PlayerState::default()
        };
        let state = Arc::new(Mutex::new(idle.clone()));
        let (tx, rx) = mpsc::channel();
        let now = Instant::now();
        let worker = Worker {
            source: cfg.source,
            addr: format!("{}:{}", cfg.mpd_host, cfg.mpd_port),
            password: cfg.mpd_password.clone(),
            mpris_pin: cfg.mpris_player.clone(),
            idle,
            state: Arc::clone(&state),
            on_change,
            client: None,
            mpd_retry_at: now,
            mpd_failures: 0,
            mpris: None,
            mpris_retry_at: now,
            mpris_failures: 0,
        };
        let spawned = thread::Builder::new()
            .name("player-poll".into())
            .spawn(move || worker.run(rx));
        if let Err(e) = spawned {
            warn!("failed to start player thread: {e}");
        }
        Self { state, tx }
    }

    pub fn state(&self) -> PlayerState {
        lock(&self.state).clone()
    }

    pub fn send(&self, cmd: Command) {
        self.request(Request::Playback(cmd));
    }

    /// Sets the volume in percent, up to 100.
    pub fn set_volume(&self, percent: u8) {
        self.request(Request::Volume(percent));
    }

    /// Plays the song of the queue that has this id.
    pub fn play_song(&self, id: u32) {
        self.request(Request::Song(id));
    }

    fn request(&self, request: Request) {
        if self.tx.send(request).is_err() {
            warn!("player thread is gone, dropping {request:?}");
        }
    }
}

fn lock(state: &Mutex<PlayerState>) -> MutexGuard<'_, PlayerState> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

struct Worker {
    source: Source,
    addr: String,
    password: Option<String>,
    mpris_pin: Option<String>,
    /// State published while no player is connected.
    idle: PlayerState,
    state: Arc<Mutex<PlayerState>>,
    on_change: Box<dyn Fn() + Send + Sync>,
    client: Option<Mpd>,
    mpd_retry_at: Instant,
    /// Connection attempts that failed in a row; only the first is logged as a warning in auto
    /// mode, where MPD may simply not be running.
    mpd_failures: u32,
    mpris: Option<Mpris>,
    mpris_retry_at: Instant,
    mpris_failures: u32,
}

impl Worker {
    fn run(mut self, rx: mpsc::Receiver<Request>) {
        loop {
            self.poll();

            // Requests made while no player is connected are dropped.
            match rx.recv_timeout(POLL_INTERVAL) {
                Ok(request) => {
                    let mut queue = VecDeque::from([request]);
                    queue.extend(rx.try_iter());
                    while let Some(request) = next_request(&mut queue) {
                        self.apply(request);
                        queue.extend(rx.try_iter());
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Publishes the state of MPD or the followed MPRIS player. Auto mode follows MPD whenever
    /// it is reachable and an MPRIS player otherwise.
    fn poll(&mut self) {
        let state = match self.source {
            Source::Mpd => self.poll_mpd(),
            Source::Mpris => self.poll_mpris(),
            Source::Auto => match self.poll_mpd() {
                Some(state) => Some(state),
                None => self.poll_mpris(),
            },
        };
        self.publish(state.unwrap_or_else(|| self.idle.clone()));
    }

    /// MPD's state, connecting first when a connection attempt is due; `None` while MPD is
    /// unreachable.
    fn poll_mpd(&mut self) -> Option<PlayerState> {
        if self.client.is_none() {
            if Instant::now() < self.mpd_retry_at {
                return None;
            }
            match self.connect() {
                Ok(client) => {
                    info!("connected to MPD at {}", self.addr);
                    self.client = Some(client);
                    self.mpd_failures = 0;
                }
                Err(e) => {
                    let (interval, quiet) = match self.source {
                        Source::Auto => (AUTO_RECONNECT_INTERVAL, self.mpd_failures > 0),
                        _ => (RECONNECT_INTERVAL, false),
                    };
                    self.mpd_retry_at = Instant::now() + interval;
                    self.mpd_failures = self.mpd_failures.saturating_add(1);
                    if quiet {
                        debug!("MPD connection to {} failed: {e}", self.addr);
                    } else {
                        warn!("MPD connection to {} failed: {e}", self.addr);
                    }
                    return None;
                }
            }
        }
        let client = self.client.as_mut()?;
        match client.state() {
            Ok(state) => Some(state),
            Err(e) => {
                self.disconnect(&e);
                None
            }
        }
    }

    /// The followed MPRIS player's state, connecting to the session bus first when needed;
    /// `None` without a player.
    fn poll_mpris(&mut self) -> Option<PlayerState> {
        if self.mpris.is_none() {
            if Instant::now() < self.mpris_retry_at {
                return None;
            }
            match Mpris::connect(self.mpris_pin.as_deref()) {
                Ok(mpris) => {
                    debug!("connected to the D-Bus session bus");
                    self.mpris = Some(mpris);
                    self.mpris_failures = 0;
                }
                Err(e) => {
                    self.mpris_retry_at = Instant::now() + RECONNECT_INTERVAL;
                    if self.mpris_failures == 0 {
                        warn!("D-Bus session bus connection for MPRIS failed: {e}");
                    } else {
                        debug!("D-Bus session bus connection for MPRIS failed: {e}");
                    }
                    self.mpris_failures = self.mpris_failures.saturating_add(1);
                    return None;
                }
            }
        }
        match self.mpris.as_mut()?.poll() {
            Ok(state) => state,
            Err(e) => {
                warn!("MPRIS error, reconnecting: {e}");
                self.mpris = None;
                None
            }
        }
    }

    fn connect(&self) -> Result<Mpd, MpdError> {
        // Try every resolved address: `localhost` often resolves to ::1 first while MPD listens on IPv4 only.
        let mut last_err = std::io::Error::new(std::io::ErrorKind::NotFound, "no address resolved");
        let mut stream = None;
        for addr in self.addr.to_socket_addrs()? {
            match TcpStream::connect_timeout(&addr, RECONNECT_INTERVAL) {
                Ok(s) => {
                    stream = Some(s);
                    break;
                }
                Err(e) => last_err = e,
            }
        }
        let stream = stream.ok_or(last_err)?;
        stream.set_read_timeout(Some(IO_TIMEOUT))?;
        stream.set_write_timeout(Some(IO_TIMEOUT))?;
        let mut mpd = Mpd::new(stream)?;
        if let Some(pass) = &self.password {
            mpd.client.login(pass)?;
        }
        Ok(mpd)
    }

    /// Sends `request` to the player followed: MPD while connected, else the MPRIS player.
    fn apply(&mut self, request: Request) {
        let current = lock(&self.state).clone();
        if let Some(client) = self.client.as_mut() {
            if let Err(e) = client.apply(request, &current) {
                self.disconnect(&e);
            }
        } else if let Some(mpris) = &mut self.mpris {
            let result = match request {
                Request::Playback(cmd) => mpris.apply(cmd, &current),
                Request::Volume(percent) => mpris.set_volume(percent),
                // These players have no queue to pick from.
                Request::Song(_) => Ok(()),
            };
            if let Err(e) = result {
                warn!("MPRIS player rejected {request:?}: {e}");
            }
        } else {
            return;
        }
        self.poll();
        // A seek changes elapsed time without touching the change key.
        (self.on_change)();
    }

    fn disconnect(&mut self, err: &MpdError) {
        warn!("MPD error, reconnecting: {err}");
        self.client = None;
        self.mpd_retry_at = Instant::now();
        self.mpd_failures = 0;
    }

    fn publish(&self, new: PlayerState) {
        let changed = {
            let mut cur = lock(&self.state);
            if new.source != cur.source {
                if let Some(source) = &new.source {
                    info!("following {source}");
                }
            }
            let changed = cur.change_key() != new.change_key();
            *cur = new;
            changed
        };
        if changed {
            (self.on_change)();
        }
    }
}

/// The start of the line in which MPD tells its volume. It leaves the line out, or gives -1, while
/// no output has a mixer.
const VOLUME_LINE: &[u8] = b"volume: ";

/// Passes on what MPD says and notes whether a volume is part of it: the client reads a missing
/// one as 0, which is also what a muted player has.
struct Tap<S> {
    stream: S,
    /// How much of [`VOLUME_LINE`] the current line has matched, or `None` once it differs.
    matched: Option<usize>,
    volume_told: Arc<AtomicBool>,
}

impl<S: Read> Read for Tap<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.stream.read(buf)?;
        for &byte in &buf[..n] {
            self.matched = match self.matched {
                _ if byte == b'\n' => Some(0),
                Some(at) if VOLUME_LINE.get(at) == Some(&byte) => Some(at + 1),
                _ => None,
            };
            if self.matched == Some(VOLUME_LINE.len()) {
                self.volume_told.store(true, Ordering::Relaxed);
            }
        }
        Ok(n)
    }
}

impl<S: Write> Write for Tap<S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// The order in which MPD plays its queue, and where it is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Order {
    /// Grows with every change of the queue.
    version: u32,
    len: u32,
    /// Place and id of the current song.
    pos: u32,
    id: u32,
    random: bool,
    repeat: bool,
    /// Songs leave the queue once they have played.
    consume: bool,
    /// Id of the song that comes next.
    next: Option<u32>,
}

impl Order {
    /// The places before and after the current song that belong beside it, nearest first and each
    /// only once. With repeat the queue goes on at its other end, and the nearer of two songs
    /// comes first, the next one before the previous one.
    fn beside(&self) -> [Vec<u32>; 2] {
        let len = i64::from(self.len);
        let place = |steps: i64| {
            let to = i64::from(self.pos) + steps;
            let to = if self.repeat && len > 0 {
                to.rem_euclid(len)
            } else {
                to
            };
            (0..len).contains(&to).then_some(to as u32)
        };
        let [mut before, mut after] = [vec![], vec![]];
        for steps in 1..=NEIGHBOURS as i64 {
            for (side, steps) in [(1, steps), (0, -steps)] {
                // Songs behind this one are gone, or were passed over and did not play.
                if side == 0 && self.consume {
                    continue;
                }
                let known = |to: &u32| *to == self.pos || before.contains(to) || after.contains(to);
                if let Some(to) = place(steps).filter(|to| !known(to)) {
                    [&mut before, &mut after][side].push(to);
                }
            }
        }
        [before, after]
    }
}

/// The ranges, each from its first place to the one after its last, that hold the places `wanted`:
/// one where they are close together around `pos`, or two where they are at both ends of a queue.
fn ranges(mut wanted: Vec<u32>, pos: u32) -> Vec<(u32, u32)> {
    wanted.push(pos);
    wanted.sort_unstable();
    let mut ranges: Vec<(u32, u32)> = vec![];
    for place in wanted {
        match ranges.last_mut() {
            // Reading a song more is quicker than asking again.
            Some((_, end)) if place <= *end + 1 => *end = place + 1,
            _ => ranges.push((place, place + 1)),
        }
    }
    // The current song is known.
    ranges.retain(|range| *range != (pos, pos + 1));
    ranges
}

/// A connection to MPD.
struct Mpd<S: Read + Write = TcpStream> {
    client: Client<Tap<S>>,
    /// A volume was part of what MPD said since this was last reset.
    volume_told: Arc<AtomicBool>,
    /// The songs around the current one, with the order that they were read in.
    neighbours: Option<(Order, Arc<Neighbours>)>,
    /// Ids of the songs that played last, latest first, which were in the queue at the version
    /// with it.
    played: VecDeque<u32>,
    played_at: u32,
}

impl<S: Read + Write> Mpd<S> {
    fn new(stream: S) -> Result<Self, MpdError> {
        let volume_told = Arc::new(AtomicBool::new(false));
        let tap = Tap {
            stream,
            matched: Some(0),
            volume_told: Arc::clone(&volume_told),
        };
        Ok(Self {
            client: Client::new(tap)?,
            volume_told,
            neighbours: None,
            played: VecDeque::new(),
            played_at: 0,
        })
    }

    /// The songs around the current one, of which `next` comes next. MPD is asked only when
    /// `order` is not the one that they were last read in.
    fn neighbours(
        &mut self,
        order: Order,
        next: Option<&SongInfo>,
    ) -> Result<Arc<Neighbours>, MpdError> {
        let last = self.neighbours.as_ref();
        if let Some((_, known)) = last.filter(|(read, _)| *read == order) {
            return Ok(Arc::clone(known));
        }
        let left = last.map(|(read, _)| *read).filter(|r| r.id != order.id);
        if let Some(left) = left {
            self.played.retain(|id| *id != left.id);
            self.played.push_front(left.id);
            self.played.truncate(WATCHED);
            // It was in the queue then.
            if self.played.len() == 1 {
                self.played_at = left.version;
            }
        }
        let read = match self.read_neighbours(order, next) {
            // The queue has changed since the status was read, which the next one tells.
            Err(MpdError::Server(e)) => {
                debug!("MPD did not list the songs around the current one: {e}");
                return Ok(Arc::default());
            }
            read => Arc::new(read?),
        };
        self.neighbours = Some((order, Arc::clone(&read)));
        Ok(read)
    }

    fn read_neighbours(
        &mut self,
        order: Order,
        next: Option<&SongInfo>,
    ) -> Result<Neighbours, MpdError> {
        let mut read = Neighbours::default();
        if order.random {
            read.after = next
                .filter(|song| song.id != order.id)
                .cloned()
                .into_iter()
                .collect();
        } else {
            let [before, after] = order.beside();
            let mut songs = vec![];
            for (start, end) in ranges([&before[..], &after[..]].concat(), order.pos) {
                songs.extend(self.client.songs(start..end)?);
            }
            let at = |place: &u32| -> Option<SongInfo> {
                let is_there = |song: &&Song| song.place.is_some_and(|p| p.pos == *place);
                let song = songs.iter().find(is_there)?.clone();
                Some(SongInfo::from_song(song, 0))
            };
            read.after = after.iter().filter_map(at).collect();
            read.before = (!order.consume).then(|| before.iter().filter_map(at).collect());
        }
        if read.before.is_none() {
            if order.version != self.played_at {
                self.forget_removed()?;
                self.played_at = order.version;
            }
            read.played = self.played.iter().copied().collect();
        }
        Ok(read)
    }

    /// Drops the songs from `played` that are no longer in the queue.
    fn forget_removed(&mut self) -> Result<(), MpdError> {
        for id in std::mem::take(&mut self.played) {
            match self.client.playlistid(Id(id)) {
                Ok(Some(_)) => self.played.push_back(id),
                Ok(None) | Err(MpdError::Server(_)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Has MPD do what `request` says; `current` is its last polled state.
    fn apply(&mut self, request: Request, current: &PlayerState) -> Result<(), MpdError> {
        let client = &mut self.client;
        match request {
            Request::Playback(cmd) => match cmd {
                Command::TogglePause => client.toggle_pause(),
                Command::Next => client.next(),
                Command::Previous => client.prev(),
                Command::SeekTo(pos) => client.rewind(pos),
                Command::ToggleRandom => client.random(!current.random),
                Command::ToggleRepeat => client.repeat(!current.repeat),
            },
            Request::Volume(percent) => match client.volume(percent.min(100) as i8) {
                // An output can turn a volume down, which says nothing about the connection.
                Err(MpdError::Server(e)) => {
                    warn!("MPD did not set the volume: {e}");
                    Ok(())
                }
                result => result,
            },
            Request::Song(id) => match client.switch(Id(id)) {
                // The song can have left the queue in the meantime.
                Err(MpdError::Server(e)) => {
                    warn!("MPD did not play the song: {e}");
                    Ok(())
                }
                result => result,
            },
        }
    }

    /// The state that MPD reports.
    fn state(&mut self) -> Result<PlayerState, MpdError> {
        self.volume_told.store(false, Ordering::Relaxed);
        let client = &mut self.client;
        let status = client.status()?;
        let polled_at = Instant::now();
        let told = self.volume_told.load(Ordering::Relaxed);
        let volume = u8::try_from(status.volume).ok().filter(|_| told);

        let mut current = match status.song {
            Some(place) => client
                .playlistid(place.id)?
                .map(|s| SongInfo::from_song(s, place.id.0)),
            None => None,
        };
        // The status duration has sub-second precision; the song tag only whole seconds.
        if let Some(song) = current.as_mut() {
            song.duration = status
                .duration
                .or(status.time.map(|t| t.1))
                .or(song.duration);
        }
        let next = match status.nextsong {
            Some(place) => client
                .playlistid(place.id)?
                .map(|s| SongInfo::from_song(s, place.id.0)),
            None => None,
        };

        let order = status.song.map(|place| Order {
            version: status.queue_version,
            len: status.queue_len,
            pos: place.pos,
            id: place.id.0,
            random: status.random,
            repeat: status.repeat,
            consume: status.consume,
            next: status.nextsong.map(|place| place.id.0),
        });
        let neighbours = match order {
            Some(order) => self.neighbours(order, next.as_ref())?,
            None => Arc::default(),
        };

        Ok(PlayerState {
            connected: true,
            current,
            next,
            neighbours,
            state: match status.state {
                State::Play => PlayState::Playing,
                State::Pause => PlayState::Paused,
                State::Stop => PlayState::Stopped,
            },
            queue_len: status.queue_len,
            random: status.random,
            repeat: status.repeat,
            volume: volume.map(|percent| percent.min(100)),
            elapsed_at_poll: status
                .elapsed
                .or(status.time.map(|t| t.0))
                .unwrap_or_default(),
            source: Some("MPD".to_owned()),
            mpd_only: false,
            polled_at: Some(polled_at),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(duration: u64) -> SongInfo {
        SongInfo {
            id: 1,
            file: "a/b.flac".into(),
            title: "b".into(),
            artist: String::new(),
            album: String::new(),
            duration: Some(Duration::from_secs(duration)),
            origin: Origin::Mpd,
        }
    }

    #[test]
    fn lyrics_key_copies_tags() {
        let mut info = song(215);
        info.artist = "Artist".into();
        info.album = "Album".into();
        let key = info.lyrics_key();
        assert_eq!(key.file, "a/b.flac");
        assert_eq!(key.title, "b");
        assert_eq!(key.artist, "Artist");
        assert_eq!(key.album, "Album");
        assert_eq!(key.duration, Some(Duration::from_secs(215)));
        info.duration = None;
        assert_eq!(info.lyrics_key().duration, None);
    }

    #[test]
    fn paused_progress_is_static() {
        let state = PlayerState {
            connected: true,
            current: Some(song(100)),
            state: PlayState::Paused,
            elapsed_at_poll: Duration::from_secs(25),
            polled_at: Some(Instant::now() - Duration::from_secs(10)),
            ..PlayerState::default()
        };
        assert_eq!(state.elapsed(), Duration::from_secs(25));
        assert!((state.progress() - 0.25).abs() < 1e-6);
    }

    #[test]
    fn playing_interpolates_and_clamps() {
        let mut state = PlayerState {
            connected: true,
            current: Some(song(100)),
            state: PlayState::Playing,
            elapsed_at_poll: Duration::from_secs(25),
            polled_at: Some(Instant::now() - Duration::from_secs(10)),
            ..PlayerState::default()
        };
        assert!(state.elapsed() >= Duration::from_secs(35));
        state.elapsed_at_poll = Duration::from_secs(99);
        assert_eq!(state.elapsed(), Duration::from_secs(100));
        assert_eq!(state.progress(), 1.0);
    }

    #[test]
    fn snapshot_is_frozen() {
        let state =
            PlayerState::snapshot(song(100), Duration::from_millis(42_500), PlayState::Playing);
        assert!(state.connected);
        assert!(state.next.is_none());
        assert_eq!(state.queue_len, 0);
        thread::sleep(Duration::from_millis(20));
        assert_eq!(state.elapsed(), Duration::from_millis(42_500));
        assert!((state.progress() - 0.425).abs() < 1e-6);
        let past_end =
            PlayerState::snapshot(song(100), Duration::from_secs(120), PlayState::Paused);
        assert_eq!(past_end.elapsed(), Duration::from_secs(100));
    }

    #[test]
    fn no_song_has_zero_progress() {
        assert_eq!(PlayerState::default().progress(), 0.0);
    }

    #[test]
    fn title_falls_back_to_file_stem() {
        let song = Song {
            file: "Artist/Album/01 Track.flac".into(),
            ..Song::default()
        };
        let info = SongInfo::from_song(song, 7);
        assert_eq!(info.title, "01 Track");
        assert_eq!(info.id, 7);
    }

    /// Stands in for MPD: gives its replies one after the other and keeps what is sent.
    struct Script {
        replies: VecDeque<VecDeque<u8>>,
        sent: Arc<Mutex<Vec<u8>>>,
        /// How many bytes come at once.
        chunk: usize,
    }

    impl Read for Script {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            while self.replies.front().is_some_and(VecDeque::is_empty) {
                self.replies.pop_front();
            }
            // Never more than one reply, as MPD waits for the next command.
            let n = buf.len().min(self.chunk);
            let reply = self.replies.front_mut();
            reply.map_or(Ok(0), |reply| reply.read(&mut buf[..n]))
        }
    }

    impl Write for Script {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.sent.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// MPD with these `replies`, and what it is sent.
    fn mpd(replies: &[&str], chunk: usize) -> (Mpd<Script>, Arc<Mutex<Vec<u8>>>) {
        let sent = Arc::new(Mutex::new(vec![]));
        let script = Script {
            replies: ["OK MPD 0.23.5\n"]
                .iter()
                .chain(replies)
                .map(|reply| reply.bytes().collect())
                .collect(),
            sent: Arc::clone(&sent),
            chunk,
        };
        (Mpd::new(script).unwrap(), sent)
    }

    #[test]
    fn mpd_tells_its_volume_or_that_it_has_none() {
        let status = |volume: &str| format!("{volume}repeat: 1\nrandom: 0\nstate: stop\nOK\n");
        for chunk in [1, 5, 4096] {
            for (line, volume) in [
                ("volume: 0\n", Some(0)),
                ("volume: 43\n", Some(43)),
                ("volume: 100\n", Some(100)),
                ("volume: -1\n", None),
                ("", None),
                // The words elsewhere in a line are no volume.
                ("error: volume: 5\n", None),
            ] {
                let (mut mpd, _) = mpd(&[&status(line)], chunk);
                let state = mpd.state().unwrap();
                assert_eq!(state.volume, volume, "{line:?} {chunk}");
                assert!(state.repeat && !state.random);
            }
            // It goes when the mixer does.
            let both = [status("volume: 43\n"), status("")];
            let (mut mpd, _) = mpd(&[&both[0], &both[1]], chunk);
            assert_eq!(mpd.state().unwrap().volume, Some(43));
            assert_eq!(mpd.state().unwrap().volume, None);
        }
    }

    #[test]
    fn mpd_is_sent_the_volume() {
        for (volume, line) in [(0, "0"), (43, "43"), (100, "100"), (255, "100")] {
            let (mut mpd, sent) = mpd(&["OK\n"], 4096);
            let state = PlayerState::default();
            mpd.apply(Request::Volume(volume), &state).unwrap();
            let sent = String::from_utf8(sent.lock().unwrap().clone()).unwrap();
            assert_eq!(sent.replace('"', "").trim(), format!("setvol {line}"));
        }
    }

    #[test]
    fn a_volume_that_mpd_turns_down_keeps_the_connection() {
        let state = PlayerState::default();
        let refused = "ACK [52@0] {setvol} problems setting volume\n";
        let (mut turned_down, _) = mpd(&[refused], 4096);
        assert!(turned_down.apply(Request::Volume(40), &state).is_ok());
        // One that has gone does not.
        let (mut gone, _) = mpd(&[], 4096);
        assert!(gone.apply(Request::Volume(40), &state).is_err());
    }

    #[test]
    fn a_slow_player_is_sent_only_the_last_of_several_volumes() {
        use Request::{Playback, Volume};
        let next = Playback(Command::Next);
        let asked = [
            Volume(10),
            Volume(20),
            next,
            next,
            Volume(30),
            Volume(40),
            Volume(50),
        ];
        let mut queue = VecDeque::from(asked);
        let sent: Vec<Request> = std::iter::from_fn(|| next_request(&mut queue)).collect();
        // Commands are all kept, and in their order.
        assert_eq!(sent, [Volume(20), next, next, Volume(50)]);
    }

    #[test]
    fn a_change_of_the_volume_is_shown_at_once() {
        let state = PlayerState::snapshot(song(100), Duration::ZERO, PlayState::Paused);
        let mut louder = state.clone();
        assert!(state.change_key() == louder.change_key());
        louder.volume = Some(40);
        assert!(state.change_key() != louder.change_key());
    }

    /// The second song of a queue of five.
    const ORDER: Order = Order {
        version: 7,
        len: 5,
        pos: 1,
        id: 11,
        random: false,
        repeat: false,
        consume: false,
        next: Some(12),
    };

    #[test]
    fn the_songs_beside_the_current_one_are_those_around_it_in_the_queue() {
        let beside = |pos, len, repeat, consume| {
            Order {
                pos,
                len,
                repeat,
                consume,
                ..ORDER
            }
            .beside()
        };
        for (pos, len, repeat, consume, before, after) in [
            // The first, a middle and the last song.
            (0, 5, false, false, vec![], vec![1, 2]),
            (2, 5, false, false, vec![1, 0], vec![3, 4]),
            (4, 5, false, false, vec![3, 2], vec![]),
            (3, 5, false, false, vec![2, 1], vec![4]),
            // With repeat the ends of the queue meet.
            (0, 9, true, false, vec![8, 7], vec![1, 2]),
            (8, 9, true, false, vec![7, 6], vec![0, 1]),
            // In a short queue the next songs come first.
            (0, 1, true, false, vec![], vec![]),
            (0, 1, false, false, vec![], vec![]),
            (1, 2, true, false, vec![], vec![0]),
            (1, 2, false, false, vec![0], vec![]),
            (1, 3, true, false, vec![0], vec![2]),
            (1, 4, true, false, vec![0], vec![2, 3]),
            // What is before one that leaves the queue did not play.
            (2, 5, false, true, vec![], vec![3, 4]),
            (4, 5, true, true, vec![], vec![0, 1]),
        ] {
            let expected = [before, after];
            assert_eq!(beside(pos, len, repeat, consume), expected, "{pos} {len}");
        }
        for len in 0..8 {
            for pos in 0..len {
                for mode in 0..4 {
                    let mut places = beside(pos, len, mode & 1 > 0, mode & 2 > 0).concat();
                    places.push(pos);
                    let count = places.len();
                    places.sort_unstable();
                    places.dedup();
                    assert_eq!(places.len(), count, "{pos} {len} {mode}");
                    assert!(places.iter().all(|place| *place < len));
                }
            }
        }
    }

    #[test]
    fn the_places_are_read_in_as_few_ranges_as_possible() {
        assert_eq!(ranges(vec![1, 0, 3, 4], 2), [(0, 5)]);
        assert_eq!(ranges(vec![1, 2], 0), [(0, 3)]);
        assert_eq!(ranges(vec![1, 2, 8, 7], 0), [(0, 3), (7, 9)]);
        assert_eq!(ranges(vec![0, 1], 9), [(0, 2)]);
        assert_eq!(ranges(vec![], 0), []);
    }

    /// What MPD answers about its status, with the song at `pos` of a queue of `len`, whose ids
    /// count on from 10.
    fn status(version: u32, pos: u32, len: u32, modes: &str) -> String {
        let id = 10 + pos;
        let next = if pos + 1 < len {
            format!("nextsong: {}\nnextsongid: {}\n", pos + 1, id + 1)
        } else {
            String::new()
        };
        format!(
            "{modes}playlist: {version}\nplaylistlength: {len}\nstate: play\nsong: {pos}\n\
             songid: {id}\n{next}OK\n"
        )
    }

    /// What MPD answers about the songs at `places`.
    fn songs(places: std::ops::Range<u32>) -> String {
        let song = |pos| {
            format!(
                "file: {pos}.flac\nTitle: T{pos}\nPos: {pos}\nId: {}\n",
                10 + pos
            )
        };
        places.map(song).collect::<String>() + "OK\n"
    }

    /// How many commands ask for the status, which MPD answers at once.
    const STATUS: usize = 4;

    /// The commands sent, without quotes.
    fn commands(sent: &Mutex<Vec<u8>>) -> Vec<String> {
        let sent = std::mem::take(&mut *sent.lock().unwrap());
        let sent = String::from_utf8(sent).unwrap().replace('"', "");
        sent.lines().map(str::to_owned).collect()
    }

    fn ids(songs: &[SongInfo]) -> Vec<u32> {
        songs.iter().map(|song| song.id).collect()
    }

    #[test]
    fn mpd_is_asked_for_the_songs_around_only_when_they_can_have_changed() {
        let one = |pos: u32| songs(pos..pos + 1);
        let replies = [
            &[status(7, 2, 9, ""), one(2), one(3), songs(0..5)][..],
            &[status(7, 2, 9, ""), one(2), one(3)],
            // Another song, another queue, and another mode.
            &[status(7, 3, 9, ""), one(3), one(4), songs(1..6)],
            &[status(8, 3, 9, ""), one(3), one(4), songs(1..6)],
            &[status(8, 3, 9, "repeat: 1\n"), one(3), one(4), songs(1..6)],
            &[status(8, 3, 9, "repeat: 1\n"), one(3), one(4)],
        ];
        let all = replies.concat();
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        let (mut mpd, sent) = mpd(&all, 4096);
        for (i, replies) in replies.iter().enumerate() {
            let state = mpd.state().unwrap();
            let around = if i < 2 {
                [[11, 10], [13, 14]]
            } else {
                [[12, 11], [14, 15]]
            };
            let before = state.neighbours.before.as_deref().unwrap();
            assert_eq!([ids(before), ids(&state.neighbours.after)], around, "{i}");
            assert_eq!(
                state.neighbours.after[0].title,
                format!("T{}", around[1][0] - 10)
            );
            let sent = commands(&sent);
            assert_eq!(sent.len(), STATUS + replies.len() - 1, "{i} {sent:?}");
            let asked = sent.iter().filter(|line| line.starts_with("playlistinfo"));
            let range = ["playlistinfo 0:5", "playlistinfo 1:6"][usize::from(i > 1)];
            assert!(
                asked.eq([range].iter().take(replies.len() - 3)),
                "{i} {sent:?}"
            );
        }
    }

    #[test]
    fn with_shuffle_the_next_song_is_known_and_those_that_played() {
        let random = "random: 1\n";
        let one = |pos: u32| songs(pos..pos + 1);
        let gone = "ACK [50@0] {playlistid} No such song\n".to_owned();
        let replies = [
            vec![status(7, 5, 9, random), one(5), one(6)],
            // Song 15 has played. It is in the queue as long as that is the same.
            vec![status(7, 2, 9, random), one(2), one(3)],
            vec![status(7, 4, 9, random), one(4), one(5)],
            // Then one of the two is removed.
            vec![status(8, 4, 9, random), one(4), one(5), one(2), gone],
            vec![status(8, 4, 9, random), one(4), one(5)],
        ];
        let all = replies.concat();
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        let (mut mpd, sent) = mpd(&all, 4096);
        for (replies, (next, played)) in replies.iter().zip([
            (16, vec![]),
            (13, vec![15]),
            (15, vec![12, 15]),
            (15, vec![12]),
            (15, vec![12]),
        ]) {
            let around = mpd.state().unwrap().neighbours;
            assert_eq!(ids(&around.after), [next]);
            assert_eq!((&around.before, &around.played), (&None, &played));
            let sent = commands(&sent);
            assert_eq!(sent.len(), STATUS + replies.len() - 1, "{sent:?}");
            assert!(!sent.iter().any(|line| line.starts_with("playlistinfo")));
        }
    }

    #[test]
    fn songs_removed_after_playing_are_not_in_the_queue_any_more() {
        let consume = "consume: 1\n";
        let one = |id: u32| format!("file: {id}.flac\nPos: {}\nId: {id}\nOK\n", id - 10);
        let gone = "ACK [50@0] {playlistid} No such song\n";
        let first = status(7, 0, 2, consume);
        let second = "consume: 1\nplaylist: 8\nplaylistlength: 1\nstate: play\nsong: 0\n\
                      songid: 11\nOK\n";
        let last = "file: 11.flac\nPos: 0\nId: 11\nOK\n";
        let replies = [&first, &one(10), &one(11), &songs(0..2), second, last, gone];
        let (mut mpd, _) = mpd(&replies, 4096);
        let around = mpd.state().unwrap().neighbours;
        assert_eq!((ids(&around.after), &around.before), (vec![11], &None));
        let around = mpd.state().unwrap().neighbours;
        assert_eq!(*around, Neighbours::default());
    }

    #[test]
    fn a_queue_that_has_just_changed_keeps_the_connection() {
        let refused = "ACK [2@0] {playlistinfo} Bad song index\n";
        let (status, one) = (status(7, 0, 9, ""), |pos: u32| songs(pos..pos + 1));
        let replies = [
            &status,
            &one(0),
            &one(1),
            refused,
            &status,
            &one(0),
            &one(1),
            &songs(0..3),
        ];
        let (mut mpd, _) = mpd(&replies, 4096);
        assert_eq!(*mpd.state().unwrap().neighbours, Neighbours::default());
        // It is asked again.
        assert_eq!(ids(&mpd.state().unwrap().neighbours.after), [11, 12]);
    }

    #[test]
    fn mpd_is_sent_the_song_to_play() {
        let state = PlayerState::default();
        let (mut there, sent) = mpd(&["OK\n"], 4096);
        there.apply(Request::Song(12), &state).unwrap();
        assert_eq!(commands(&sent), ["playid 12"]);
        // One that has left the queue says nothing about the connection.
        let (mut gone, _) = mpd(&["ACK [50@0] {playid} No such song\n"], 4096);
        assert!(gone.apply(Request::Song(12), &state).is_ok());
        let (mut lost, _) = mpd(&[], 4096);
        assert!(lost.apply(Request::Song(12), &state).is_err());
    }

    #[test]
    fn a_change_around_the_song_is_shown_at_once() {
        let state = PlayerState::snapshot(song(100), Duration::ZERO, PlayState::Paused);
        let mut other = state.clone();
        other.neighbours = Arc::new(Neighbours {
            after: vec![song(90)],
            ..Neighbours::default()
        });
        assert!(state.change_key() != other.change_key());
    }
}
