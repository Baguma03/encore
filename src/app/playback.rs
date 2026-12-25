//! Where the song is, and how loud, while a seek or a volume is on its way to the player, and the
//! songs that play around it.

use std::time::{Duration, Instant};

use crate::player::{Command, Origin, PlayState, PlayerState, SongInfo, NEIGHBOURS};
use crate::ui::{pending_position, SEEK_HOLD};

/// The least time between two volumes sent to the player.
const VOLUME_STEP: Duration = Duration::from_millis(50);
/// A volume is shown until the player reports it, within what players round, but at least for the
/// first of these times, as a slow one may still go through those before it, and at most for the
/// second.
const VOLUME_SETTLE: Duration = Duration::from_millis(300);
const VOLUME_HOLD: Duration = Duration::from_secs(1);
const VOLUME_ROUNDING: u8 = 1;
/// Most songs that are remembered of those that played.
const REMEMBERED: usize = 8;

/// The latest seek and volume for the player, until the player has caught up with them.
#[derive(Debug, Default)]
pub struct Playback {
    pending: Option<PendingSeek>,
    volume: Option<PendingVolume>,
    /// When a volume was last sent.
    volume_sent: Option<Instant>,
}

#[derive(Debug)]
struct PendingSeek {
    /// The song it seeks within: its place in the queue, which tells it from another of the same
    /// file, and its file.
    id: u32,
    file: String,
    to: Duration,
    at: Instant,
}

#[derive(Debug)]
struct PendingVolume {
    /// The player it is for.
    source: Option<String>,
    percent: u8,
    /// When it was asked for.
    at: Instant,
    sent: bool,
}

impl PendingSeek {
    fn is_in(&self, song: &SongInfo) -> bool {
        self.id == song.id && self.file == song.file
    }
}

impl Playback {
    /// Notes `command`, sent `now` to the player, whose state was `state`.
    pub fn record(&mut self, command: Command, state: &PlayerState, now: Instant) {
        if let (Command::SeekTo(to), Some(song)) = (command, &state.current) {
            self.pending = Some(PendingSeek {
                id: song.id,
                file: song.file.clone(),
                to,
                at: now,
            });
        }
    }

    /// Where the current song is: the target of a seek still on its way to the player, else the
    /// player's elapsed time. Seeks in quick succession thus add up. A seek that the player has
    /// caught up with, or that belongs to another song, is dropped for good.
    pub fn position(&mut self, state: &PlayerState, now: Instant) -> Duration {
        let elapsed = state.elapsed();
        let playing = state.state == PlayState::Playing;
        let shown = self
            .pending
            .as_ref()
            .filter(|seek| state.current.as_ref().is_some_and(|song| seek.is_in(song)))
            .and_then(|seek| pending_position(elapsed, playing, seek.to, now - seek.at));
        if shown.is_none() {
            self.pending = None;
        }
        shown.unwrap_or(elapsed)
    }

    /// Notes that the volume is to be `percent`, asked for `now` while the player's state is
    /// `state`. [`Playback::volume_to_send`] tells when to send it.
    pub fn set_volume(&mut self, percent: u8, state: &PlayerState, now: Instant) {
        if state.volume.is_some() {
            self.volume = Some(PendingVolume {
                source: state.source.clone(),
                percent: percent.min(100),
                at: now,
                sent: false,
            });
        }
    }

    /// The volume to send to the player `now`, once: the latest asked for, unless another was sent
    /// just before. Then it is due later.
    pub fn volume_to_send(&mut self, now: Instant) -> Option<u8> {
        if !self.volume_wait(now).is_zero() {
            return None;
        }
        let volume = self.volume.as_mut().filter(|volume| !volume.sent)?;
        volume.sent = true;
        self.volume_sent = Some(now);
        Some(volume.percent)
    }

    /// How long no volume may be sent.
    fn volume_wait(&self, now: Instant) -> Duration {
        let since = self.volume_sent.map(|sent| now - sent);
        since.map_or(Duration::ZERO, |since| VOLUME_STEP.saturating_sub(since))
    }

    /// The volume in percent: the one still on its way to the player, else the player's. `None` for
    /// a player that has none to set.
    pub fn volume(&mut self, state: &PlayerState, now: Instant) -> Option<u8> {
        let Some(reported) = state.volume else {
            self.volume = None;
            return None;
        };
        let waits = |volume: &&PendingVolume| {
            let since = now - volume.at;
            let there = volume.percent.abs_diff(reported) <= VOLUME_ROUNDING;
            let settled = there && since >= VOLUME_SETTLE;
            volume.source == state.source && (!volume.sent || since < VOLUME_HOLD && !settled)
        };
        let shown = self.volume.as_ref().filter(waits).map(|v| v.percent);
        if shown.is_none() {
            self.volume = None;
        }
        Some(shown.unwrap_or(reported))
    }

    /// How long to wait at most until the player should have caught up with a seek or a volume, or
    /// until a volume is due, while there is one.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        let seek = self.pending.as_ref();
        let seek = seek.map(|seek| SEEK_HOLD.saturating_sub(now - seek.at));
        let volume = self.volume.as_ref().map(|volume| {
            if volume.sent {
                VOLUME_HOLD.saturating_sub(now - volume.at)
            } else {
                self.volume_wait(now)
            }
        });
        seek.into_iter().chain(volume).min()
    }
}

/// The songs that played while Encore has been running.
#[derive(Debug, Default)]
pub struct Played {
    playing: Option<SongInfo>,
    /// Those before it, the latest last.
    before: Vec<SongInfo>,
}

/// A song beside the current one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Neighbour<'a> {
    pub song: &'a SongInfo,
    /// It is in the player's queue, so the player can jump to it.
    pub queued: bool,
}

/// The songs on each side of the current one, nearest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Around<'a> {
    pub before: Vec<Neighbour<'a>>,
    pub after: Vec<Neighbour<'a>>,
}

impl Around<'_> {
    /// The songs in the order in which they matter: the next one, the previous one, and so on.
    pub fn songs(&self) -> impl Iterator<Item = &SongInfo> {
        (0..NEIGHBOURS)
            .flat_map(|i| [self.after.get(i), self.before.get(i)])
            .flatten()
            .map(|neighbour| neighbour.song)
    }
}

/// Whether both are the same place in the queue.
pub fn same_place(a: &SongInfo, b: &SongInfo) -> bool {
    a.id == b.id && a.file == b.file
}

impl Played {
    /// Notes what plays in `state`.
    pub fn follow(&mut self, state: &PlayerState) {
        let song = state.current.as_ref();
        let Some(song) = song.filter(|_| state.state != PlayState::Stopped) else {
            return;
        };
        match &mut self.playing {
            Some(playing) if same_place(playing, song) => {
                // Tags and the cover's address can come later than the song.
                if playing != song {
                    playing.clone_from(song);
                }
            }
            playing => {
                let left = playing.replace(song.clone());
                if self
                    .before
                    .last()
                    .is_some_and(|last| same_place(last, song))
                {
                    // Back to the song before.
                    self.before.pop();
                } else {
                    self.before.extend(left);
                    let over = self.before.len().saturating_sub(REMEMBERED);
                    self.before.drain(..over);
                }
            }
        }
    }

    /// The songs around the current one in `state`: those of the queue, and where the queue does
    /// not tell what was before, those that played. No place in the queue is there twice.
    pub fn around<'a>(&'a self, state: &'a PlayerState) -> Around<'a> {
        let Some(current) = &state.current else {
            return Around::default();
        };
        let mut around = Around::default();
        let mut taken = vec![current];
        let mut take = |side: &mut Vec<Neighbour<'a>>, song: &'a SongInfo, queued| {
            if side.len() < NEIGHBOURS && !taken.iter().any(|other| same_place(other, song)) {
                taken.push(song);
                side.push(Neighbour { song, queued });
            }
        };
        let neighbours = &state.neighbours;
        for song in &neighbours.after {
            take(&mut around.after, song, true);
        }
        match &neighbours.before {
            Some(before) => {
                for song in before {
                    take(&mut around.before, song, true);
                }
            }
            None => {
                for song in self.before.iter().rev() {
                    let queued = song.origin == Origin::Mpd && neighbours.played.contains(&song.id);
                    take(&mut around.before, song, queued);
                }
            }
        }
        around
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::player::Neighbours;
    use crate::ui::{seek_target, SEEK_STEP};

    fn song(id: u32, file: &str) -> SongInfo {
        SongInfo {
            id,
            file: file.into(),
            title: "Lanterns".into(),
            artist: String::new(),
            album: String::new(),
            duration: Some(s(200)),
            origin: Origin::Mpd,
        }
    }

    fn s(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// The first song, as the player reports it at `elapsed`.
    fn at(elapsed: Duration, play: PlayState) -> PlayerState {
        PlayerState::snapshot(song(1, "a.flac"), elapsed, play)
    }

    #[test]
    fn seeks_are_recorded_and_other_commands_are_not() {
        let now = Instant::now();
        for play in [PlayState::Playing, PlayState::Paused] {
            let state = at(s(10), play);
            for to in [s(0), s(30), s(199)] {
                let mut playback = Playback::default();
                playback.record(Command::SeekTo(to), &state, now);
                assert_eq!(playback.position(&state, now), to);
                for command in [
                    Command::TogglePause,
                    Command::Next,
                    Command::Previous,
                    Command::ToggleRandom,
                    Command::ToggleRepeat,
                ] {
                    // They leave the seek before them alone, too.
                    playback.record(command, &state, now);
                    assert_eq!(playback.position(&state, now), to, "{command:?}");
                    let mut none = Playback::default();
                    none.record(command, &state, now);
                    assert_eq!(none.position(&state, now), s(10), "{command:?}");
                    assert_eq!(none.wait(now), None, "{command:?}");
                }
            }
        }
        // There is nothing to seek in.
        let mut playback = Playback::default();
        playback.record(Command::SeekTo(s(30)), &PlayerState::default(), now);
        assert_eq!(playback.wait(now), None);
    }

    #[test]
    fn quick_seeks_add_up() {
        let start = Instant::now();
        let state = at(s(10), PlayState::Paused);
        let mut playback = Playback::default();
        for (i, forward, to) in [(0, true, 15), (1, true, 20), (2, true, 25), (3, false, 20)] {
            let now = start + ms(100 * i);
            let from = playback.position(&state, now);
            let target = seek_target(from, SEEK_STEP, forward, Some(s(200)));
            playback.record(Command::SeekTo(target), &state, now);
            assert_eq!(playback.position(&state, now), s(to));
        }
        // The player reports the first of them on its way.
        let now = start + ms(350);
        let first = at(s(15), PlayState::Paused);
        assert_eq!(playback.position(&first, now), s(20));
    }

    #[test]
    fn a_pause_after_a_seek_has_settled_moves_nothing_back() {
        let start = Instant::now();
        let mut playback = Playback::default();
        let before = at(s(10), PlayState::Playing);
        playback.record(Command::SeekTo(s(30)), &before, start);
        let now = start + ms(100);
        assert_eq!(playback.position(&before, now), ms(30_100));
        // The player is there.
        let now = start + ms(500);
        let settled = at(ms(30_480), PlayState::Playing);
        assert_eq!(playback.position(&settled, now), ms(30_480));
        assert_eq!(playback.wait(now), None);
        for later in [600, 700, 900] {
            let paused = at(ms(30_590), PlayState::Paused);
            assert_eq!(
                playback.position(&paused, start + ms(later)),
                ms(30_590),
                "{later}"
            );
        }
    }

    #[test]
    fn a_seek_goes_with_its_song() {
        let start = Instant::now();
        let first = at(s(10), PlayState::Paused);
        let mut nothing = first.clone();
        nothing.current = None;
        let mut other = first.clone();
        other.current = Some(song(2, "b.flac"));
        // The same file at another place in the queue.
        let mut again = first.clone();
        again.current = Some(song(3, "a.flac"));
        for changed in [nothing, other, again] {
            let mut playback = Playback::default();
            playback.record(Command::SeekTo(s(30)), &first, start);
            let now = start + ms(100);
            assert_eq!(playback.position(&changed, now), changed.elapsed());
            assert_eq!(playback.wait(now), None);
            // For good.
            assert_eq!(playback.position(&first, now), s(10));
        }
    }

    #[test]
    fn a_seek_that_the_player_never_reports_is_let_go() {
        let start = Instant::now();
        let state = at(s(10), PlayState::Paused);
        let mut playback = Playback::default();
        playback.record(Command::SeekTo(s(30)), &state, start);
        let now = start + ms(300);
        assert_eq!(playback.wait(now), Some(ms(700)));
        assert_eq!(playback.position(&state, now), s(30));
        // The frame that was asked for finds it gone.
        let now = now + ms(700);
        assert_eq!(playback.position(&state, now), s(10));
        assert_eq!(playback.wait(now), None);
    }

    /// A paused player with this volume.
    fn loud(volume: Option<u8>) -> PlayerState {
        let mut state = at(s(10), PlayState::Paused);
        state.source = Some("MPD".into());
        state.volume = volume;
        state
    }

    #[test]
    fn the_volume_is_that_of_the_player_until_another_is_asked_for() {
        let now = Instant::now();
        for volume in [Some(0), Some(43), Some(100), None] {
            let mut playback = Playback::default();
            assert_eq!(playback.volume(&loud(volume), now), volume);
            assert_eq!(playback.volume_to_send(now), None);
            assert_eq!(playback.wait(now), None);
            // Where there is none to set, asking does nothing.
            playback.set_volume(150, &loud(volume), now);
            let asked = volume.map(|_| 100);
            assert_eq!(playback.volume(&loud(volume), now), asked);
            assert_eq!(playback.volume_to_send(now), asked);
        }
    }

    #[test]
    fn a_drag_against_a_slow_player_shows_its_own_volume_and_sends_few() {
        let start = Instant::now();
        let mut playback = Playback::default();
        let mut sent = vec![];
        // A new volume every 8 ms, while the player still reports the first ones.
        for i in 0..48_u8 {
            let now = start + ms(8 * u64::from(i));
            let state = loud(Some(20 + i / 10));
            playback.set_volume(20 + i, &state, now);
            assert_eq!(playback.volume(&state, now), Some(20 + i));
            sent.extend(playback.volume_to_send(now).map(|volume| (now, volume)));
        }
        assert!(sent.len() >= 7, "{sent:?}");
        // The last one is sent too, with nothing more asked for.
        let end = start + ms(8 * 47);
        assert!(sent.last().is_some_and(|(_, volume)| *volume < 67));
        let due = playback.wait(end).expect("one to send");
        assert!(due > Duration::ZERO && due <= ms(50));
        assert_eq!(playback.volume_to_send(end), None);
        let last = playback.volume_to_send(end + due);
        assert_eq!(last, Some(67));
        sent.push((end + due, 67));
        assert_eq!(playback.volume_to_send(end + due), None);
        for pair in sent.windows(2) {
            assert!(pair[1].0 - pair[0].0 >= ms(50), "{sent:?}");
        }
        // Until the player is there, the way it takes does not show.
        for (after, reported) in [(100, 30), (250, 50), (400, 64)] {
            let now = end + ms(after);
            assert_eq!(playback.volume(&loud(Some(reported)), now), Some(67));
        }
        // From there on the player's own counts.
        let now = end + ms(500);
        assert_eq!(playback.volume(&loud(Some(66)), now), Some(66));
        assert_eq!(playback.volume(&loud(Some(30)), now), Some(30));
        assert_eq!(playback.wait(now), None);
    }

    #[test]
    fn a_volume_that_goes_back_does_not_show_what_was_between() {
        let start = Instant::now();
        let mut playback = Playback::default();
        for (after, volume) in [(0, 80), (100, 50)] {
            let now = start + ms(after);
            playback.set_volume(volume, &loud(Some(50)), now);
            assert_eq!(playback.volume_to_send(now), Some(volume));
        }
        // The player reports what was before both, then the first, then the second.
        for (after, reported) in [(120, 50), (300, 80), (380, 50), (500, 50)] {
            let shown = playback.volume(&loud(Some(reported)), start + ms(after));
            assert_eq!(shown, Some(50), "{after}");
        }
    }

    #[test]
    fn a_volume_that_the_player_never_reports_is_let_go() {
        let start = Instant::now();
        let state = loud(Some(40));
        let mut playback = Playback::default();
        playback.set_volume(90, &state, start);
        assert_eq!(playback.volume_to_send(start), Some(90));
        let now = start + ms(300);
        assert_eq!(playback.volume(&state, now), Some(90));
        assert_eq!(playback.wait(now), Some(ms(700)));
        let now = start + ms(1000);
        assert_eq!(playback.volume(&state, now), Some(40));
        assert_eq!(playback.wait(now), None);
    }

    #[test]
    fn a_volume_goes_with_its_player() {
        let start = Instant::now();
        let mut other = loud(Some(40));
        other.source = Some("MPRIS: spotify".into());
        for changed in [other, loud(None)] {
            let mut playback = Playback::default();
            playback.set_volume(70, &loud(Some(20)), start);
            assert_eq!(playback.volume(&changed, start), changed.volume);
            assert_eq!(playback.volume_to_send(start), None);
        }
    }

    #[test]
    fn a_seek_and_a_volume_wait_side_by_side() {
        let start = Instant::now();
        let state = loud(Some(20));
        let mut playback = Playback::default();
        playback.record(Command::SeekTo(s(30)), &state, start);
        let now = start + ms(400);
        playback.set_volume(70, &state, now);
        assert_eq!(playback.volume_to_send(now), Some(70));
        assert_eq!(playback.position(&state, now), s(30));
        assert_eq!(playback.volume(&state, now), Some(70));
        // The seek is let go first.
        assert_eq!(playback.wait(now), Some(ms(600)));
        let now = start + ms(1000);
        assert_eq!(playback.position(&state, now), s(10));
        assert_eq!(playback.volume(&state, now), Some(70));
        assert_eq!(playback.wait(now), Some(ms(400)));
    }

    /// Song `id` playing, with what the player tells of the songs around it.
    fn playing(id: u32, neighbours: Neighbours) -> PlayerState {
        let song = song(id, &format!("{id}.flac"));
        let mut state = PlayerState::snapshot(song, s(5), PlayState::Playing);
        state.neighbours = Arc::new(neighbours);
        state
    }

    fn named(ids: &[u32]) -> Vec<SongInfo> {
        ids.iter()
            .map(|id| song(*id, &format!("{id}.flac")))
            .collect()
    }

    /// Ids of the songs on both sides, with those that take no click below zero.
    fn beside(played: &Played, state: &PlayerState) -> [Vec<i32>; 2] {
        let around = played.around(state);
        [around.before, around.after].map(|side| {
            let id = |n: &Neighbour<'_>| n.song.id as i32 * if n.queued { 1 } else { -1 };
            side.iter().map(id).collect()
        })
    }

    #[test]
    fn a_queue_tells_the_songs_on_both_sides() {
        let mut played = Played::default();
        for id in [30, 31, 20] {
            played.follow(&playing(id, Neighbours::default()));
        }
        let queue = |before: &[u32], after: &[u32]| {
            let neighbours = Neighbours {
                before: Some(named(before)),
                after: named(after),
                played: vec![],
            };
            playing(20, neighbours)
        };
        assert_eq!(
            beside(&played, &queue(&[19, 18], &[21, 22])),
            [[19, 18], [21, 22]]
        );
        // Before the first song of a queue there is none, whatever played earlier.
        assert_eq!(beside(&played, &queue(&[], &[21])), [vec![], vec![21]]);
        assert!(beside(&played, &queue(&[], &[])).concat().is_empty());
        // No place twice.
        assert_eq!(
            beside(&played, &queue(&[21, 20], &[21, 20])),
            [vec![], vec![21]]
        );
        let order = queue(&[19, 18], &[21, 22]);
        let around = played.around(&order);
        let order: Vec<u32> = around.songs().map(|song| song.id).collect();
        assert_eq!(order, [21, 19, 22, 18]);
        assert_eq!(played.around(&PlayerState::default()), Around::default());
    }

    #[test]
    fn songs_that_played_are_on_the_left_where_the_queue_does_not_tell() {
        let mut played = Played::default();
        let shuffled = |id, next: &[u32], queued: &[u32]| {
            let neighbours = Neighbours {
                before: None,
                after: named(next),
                played: queued.to_vec(),
            };
            playing(id, neighbours)
        };
        let mut at = |id, next: &[u32], queued: &[u32]| {
            let state = shuffled(id, next, queued);
            played.follow(&state);
            played.follow(&state);
            beside(&played, &state)
        };
        assert_eq!(at(1, &[5], &[]), [vec![], vec![5]]);
        assert_eq!(at(5, &[3], &[1]), [vec![1], vec![3]]);
        // One of them is no longer in the queue, so the player cannot jump to it.
        assert_eq!(at(3, &[8], &[5]), [vec![5, -1], vec![8]]);
        assert_eq!(at(8, &[], &[]), [vec![-3, -5], vec![]]);
        // Back to the song before: the later one is not before it.
        assert_eq!(at(3, &[8], &[8, 5, 1]), [vec![5, 1], vec![8]]);
        // The next song has played already.
        assert_eq!(at(4, &[3], &[3, 5]), [vec![5, -1], vec![3]]);
    }

    #[test]
    fn a_player_without_a_queue_takes_no_click_on_the_songs_that_played() {
        let mut played = Played::default();
        for id in [1, 2, 3] {
            let mut state = playing(id, Neighbours::default());
            let current = state.current.as_mut().unwrap();
            current.origin = Origin::Mpris { art_url: None };
            played.follow(&state);
            // The cover's address comes later.
            let art_url = Some(format!("file:///{id}.jpg"));
            state.current.as_mut().unwrap().origin = Origin::Mpris { art_url };
            played.follow(&state);
            if id == 3 {
                assert_eq!(beside(&played, &state), [vec![-2, -1], vec![]]);
                let around = played.around(&state);
                let art_url = Some("file:///2.jpg".to_owned());
                assert_eq!(around.before[0].song.origin, Origin::Mpris { art_url });
                // MPD has a song with the same id.
                state.neighbours = Arc::new(Neighbours {
                    played: vec![2, 1],
                    ..Neighbours::default()
                });
                assert_eq!(beside(&played, &state), [vec![-2, -1], vec![]]);
            }
        }
    }

    #[test]
    fn a_song_that_never_played_is_not_remembered() {
        let mut played = Played::default();
        let mut stopped = playing(1, Neighbours::default());
        stopped.state = PlayState::Stopped;
        played.follow(&stopped);
        for id in 2..40 {
            played.follow(&playing(id, Neighbours::default()));
            assert!(played.before.len() <= REMEMBERED);
        }
        let none = PlayerState::default();
        played.follow(&none);
        assert_eq!(
            beside(&played, &playing(39, Neighbours::default()))[0],
            [-38, -37]
        );
        let mut played = Played::default();
        played.follow(&stopped);
        let second = playing(2, Neighbours::default());
        played.follow(&second);
        assert!(beside(&played, &second).concat().is_empty());
    }
}
