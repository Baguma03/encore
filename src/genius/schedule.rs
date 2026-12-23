//! When a song's page shows which text: annotations from when the lines they explain are sung,
//! and the About text before the first one and once an annotation has been read. Each text
//! stays for as long as it takes to read.

use std::time::Duration;

use super::{text, Note, Page, Paragraph};
use crate::lyrics::{singers, Lyrics};

/// How long a text stays at least, however short it is.
const MIN_STAY: Duration = Duration::from_secs(5);
/// Shortest time for which the About text goes on after an annotation.
const MIN_RETURN: Duration = Duration::from_secs(8);
/// A time that never comes: the end when nothing ends an entry, or of a song of unknown
/// duration.
const NEVER: Duration = Duration::MAX;

/// Characters read in a second.
const READING_SPEED: u32 = 18;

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
/// For the About text after an annotation.
const RETURN_ROOM: Room = Room {
    min: 0.0,
    ..ABOUT_ROOM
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

/// How long it takes to read `text`, at least [`MIN_STAY`].
fn reading_time(text: &[Paragraph]) -> Duration {
    let sentences = text.iter().flatten();
    // One more for the space after each sentence but the last.
    let characters: usize = sentences.map(|s| s.chars().count() + 1).sum();
    let characters = u32::try_from(characters.saturating_sub(1)).unwrap_or(u32::MAX);
    (Duration::from_secs(1) * characters / READING_SPEED).max(MIN_STAY)
}

/// The sentences from number `from` on that can be read in `time`, within what `room` allows,
/// and the number of the sentence to go on with. No time gives the shortest piece there is.
///
/// A piece is longer than its budget only when it is a single sentence, which is then in every
/// piece from there. So with `time` for the shortest piece, any piece can be read in it.
fn piece(
    paragraphs: &[Paragraph],
    from: usize,
    time: Duration,
    room: &Room,
) -> (Vec<Paragraph>, usize) {
    let budget = time.as_secs_f64() * f64::from(READING_SPEED);
    let budget = budget.clamp(room.min, room.max) as usize;
    text::excerpt(paragraphs, from, budget, room.hard)
}

/// A note at the time of its line.
#[derive(Clone, Copy, Debug)]
struct Timed<'a> {
    from: Duration,
    /// When its shortest text has been read.
    read: Duration,
    note: &'a Note,
}

impl<'a> Timed<'a> {
    fn new(from: Duration, note: &'a Note) -> Self {
        let (text, _) = piece(&note.text, 0, Duration::ZERO, &NOTE_ROOM);
        Self {
            from,
            read: from.saturating_add(reading_time(&text)),
            note,
        }
    }
}

/// The best of all choices of notes in which each one can be read before the next and before
/// `end`: the one with the most notes, then the most verified ones, then the most votes, then
/// the earliest notes. Notes and choice are in the order of their times.
fn choose<'a>(notes: &[Timed<'a>], end: Duration) -> Vec<Timed<'a>> {
    /// A choice among the notes from some note on: its number of notes, of verified ones and
    /// of votes, and its first note. The rest is the best choice from when that one is read.
    #[derive(Clone, Copy)]
    struct Choice {
        worth: (usize, usize, i64),
        first: usize,
    }

    let after = |timed: &Timed| notes.partition_point(|n| n.from < timed.read);
    // For each note, the best choice among it and the later ones. The extra one is empty.
    let mut best: Vec<Option<Choice>> = vec![None; notes.len() + 1];
    for (i, timed) in notes.iter().enumerate().rev() {
        best[i] = best[i + 1];
        if timed.read > end {
            continue;
        }
        let (count, verified, votes) = best[after(timed)].map_or((0, 0, 0), |c| c.worth);
        let worth = (
            count + 1,
            verified + usize::from(timed.note.verified),
            votes.saturating_add(timed.note.votes.max(0)),
        );
        // On a tie the earlier note is taken.
        if best[i].is_none_or(|c| worth >= c.worth) {
            best[i] = Some(Choice { worth, first: i });
        }
    }

    let mut chosen = Vec::new();
    let mut next = best[0];
    while let Some(choice) = next {
        let timed = notes[choice.first];
        chosen.push(timed);
        next = best[after(&timed)];
    }
    chosen
}

/// What `page` shows during a song, in order and without overlaps. `duration` is the song's
/// length in seconds.
///
/// The About text opens the song, and annotations on lines sung before it can be read are left
/// out. The others appear with their lines. An annotation stays until the next one, or gives
/// way to the About text, which goes on where it stopped, when it has been read and there is
/// time to read more. Without synced lyrics the About text is the only entry.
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

    let (opening, _) = piece(&page.about, 0, Duration::ZERO, &ABOUT_ROOM);
    let start = if opening.is_empty() {
        Duration::ZERO
    } else {
        reading_time(&opening)
    };
    let sung = singers::sung(lyrics);
    let mut notes: Vec<Timed> = page
        .notes
        .iter()
        .filter_map(|note| Some(Timed::new(sung.get(note.line)?.0?, note)))
        .filter(|timed| timed.from >= start)
        .collect();
    notes.sort_by_key(|timed| timed.from);
    let chosen = choose(&notes, end);

    let mut entries = Vec::new();
    let first = chosen.first().map_or(NEVER, |timed| timed.from);
    // The sentence that the About text goes on with.
    let (opening, mut sentence) = piece(&page.about, 0, first, &ABOUT_ROOM);
    if !opening.is_empty() {
        entries.push(Entry {
            from: 0.0,
            until: seconds(first),
            kind: Kind::About,
            text: opening,
        });
    }
    for (i, &Timed { from, note, .. }) in chosen.iter().enumerate() {
        let next = chosen.get(i + 1).map(|timed| timed.from);
        let limit = next.unwrap_or(end);
        let next = seconds(next.unwrap_or(NEVER));
        let (text, _) = piece(&note.text, 0, limit.saturating_sub(from), &NOTE_ROOM);
        let read = from.saturating_add(reading_time(&text));
        let left = limit.saturating_sub(read);
        let (about, after) = piece(&page.about, sentence, left, &RETURN_ROOM);
        let goes_on = left >= MIN_RETURN && !about.is_empty() && reading_time(&about) <= left;
        entries.push(Entry {
            from: seconds(from),
            until: if goes_on { seconds(read) } else { next },
            kind: Kind::Note {
                lemma: note.lemma.clone(),
            },
            text,
        });
        if goes_on {
            sentence = after;
            entries.push(Entry {
                from: seconds(read),
                until: next,
                kind: Kind::About,
                text: about,
            });
        }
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

    /// A sentence of `length` characters that starts with its number, without a space.
    fn sentence(number: usize, length: usize) -> String {
        format!("{number:03}{}.", "x".repeat(length - 4))
    }

    /// A paragraph with sentences of these lengths.
    fn text_of(lengths: &[usize]) -> Vec<Paragraph> {
        let sentences = lengths.iter().enumerate();
        vec![sentences.map(|(i, &length)| sentence(i, length)).collect()]
    }

    /// A note with sentences of these lengths.
    fn note_of(line: usize, lengths: &[usize]) -> Note {
        Note {
            text: text_of(lengths),
            ..note(line, false, 0)
        }
    }

    fn plain_notes(lines: std::ops::Range<usize>) -> Vec<Note> {
        lines.map(|line| note(line, false, 0)).collect()
    }

    /// A page whose About text has `about` sentences of 100 characters.
    fn page(about: usize, notes: Vec<Note>) -> Page {
        Page {
            id: 1,
            url: None,
            about: (0..about).map(|i| vec![sentence(i, 100)]).collect(),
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

    /// The characters of a text with a space between its sentences.
    fn length(text: &[Paragraph]) -> usize {
        text.concat().join(" ").chars().count()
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
    fn a_long_note_needs_more_time() {
        // Of 270 characters, 60, and 140 in the two sentences that are always shown.
        for (lengths, just_enough, too_little) in [
            (&[270, 60][..], 15.0, 14.9),
            (&[60, 270], 5.0, 4.9),
            (&[70, 69, 100], 7.8, 7.7),
        ] {
            let notes = [note_of(0, lengths), note_of(1, &[60])];
            let next = |need: f64| chosen(&[1.0, 1.0 + need], notes.to_vec());
            assert_eq!(next(just_enough), ["0", "1"], "{lengths:?}");
            assert_eq!(next(too_little), ["0"], "{lengths:?}");

            let page = page(0, notes[..1].to_vec());
            let end = |need: f64| entries(&page, Some(&sung_at(&[1.0])), Some(1.0 + need)).len();
            assert_eq!(end(just_enough), 1, "{lengths:?}");
            assert_eq!(end(too_little), 0, "{lengths:?}");
        }
    }

    #[test]
    fn more_short_notes_beat_a_long_one() {
        let long = Note {
            verified: true,
            votes: 900,
            ..note_of(0, &[270])
        };
        let notes = vec![long, note(1, false, 0), note(2, false, 0)];
        assert_eq!(chosen(&[1.0, 3.0, 8.0], notes.clone()), ["1", "2"]);
        assert_eq!(chosen(&[1.0, 3.0, 7.0], notes), ["0"]);
    }

    #[test]
    fn about_is_read_before_the_first_note() {
        let show = |about: &[usize], times: &[f64]| {
            let page = Page {
                about: text_of(about),
                ..page(0, plain_notes(0..times.len()))
            };
            entries(&page, Some(&sung_at(times)), None)
        };
        // 300 characters take 16.67 s.
        assert_eq!(
            shown(&show(&[99, 99, 100], &[4.0, 16.6, 16.7, 30.0])),
            [(0.0, 16.7, "About"), (16.7, 30.0, "2"), (30.0, END, "3")]
        );
        assert_eq!(
            shown(&show(&[60], &[4.9, 5.0, 10.0])),
            [(0.0, 5.0, "About"), (5.0, 10.0, "1"), (10.0, END, "2")]
        );
        // The first line at the very start.
        assert_eq!(
            shown(&show(&[60], &[0.0, 7.0])),
            [(0.0, 7.0, "About"), (7.0, END, "1")]
        );
        assert_eq!(
            shown(&show(&[], &[0.0, 7.0])),
            [(0.0, 7.0, "0"), (7.0, END, "1")]
        );
        // All notes come too early.
        assert_eq!(
            shown(&show(&[300], &[4.0, 10.0, 16.0])),
            [(0.0, END, "About")]
        );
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

    /// The entries before `next` for a page with a note at 12 s and one at `next`. Two of the
    /// `about` sentences are in the opening.
    fn after_note(about: usize, next: f64) -> Vec<Entry> {
        let lyrics = sung_at(&[12.0, next]);
        let mut entries = entries(&page(about, plain_notes(0..2)), Some(&lyrics), None);
        entries.retain(|e| e.from < next);
        entries
    }

    #[test]
    fn about_goes_on_when_a_note_has_been_read() {
        let entries = after_note(9, 42.0);
        assert_eq!(
            shown(&entries),
            [
                (0.0, 12.0, "About"),
                (12.0, 17.0, "0"),
                (17.0, 42.0, "About")
            ]
        );
        assert_eq!(sentences(&entries[0]), [0, 1]);
        // 450 characters can be read in 25 s.
        assert_eq!(sentences(&entries[2]), [2, 3, 4, 5]);

        // 8 s must be left.
        assert_eq!(
            shown(&after_note(9, 25.0))[1..],
            [(12.0, 17.0, "0"), (17.0, 25.0, "About")]
        );
        assert_eq!(shown(&after_note(9, 24.9))[1..], [(12.0, 24.9, "0")]);
        // Nothing is left of the About text.
        assert_eq!(shown(&after_note(2, 42.0))[1..], [(12.0, 42.0, "0")]);
    }

    #[test]
    fn about_goes_on_until_the_end() {
        let lyrics = sung_at(&[12.0]);
        let show = |about, duration| {
            let mut entries = entries(&page(about, plain_notes(0..1)), Some(&lyrics), duration);
            entries.remove(0);
            entries
        };
        let with_about = [(12.0, 17.0, "0"), (17.0, END, "About")];
        let known = show(9, Some(25.0));
        assert_eq!(shown(&known), with_about);
        assert_eq!(sentences(&known[1]), [2]);
        assert_eq!(shown(&show(9, Some(24.9))), [(12.0, END, "0")]);

        let unknown = show(9, None);
        assert_eq!(shown(&unknown), with_about);
        assert_eq!(sentences(&unknown[1]), [2, 3, 4, 5, 6]);
        assert_eq!(shown(&show(2, None)), [(12.0, END, "0")]);
    }

    #[test]
    fn a_long_note_is_read_before_about_goes_on() {
        let page = page(9, vec![note_of(0, &[100, 100, 100, 100])]);
        let entries = entries(&page, Some(&sung_at(&[12.0])), Some(100.0));
        // Three sentences of the note fit, 302 characters.
        assert_eq!(length(&entries[1].text), 302);
        assert!((entries[1].until - (12.0 + 302.0 / 18.0)).abs() < 1e-6);
        assert_eq!(entries[2].kind, Kind::About);
    }

    #[test]
    fn a_sentence_waits_for_enough_time() {
        // The second sentence of the About text takes 11.1 s.
        let page = Page {
            about: text_of(&[300, 200, 100]),
            ..page(0, plain_notes(0..3))
        };
        let show = |second| entries(&page, Some(&sung_at(&[20.0, second, 80.0])), Some(86.0));
        let late = show(36.1);
        assert_eq!(
            shown(&late),
            [
                (0.0, 20.0, "About"),
                (20.0, 36.1, "0"),
                (36.1, 41.1, "1"),
                (41.1, 80.0, "About"),
                (80.0, END, "2")
            ]
        );
        assert_eq!(sentences(&late[3]), [1, 2]);
        let early = show(36.2);
        assert_eq!(
            shown(&early)[1..3],
            [(20.0, 25.0, "0"), (25.0, 36.2, "About")]
        );
        assert_eq!(sentences(&early[2]), [1]);
    }

    #[test]
    fn gaps_in_the_lyrics_do_not_matter() {
        let with_gaps = song(&[
            (12.0, "la"),
            (13.0, ""),
            (30.0, "♪"),
            (42.0, "la"),
            (43.0, ""),
        ]);
        let show = |lyrics| entries(&page(9, plain_notes(0..2)), Some(lyrics), Some(60.0));
        assert_eq!(show(&with_gaps), show(&sung_at(&[12.0, 42.0])));
    }

    #[test]
    fn texts_are_sized_for_their_time() {
        let long = |line| note_of(line, &[9; 50]);
        let show = |seconds: f64| {
            let lyrics = sung_at(&[1.0, 1.0 + seconds]);
            let entries = entries(&page(0, vec![long(0), long(1)]), Some(&lyrics), None);
            length(&entries[0].text)
        };
        // Sentences of 9 characters and a space fill a multiple of 10, less one.
        assert_eq!(show(7.8), 139);
        assert_eq!(show(10.0), 179);
        assert_eq!(show(15.0), 269);
        assert_eq!(show(20.0), 319);

        let about = |seconds: f64| {
            let page = Page {
                about: text_of(&[9; 150]),
                ..page(0, plain_notes(0..1))
            };
            length(&entries(&page, Some(&sung_at(&[seconds])), None)[0].text)
        };
        assert_eq!(about(16.7), 299);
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
            let entries = entries(&page, Some(&sung_at(&[40.0])), None);
            let length = |e: &Entry| length(&e.text);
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

        /// Lengths of `count` sentences, some of them of up to `longest` characters.
        fn lengths(&mut self, count: u64, longest: u64) -> Vec<usize> {
            let mut length = || {
                let limit = [150, 150, 150, 150, longest][self.below(5) as usize];
                10 + self.below(limit - 9) as usize
            };
            (0..count).map(|_| length()).collect()
        }
    }

    /// The seconds it takes to read `text`.
    fn time_to_read(text: &[Paragraph]) -> f64 {
        (length(text) as f64 / 18.0).max(5.0)
    }

    /// The worth of the best choice of notes, found by trying all of them.
    fn best_worth(notes: &[Timed], end: f64) -> (usize, usize, i64) {
        let from = |timed: &Timed| timed.from.as_secs_f64();
        let read = |timed: &Timed| {
            let (shortest, _) = text::excerpt(&timed.note.text, 0, 140, 420);
            from(timed) + time_to_read(&shortest) - 1e-7
        };
        let worth = |choice: u32| {
            let picked: Vec<_> = (0..notes.len())
                .filter(|i| choice & (1 << i) != 0)
                .map(|i| notes[i])
                .collect();
            let fits = picked.windows(2).all(|w| read(&w[0]) <= from(&w[1]))
                && picked.last().is_none_or(|n| read(n) <= end);
            fits.then(|| worth_of(&picked))
        };
        (0..1 << notes.len()).filter_map(worth).max().unwrap()
    }

    fn worth_of(notes: &[Timed]) -> (usize, usize, i64) {
        (
            notes.len(),
            notes.iter().filter(|n| n.note.verified).count(),
            notes.iter().map(|n| n.note.votes.max(0)).sum(),
        )
    }

    #[test]
    fn entries_of_generated_songs_are_in_order() {
        let mut random = Random(7);
        // Entries with a note, with the opening About text, and with a later piece of it.
        let mut kinds = [0; 3];
        for round in 0..400 {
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
                    let count = 1 + random.below(4);
                    let lengths = random.lengths(count, 500);
                    Note {
                        text: text_of(&lengths),
                        ..note(random.below(30) as usize, random.below(4) == 0, votes)
                    }
                })
                .collect();
            notes.sort_by_key(|n| n.line);
            let duration = match random.below(3) {
                0 => None,
                _ => Some((time + random.below(30_000)) as f64 / 1000.0 + 0.1),
            };
            let count = random.below(25);
            let about = random.lengths(count, 700);
            let page = Page {
                about: text_of(&about),
                ..page(0, notes)
            };
            let entries = entries(&page, Some(&lyrics), duration);

            for pair in entries.windows(2) {
                assert_eq!(pair[0].until, pair[1].from, "song {round}: {pair:?}");
            }
            for (i, entry) in entries.iter().enumerate() {
                assert!(!entry.text.is_empty(), "song {round}: {entry:?}");
                assert_eq!(entry.until == END, i + 1 == entries.len(), "song {round}");
                // The song can end while its opening is being read, but not later texts.
                let is_opening = i == 0 && entry.kind == Kind::About;
                let until = match duration {
                    Some(end) if !is_opening => entry.until.min(end),
                    _ => entry.until,
                };
                assert!(
                    until - entry.from > time_to_read(&entry.text) - 1e-6,
                    "song {round}: {entry:?}"
                );
                kinds[match entry.kind {
                    Kind::Note { .. } => 0,
                    Kind::About if is_opening => 1,
                    Kind::About => 2,
                }] += 1;
            }
            // Every piece of the About text goes on from the one before.
            let about = entries.iter().filter(|e| e.kind == Kind::About);
            let given: Vec<usize> = about.flat_map(sentences).collect();
            assert_eq!(given, (0..given.len()).collect::<Vec<_>>(), "song {round}");

            let sung = singers::sung(&lyrics);
            let timed: Vec<_> = page
                .notes
                .iter()
                .filter_map(|n| Some(Timed::new(sung.get(n.line)?.0?, n)))
                .collect();
            let end = duration.map_or(NEVER, Duration::from_secs_f64);
            let chosen = choose(&timed, end);
            assert_eq!(
                worth_of(&chosen),
                best_worth(&timed, seconds(end)),
                "song {round}"
            );
        }
        assert!(kinds.iter().all(|&k| k > 100), "{kinds:?}");
    }
}
