//! Where the song is, and how loud, while a seek or a volume is on its way to the player.

use std::time::{Duration, Instant};

use crate::player::{Command, PlayState, PlayerState, SongInfo};
use crate::ui::{pending_position, SEEK_HOLD};

/// The least time between two volumes sent to the player.
const VOLUME_STEP: Duration = Duration::from_millis(50);
/// A volume is shown until the player reports it, within what players round, but at least for the
/// first of these times, as a slow one may still go through those before it, and at most for the
/// second.
const VOLUME_SETTLE: Duration = Duration::from_millis(300);
const VOLUME_HOLD: Duration = Duration::from_secs(1);
const VOLUME_ROUNDING: u8 = 1;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::Origin;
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
}
