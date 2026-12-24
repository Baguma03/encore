//! Where the song is while a seek is on its way to the player.

use std::time::{Duration, Instant};

use crate::player::{Command, PlayState, PlayerState, SongInfo};
use crate::ui::{pending_position, SEEK_HOLD};

/// The latest seek sent to the player, until the player has caught up with it.
#[derive(Debug, Default)]
pub struct Playback {
    pending: Option<PendingSeek>,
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

    /// How long to wait at most for the player to catch up with a seek, while there is one.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        let seek = self.pending.as_ref()?;
        Some(SEEK_HOLD.saturating_sub(now - seek.at))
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
}
