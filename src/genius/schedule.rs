//! When a song's page shows which text: annotations while the lines they explain are sung,
//! and the About text before the first one and in instrumental breaks.

use std::time::Duration;

use super::{text, Note, Page, Paragraph};
use crate::lyrics::{align, singers, Lyrics};

/// How long an annotation stays at least.
const MIN_STAY: Duration = Duration::from_secs(5);
/// The least time before the first annotation in which the About text is shown.
const MIN_INTRO: Duration = Duration::from_secs(4);
/// How long a line counts as being sung when no gap follows it earlier.
const LINE_LENGTH: Duration = Duration::from_secs(5);
/// Shortest instrumental break in which the About text goes on.
const MIN_BREAK: Duration = Duration::from_secs(10);
/// From the start of a break until the About text appears.
const BREAK_DELAY: Duration = Duration::from_secs(1);
/// What must be left of a break when the About text appears.
const MIN_BREAK_LEFT: Duration = Duration::from_secs(8);
/// A time that never comes: the end when nothing ends an entry, or of a song of unknown
/// duration.
const NEVER: Duration = Duration::MAX;

/// Characters read in a second.
const READING_SPEED: f64 = 18.0;

/// How many characters an entry holds.
struct Room {
    min: f64,
    max: f64,
    /// For a single sentence.
    hard: usize,
}

const NOTE_ROOM: Room = Room {
    min: 140.0,
    max: 320.0,
    hard: 420,
};
const ABOUT_ROOM: Room = Room {
    min: 300.0,
    max: 560.0,
    hard: 560,
};
/// Characters of the About text when it is all the page shows.
const ABOUT_ALONE: usize = 1000;

/// A text and the time it is on show, in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub from: f64,
    /// Infinite when nothing follows.
    pub until: f64,
    pub kind: Kind,
    pub text: Vec<Paragraph>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    About,
    /// An annotation on the words `lemma`.
    Note {
        lemma: String,
    },
}

fn seconds(time: Duration) -> f64 {
    if time == NEVER {
        f64::INFINITY
    } else {
        time.as_secs_f64()
    }
}

/// The characters that can be read between two times, within what `room` allows.
fn budget(from: Duration, until: Duration, room: &Room) -> usize {
    ((seconds(until) - seconds(from)) * READING_SPEED).clamp(room.min, room.max) as usize
}

/// Part of a song without singing.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Break {
    from: Duration,
    until: Duration,
}

/// The breaks after sung lines. A break starts at the first gap after the line, or when the
/// line has had its usual length, and lasts until the next sung line or the end of the song.
fn breaks(lyrics: &Lyrics, end: Duration) -> Vec<Break> {
    let Lyrics::Synced(lines) = lyrics else {
        return Vec::new();
    };
    let mut breaks = Vec::new();
    let mut open: Option<Duration> = None;
    let mut close = |from: Option<Duration>, until: Duration| {
        if let Some(from) = from.filter(|&from| until.saturating_sub(from) >= MIN_BREAK) {
            breaks.push(Break { from, until });
        }
    };
    for line in lines {
        if align::words(&line.text).is_empty() {
            open = open.map(|from| from.min(line.time));
        } else {
            close(open, line.time.min(end));
            open = Some(line.time.saturating_add(LINE_LENGTH));
        }
    }
    close(open, end);
    breaks
}

/// The best of all choices of notes that leave each one [`MIN_STAY`] before the next and
/// before `end`: the one with the most notes, then the most verified ones, then the most
/// votes, then the earliest notes. Notes and choice are in the order of their times.
fn choose<'a>(notes: &[(Duration, &'a Note)], end: Duration) -> Vec<(Duration, &'a Note)> {
    /// A choice among the notes from some note on: its number of notes, of verified ones and
    /// of votes, and its first note. The rest is the best choice from [`MIN_STAY`] later on.
    #[derive(Clone, Copy)]
    struct Choice {
        worth: (usize, usize, i64),
        first: usize,
    }

    let after = |time: Duration| notes.partition_point(|&(t, _)| t < time.saturating_add(MIN_STAY));
    // For each note, the best choice among it and the later ones. The extra one is empty.
    let mut best: Vec<Option<Choice>> = vec![None; notes.len() + 1];
    for (i, &(time, note)) in notes.iter().enumerate().rev() {
        best[i] = best[i + 1];
        if time.saturating_add(MIN_STAY) > end {
            continue;
        }
        let (count, verified, votes) = best[after(time)].map_or((0, 0, 0), |c| c.worth);
        let worth = (
            count + 1,
            verified + usize::from(note.verified),
            votes.saturating_add(note.votes.max(0)),
        );
        // On a tie the earlier note is taken.
        if best[i].is_none_or(|c| worth >= c.worth) {
            best[i] = Some(Choice { worth, first: i });
        }
    }

    let mut chosen = Vec::new();
    let mut next = best[0];
    while let Some(choice) = next {
        let note = notes[choice.first];
        chosen.push(note);
        next = best[after(note.0)];
    }
    chosen
}

/// The About text, given out piece by piece.
struct About<'a> {
    paragraphs: &'a [Paragraph],
    /// The sentence to go on with.
    next: usize,
}

impl About<'_> {
    /// The next piece, sized for the time it is on show. None when all of it was given out.
    fn entry(&mut self, from: Duration, until: Duration) -> Option<Entry> {
        let (text, next) = text::excerpt(
            self.paragraphs,
            self.next,
            budget(from, until, &ABOUT_ROOM),
            ABOUT_ROOM.hard,
        );
        self.next = next;
        (!text.is_empty()).then(|| Entry {
            from: seconds(from),
            until: seconds(until),
            kind: Kind::About,
            text,
        })
    }
}

/// What `page` shows during a song, in order and without overlaps. `duration` is the song's
/// length in seconds.
///
/// Annotations appear with their lines and stay until the next entry. The About text is on
/// show until the first of them, and goes on where it stopped in long breaks. Without synced
/// lyrics it is the only entry.
pub fn entries(page: &Page, lyrics: Option<&Lyrics>, duration: Option<f64>) -> Vec<Entry> {
    let Some(lyrics) = lyrics.filter(|l| l.is_synced()) else {
        let (text, _) = text::excerpt(&page.about, 0, ABOUT_ALONE, ABOUT_ALONE);
        if text.is_empty() {
            return Vec::new();
        }
        return vec![Entry {
            from: 0.0,
            until: f64::INFINITY,
            kind: Kind::About,
            text,
        }];
    };
    // Players report 0 for streams.
    let end = duration
        .filter(|&d| d > 0.0)
        .and_then(|d| Duration::try_from_secs_f64(d).ok())
        .unwrap_or(NEVER);

    let sung = singers::sung(lyrics);
    let mut notes: Vec<(Duration, &Note)> = page
        .notes
        .iter()
        .filter_map(|note| Some((sung.get(note.line)?.0?, note)))
        .collect();
    notes.sort_by_key(|&(time, _)| time);
    let chosen = choose(&notes, end);
    let breaks = breaks(lyrics, end);

    let mut about = About {
        paragraphs: &page.about,
        next: 0,
    };
    let mut entries = Vec::new();
    let first = chosen.first().map_or(NEVER, |&(time, _)| time);
    if first >= MIN_INTRO {
        entries.extend(about.entry(Duration::ZERO, first));
    }
    for (i, &(time, note)) in chosen.iter().enumerate() {
        let next = chosen.get(i + 1).map_or(NEVER, |&(time, _)| time);
        // Once the About text is back it stays until the next note, over any later break.
        let back = breaks
            .iter()
            .filter(|b| b.from >= time && b.until <= next)
            .map(|b| {
                let from = b
                    .from
                    .saturating_add(BREAK_DELAY)
                    .max(time.saturating_add(MIN_STAY));
                (from, b.until)
            })
            .find(|&(from, until)| until.saturating_sub(from) >= MIN_BREAK_LEFT)
            .and_then(|(from, _)| Some((from, about.entry(from, next)?)));
        let until = back.as_ref().map_or(next, |&(from, _)| from);
        let (text, _) = text::excerpt(
            &note.text,
            0,
            budget(time, until, &NOTE_ROOM),
            NOTE_ROOM.hard,
        );
        entries.push(Entry {
            from: seconds(time),
            until: seconds(until),
            kind: Kind::Note {
                lemma: note.lemma.clone(),
            },
            text,
        });
        entries.extend(back.map(|(_, entry)| entry));
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::LyricLine;

    /// Synced lyrics; an empty text is a gap.
    fn song(lines: &[(f64, &str)]) -> Lyrics {
        let line = |&(time, text): &(f64, &str)| LyricLine {
            time: Duration::from_secs_f64(time),
            text: text.to_owned(),
        };
        Lyrics::Synced(lines.iter().map(line).collect())
    }

    /// Lyrics with a sung line at each of `times`.
    fn sung_at(times: &[f64]) -> Lyrics {
        song(&times.iter().map(|&t| (t, "la")).collect::<Vec<_>>())
    }

    /// A note with its line as its lemma.
    fn note(line: usize, verified: bool, votes: i64) -> Note {
        Note {
            line,
            lemma: line.to_string(),
            text: vec![vec!["A note.".to_owned()]],
            verified,
            votes,
        }
    }

    fn plain_notes(lines: std::ops::Range<usize>) -> Vec<Note> {
        lines.map(|line| note(line, false, 0)).collect()
    }

    /// A page whose About text has `about` sentences of 100 characters.
    fn page(about: usize, notes: Vec<Note>) -> Page {
        let sentence = |i: usize| format!("{i:03}{}.", "x".repeat(96));
        Page {
            id: 1,
            about: (0..about).map(|i| vec![sentence(i)]).collect(),
            notes,
        }
    }

    /// Start, end and lemma of each entry, "About" for the About text.
    fn shown(entries: &[Entry]) -> Vec<(f64, f64, &str)> {
        entries
            .iter()
            .map(|e| match &e.kind {
                Kind::About => (e.from, e.until, "About"),
                Kind::Note { lemma } => (e.from, e.until, lemma.as_str()),
            })
            .collect()
    }

    /// The lemmas of the notes shown for lyrics with a sung line at each of `times`.
    fn chosen(times: &[f64], notes: Vec<Note>) -> Vec<String> {
        shown(&entries(&page(0, notes), Some(&sung_at(times)), None))
            .iter()
            .map(|e| e.2.to_owned())
            .collect()
    }

    /// The numbers of the About sentences in an entry.
    fn sentences(entry: &Entry) -> Vec<usize> {
        assert_eq!(entry.kind, Kind::About);
        let number = |s: &String| s[..3].parse().unwrap();
        entry.text.iter().flatten().map(number).collect()
    }

    const END: f64 = f64::INFINITY;

    #[test]
    fn notes_stay_five_seconds() {
        assert_eq!(chosen(&[1.0, 6.0], plain_notes(0..2)), ["0", "1"]);
        assert_eq!(chosen(&[1.0, 5.9], plain_notes(0..2)), ["0"]);
        assert_eq!(chosen(&[0.0, 4.0, 8.0], plain_notes(0..3)), ["0", "2"]);
    }

    #[test]
    fn notes_have_their_time_before_the_end() {
        let lyrics = sung_at(&[1.0, 10.0]);
        let page = page(0, plain_notes(0..2));
        let count = |duration| entries(&page, Some(&lyrics), duration).len();
        assert_eq!(count(Some(15.0)), 2);
        assert_eq!(count(Some(14.9)), 1);
        for unknown in [None, Some(0.0), Some(-1.0), Some(f64::NAN), Some(END)] {
            assert_eq!(count(unknown), 2, "{unknown:?}");
        }
    }

    #[test]
    fn best_note_of_a_line_is_shown() {
        let best = |notes: [(&str, bool, i64); 3]| {
            let notes = notes.map(|(lemma, verified, votes)| Note {
                lemma: lemma.to_owned(),
                ..note(0, verified, votes)
            });
            chosen(&[1.0], notes.to_vec())
        };
        assert_eq!(
            best([("a", false, 90), ("b", true, 1), ("c", false, 95)]),
            ["b"]
        );
        assert_eq!(
            best([("a", false, 5), ("b", false, 7), ("c", false, 6)]),
            ["b"]
        );
        assert_eq!(
            best([("a", true, 5), ("b", true, 7), ("c", false, 99)]),
            ["b"]
        );
        assert_eq!(
            best([("a", false, 5), ("b", false, 5), ("c", false, 5)]),
            ["a"]
        );
    }

    #[test]
    fn more_notes_beat_better_ones() {
        let one_against_two = vec![note(0, false, 0), note(1, true, 900), note(2, false, 0)];
        assert_eq!(chosen(&[1.0, 4.0, 7.0], one_against_two), ["0", "2"]);

        // Five plain notes, and four verified ones between them that exclude them.
        let times: Vec<f64> = (0..9).map(|i| 1.0 + 3.0 * f64::from(i)).collect();
        let notes = (0..9).map(|i| note(i, i % 2 == 1, 1000 * (i as i64 % 2)));
        assert_eq!(chosen(&times, notes.collect()), ["0", "2", "4", "6", "8"]);
    }

    #[test]
    fn verified_notes_beat_votes_and_votes_beat_order() {
        let pick = |a, b| chosen(&[1.0, 3.0], vec![a, b]);
        assert_eq!(pick(note(0, false, 900), note(1, true, 0)), ["1"]);
        assert_eq!(pick(note(0, false, 3), note(1, false, 4)), ["1"]);
        assert_eq!(pick(note(0, false, 4), note(1, false, 4)), ["0"]);
    }

    #[test]
    fn negative_votes_count_as_none() {
        let notes = vec![note(0, false, -3), note(1, false, -1), note(2, false, -9)];
        assert_eq!(chosen(&[1.0, 3.0, 5.0], notes.clone()), ["0"]);
        assert_eq!(chosen(&[1.0, 3.0, 6.0], notes), ["0", "2"]);
    }

    #[test]
    fn a_note_on_a_missing_line_is_left_out() {
        assert_eq!(
            chosen(&[1.0], vec![note(0, false, 0), note(1, true, 9)]),
            ["0"]
        );
        // Only sung lines count.
        let lyrics = song(&[(1.0, ""), (2.0, "♪"), (3.0, "la")]);
        let entries = entries(&page(0, plain_notes(0..3)), Some(&lyrics), None);
        assert_eq!(shown(&entries), [(3.0, END, "0")]);
    }

    #[test]
    fn about_is_shown_before_the_first_note() {
        let start = |first| {
            let lyrics = sung_at(&[first, first + 6.0]);
            entries(
                &page(9, plain_notes(0..2)),
                Some(&lyrics),
                Some(first + 12.0),
            )
        };
        assert_eq!(
            shown(&start(4.0)),
            [(0.0, 4.0, "About"), (4.0, 10.0, "0"), (10.0, END, "1")]
        );
        assert_eq!(shown(&start(3.9)), [(3.9, 9.9, "0"), (9.9, END, "1")]);
    }

    #[test]
    fn without_notes_or_about() {
        let lyrics = sung_at(&[5.0, 10.0]);
        let show = |about, notes| entries(&page(about, notes), Some(&lyrics), Some(60.0));
        assert_eq!(shown(&show(9, vec![])), [(0.0, END, "About")]);
        assert_eq!(
            shown(&show(0, plain_notes(0..2))),
            [(5.0, 10.0, "0"), (10.0, END, "1")]
        );
        assert_eq!(show(0, vec![]), []);
    }

    #[test]
    fn without_synced_lyrics_about_is_all() {
        let plain = Lyrics::Plain(vec!["la".to_owned()]);
        for lyrics in [None, Some(&plain)] {
            let all = entries(&page(20, plain_notes(0..1)), lyrics, Some(60.0));
            assert_eq!(shown(&all), [(0.0, END, "About")]);
            // Nine sentences and the spaces between them; a tenth is over 1000 characters.
            assert_eq!(sentences(&all[0]), (0..9).collect::<Vec<_>>());
            assert_eq!(entries(&page(0, plain_notes(0..1)), lyrics, None), []);
        }
    }

    /// Notes on the lines at 1 s and `next`, with a gap from 7 s between them.
    fn around_break(about: usize, next: f64) -> Vec<Entry> {
        let lyrics = song(&[(1.0, "la"), (4.0, "la"), (7.0, ""), (next, "la")]);
        let notes = vec![note(0, false, 0), note(2, false, 0)];
        entries(&page(about, notes), Some(&lyrics), Some(next + 6.0))
    }

    #[test]
    fn about_goes_on_in_a_break_of_ten_seconds() {
        assert_eq!(
            shown(&around_break(9, 17.0)),
            [(1.0, 8.0, "0"), (8.0, 17.0, "About"), (17.0, END, "2")]
        );
        assert_eq!(
            shown(&around_break(9, 16.9)),
            [(1.0, 16.9, "0"), (16.9, END, "2")]
        );
        assert_eq!(
            shown(&around_break(0, 17.0)),
            [(1.0, 17.0, "0"), (17.0, END, "2")]
        );
    }

    #[test]
    fn a_break_right_after_a_note_waits_for_it() {
        let show = |next| {
            let lyrics = song(&[(1.0, "la"), (2.0, ""), (next, "la")]);
            entries(&page(9, plain_notes(0..2)), Some(&lyrics), Some(next + 6.0))
        };
        assert_eq!(
            shown(&show(14.0)),
            [(1.0, 6.0, "0"), (6.0, 14.0, "About"), (14.0, END, "1")]
        );
        // Less than 8 s would be left of the break.
        assert_eq!(shown(&show(13.9)), [(1.0, 13.9, "0"), (13.9, END, "1")]);
    }

    #[test]
    fn a_break_at_the_end() {
        let lyrics = song(&[(1.0, "la"), (9.0, "la"), (12.0, "")]);
        let show = |duration| entries(&page(9, plain_notes(0..1)), Some(&lyrics), duration);
        let with_about = [(1.0, 13.0, "0"), (13.0, END, "About")];
        assert_eq!(shown(&show(None)), with_about);
        assert_eq!(shown(&show(Some(22.0))), with_about);
        assert_eq!(shown(&show(Some(21.9))), [(1.0, END, "0")]);
        assert_eq!(shown(&show(Some(8.0))), [(1.0, END, "0")]);

        // Lyrics that go on after the end of the song.
        let lyrics = song(&[(1.0, "la"), (4.0, ""), (30.0, "la")]);
        let show = |duration| entries(&page(9, plain_notes(0..1)), Some(&lyrics), duration);
        assert_eq!(
            shown(&show(Some(14.0))),
            [(1.0, 6.0, "0"), (6.0, END, "About")]
        );
        assert_eq!(shown(&show(Some(13.9))), [(1.0, END, "0")]);
    }

    #[test]
    fn a_break_without_a_gap_starts_after_the_line() {
        let show = |next| {
            let lyrics = sung_at(&[1.0, 4.0, next]);
            let notes = vec![note(0, false, 0), note(2, false, 0)];
            entries(&page(9, notes), Some(&lyrics), Some(next + 6.0))
        };
        assert_eq!(
            shown(&show(19.0)),
            [(1.0, 10.0, "0"), (10.0, 19.0, "About"), (19.0, END, "2")]
        );
        assert_eq!(shown(&show(18.9)), [(1.0, 18.9, "0"), (18.9, END, "2")]);
        // A gap that comes later does not delay it.
        let lyrics = song(&[(1.0, "la"), (9.0, ""), (16.0, "la")]);
        let late = entries(&page(9, plain_notes(0..2)), Some(&lyrics), Some(22.0));
        assert_eq!(shown(&late)[1], (7.0, 16.0, "About"));
    }

    #[test]
    fn gaps_in_a_row_are_one_break() {
        let lyrics = song(&[(1.0, "la"), (5.0, ""), (11.0, "♪"), (16.0, "la")]);
        let lines = breaks(&lyrics, Duration::from_secs(20));
        let until = Duration::from_secs(16);
        assert_eq!(
            lines,
            [Break {
                from: Duration::from_secs(5),
                until
            }]
        );
        let entries = entries(&page(9, plain_notes(0..2)), Some(&lyrics), Some(22.0));
        assert_eq!(
            shown(&entries),
            [(1.0, 6.0, "0"), (6.0, 16.0, "About"), (16.0, END, "1")]
        );
    }

    #[test]
    fn about_already_on_show_stays() {
        let lyrics = song(&[
            (1.0, "la"),
            (3.0, ""),
            (30.0, "la"),
            (33.0, ""),
            (60.0, "la"),
        ]);
        let show = |notes| entries(&page(20, notes), Some(&lyrics), Some(90.0));
        assert_eq!(shown(&show(vec![])), [(0.0, END, "About")]);
        // Breaks before the first note.
        assert_eq!(
            shown(&show(vec![note(2, false, 0)]))[..2],
            [(0.0, 60.0, "About"), (60.0, 66.0, "2")]
        );
        // Two breaks between two notes.
        assert_eq!(
            shown(&show(vec![note(0, false, 0), note(2, false, 0)]))[..3],
            [(1.0, 6.0, "0"), (6.0, 60.0, "About"), (60.0, 66.0, "2")]
        );
    }

    #[test]
    fn a_later_break_is_used_when_the_first_is_too_short() {
        let lyrics = song(&[
            (1.0, "la"),
            (1.5, ""),
            (12.0, "la"),
            (13.0, ""),
            (40.0, "la"),
        ]);
        let notes = vec![note(0, false, 0), note(2, false, 0)];
        let entries = entries(&page(9, notes), Some(&lyrics), Some(46.0));
        assert_eq!(shown(&entries)[1], (14.0, 40.0, "About"));
    }

    #[test]
    fn about_goes_on_where_it_stopped() {
        let lyrics = song(&[
            (5.0, "la"),
            (8.0, ""),
            (40.0, "la"),
            (43.0, ""),
            (80.0, "la"),
        ]);
        let show = |about| entries(&page(about, plain_notes(0..3)), Some(&lyrics), Some(86.0));
        let pieces = |entries: &[Entry]| -> Vec<Vec<usize>> {
            let about = entries.iter().filter(|e| e.kind == Kind::About);
            about.map(sentences).collect()
        };
        // Room for 300 characters, then twice for 540 or more.
        assert_eq!(
            pieces(&show(20)),
            [vec![0, 1], vec![2, 3, 4, 5, 6], vec![7, 8, 9, 10, 11]]
        );
        // Used up before the last break, whose note then stays.
        let short = show(5);
        assert_eq!(pieces(&short), [vec![0, 1], vec![2, 3, 4]]);
        assert_eq!(shown(&short)[3..], [(40.0, 80.0, "1"), (80.0, END, "2")]);
    }

    #[test]
    fn texts_are_sized_for_their_time() {
        let long = |line| Note {
            text: vec![vec!["x".repeat(9); 50]],
            ..note(line, false, 0)
        };
        let length = |e: &Entry| e.text.concat().join(" ").len();
        let show = |seconds: f64| {
            let lyrics = sung_at(&[1.0, 1.0 + seconds]);
            let entries = entries(&page(0, vec![long(0), long(1)]), Some(&lyrics), None);
            length(&entries[0])
        };
        // Sentences of 9 characters and a space fill a multiple of 10, less one.
        assert_eq!(show(5.0), 139);
        assert_eq!(show(10.0), 179);
        assert_eq!(show(15.0), 269);
        assert_eq!(show(20.0), 319);

        let about = |seconds: f64| {
            let page = Page {
                about: vec![vec!["x".repeat(9); 150]],
                ..page(0, plain_notes(0..1))
            };
            length(&entries(&page, Some(&sung_at(&[seconds])), None)[0])
        };
        assert_eq!(about(5.0), 299);
        assert_eq!(about(25.0), 449);
        assert_eq!(about(60.0), 559);
    }

    #[test]
    fn long_sentences_are_cut_at_the_limits() {
        let words = |count: usize| vec![vec!["word".to_owned() + &" word".repeat(count - 1)]];
        let show = |count| {
            let mut page = page(0, plain_notes(0..1));
            page.about = words(count);
            page.notes[0].text = words(count);
            let entries = entries(&page, Some(&sung_at(&[5.0])), None);
            let length = |e: &Entry| e.text.concat().concat().chars().count();
            (length(&entries[0]), length(&entries[1]))
        };
        // 84 words have 419 characters, 112 have 559.
        assert_eq!(show(84), (419, 419));
        assert_eq!(show(112), (559, 420));
        assert_eq!(show(113), (560, 420));
    }

    /// A small deterministic generator (SplitMix64).
    struct Random(u64);

    impl Random {
        /// A number below `limit`.
        fn below(&mut self, limit: u64) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            (z ^ (z >> 31)) % limit
        }
    }

    /// The worth of the best choice of notes, found by trying all of them.
    fn best_worth(notes: &[(Duration, &Note)], end: Duration) -> (usize, usize, i64) {
        let worth = |choice: u32| {
            let picked: Vec<_> = (0..notes.len())
                .filter(|i| choice & (1 << i) != 0)
                .map(|i| notes[i])
                .collect();
            let fits = picked.windows(2).all(|w| w[0].0 + MIN_STAY <= w[1].0)
                && picked.last().is_none_or(|n| n.0 + MIN_STAY <= end);
            fits.then(|| worth_of(&picked))
        };
        (0..1 << notes.len()).filter_map(worth).max().unwrap()
    }

    fn worth_of(notes: &[(Duration, &Note)]) -> (usize, usize, i64) {
        (
            notes.len(),
            notes.iter().filter(|n| n.1.verified).count(),
            notes.iter().map(|n| n.1.votes.max(0)).sum(),
        )
    }

    #[test]
    fn entries_of_generated_songs_are_in_order() {
        let mut random = Random(7);
        let mut kinds = [0, 0];
        for round in 0..200 {
            let mut time = 0;
            let mut lines = Vec::new();
            for _ in 0..random.below(40) {
                time += match random.below(8) {
                    0 => 0,
                    1 => random.below(40_000),
                    _ => random.below(6_000),
                };
                let text = ["", "♪", "la", "la la", "la"][random.below(5) as usize];
                lines.push((time as f64 / 1000.0, text));
            }
            let lyrics = song(&lines);
            let mut notes: Vec<Note> = (0..random.below(11))
                .map(|_| {
                    let votes = random.below(30) as i64 - 5;
                    note(random.below(30) as usize, random.below(4) == 0, votes)
                })
                .collect();
            notes.sort_by_key(|n| n.line);
            let duration = match random.below(3) {
                0 => None,
                _ => Some((time + random.below(30_000)) as f64 / 1000.0 + 0.1),
            };
            let page = page(random.below(25) as usize, notes);
            let entries = entries(&page, Some(&lyrics), duration);

            for pair in entries.windows(2) {
                assert!(pair[0].until <= pair[1].from, "song {round}: {pair:?}");
            }
            for (i, entry) in entries.iter().enumerate() {
                assert!(entry.from < entry.until, "song {round}: {entry:?}");
                assert!(!entry.text.is_empty(), "song {round}: {entry:?}");
                assert_eq!(entry.until == END, i + 1 == entries.len(), "song {round}");
                let stay = if entry.kind == Kind::About { 4.0 } else { 5.0 };
                assert!(
                    entry.until - entry.from > stay - 1e-6,
                    "song {round}: {entry:?}"
                );
                kinds[usize::from(entry.kind == Kind::About)] += 1;
            }
            // Every piece of the About text goes on from the one before.
            let about = entries.iter().filter(|e| e.kind == Kind::About);
            let given: Vec<usize> = about.flat_map(sentences).collect();
            assert_eq!(given, (0..given.len()).collect::<Vec<_>>(), "song {round}");

            let sung = singers::sung(&lyrics);
            let timed: Vec<_> = page
                .notes
                .iter()
                .filter_map(|n| Some((sung.get(n.line)?.0?, n)))
                .collect();
            let end = duration.map_or(NEVER, Duration::from_secs_f64);
            let chosen = choose(&timed, end);
            assert_eq!(worth_of(&chosen), best_worth(&timed, end), "song {round}");
        }
        assert!(kinds.iter().all(|&k| k > 100), "{kinds:?}");
    }
}
