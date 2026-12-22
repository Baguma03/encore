//! Word-by-word comparison of lyrics from different sources: where a quoted fragment is in a
//! text, and which words of two versions of the same lyrics belong together.

use std::collections::HashMap;

use crate::artists::fold_letter;

/// Words of each side that [`align`] looks at; the rest of a longer text is ignored.
pub const MAX_WORDS: usize = 6000;

/// Fragments of up to this many words are looked up word for word: so few words are too weak
/// evidence for a place where some of them are missing.
const SHORT_FRAGMENT: usize = 5;

/// Whether a character belongs to a script written without spaces between words.
fn is_unspaced(c: char) -> bool {
    matches!(c as u32,
        0x2E80..=0x2FFF | 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF)
}

/// The words of `text` in a form that compares well: lowercase, without diacritics and
/// apostrophes ("Don't" is `dont`), split at everything that is not alphanumeric. Characters
/// of scripts written without spaces are words of their own.
pub fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    for c in text.to_lowercase().chars() {
        match c {
            '\'' | '’' | '‘' | '`' | '\u{300}'..='\u{36f}' => {}
            c if !c.is_alphanumeric() || is_unspaced(c) => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                if c.is_alphanumeric() {
                    words.push(c.to_string());
                }
            }
            c => match fold_letter(c) {
                Some(plain) => word.push_str(plain),
                None => word.push(c),
            },
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// `text` without its `(...)` and `[...]` groups, which hold ad-libs and headings. A bracket
/// without its counterpart stays, with the text after it.
pub fn without_brackets(text: &str) -> String {
    // What is kept so far, and the brackets open in it with their places.
    let mut out = String::with_capacity(text.len());
    let mut open: Vec<(char, usize)> = Vec::new();
    for c in text.chars() {
        let opening = match c {
            '(' | '[' => {
                open.push((c, out.len()));
                None
            }
            ')' => Some('('),
            ']' => Some('['),
            _ => None,
        };
        let group = opening.and_then(|o| open.iter().rposition(|&(b, _)| b == o));
        if let Some(group) = group {
            out.truncate(open[group].1);
            open.truncate(group);
        } else {
            out.push(c);
        }
    }
    out
}

/// A word prepared for comparing.
struct Letters {
    chars: Vec<char>,
    /// The letters that occur, each as one of 64 bits.
    set: u64,
}

impl Letters {
    fn new(word: &str) -> Self {
        let chars: Vec<char> = word.chars().collect();
        let set = chars.iter().fold(0, |set, &c| set | 1 << (c as u32 % 64));
        Self { chars, set }
    }

    /// Whether the words are equal or differ by a slip of spelling: one letter in words of 4
    /// or more, two in words of 7 or more.
    fn is_alike(&self, other: &Self) -> bool {
        let (a, b) = (&self.chars, &other.chars);
        let limit = match a.len().min(b.len()) {
            0..=3 => return a == b,
            4..=6 => 1,
            _ => 2,
        };
        // An edit takes away at most one letter and adds at most one, which rules out most
        // pairs without measuring them.
        a.len().abs_diff(b.len()) <= limit
            && (self.set ^ other.set).count_ones() as usize <= 2 * limit
            && edit_distance(a, b) <= limit
    }
}

/// Letters to change, add or remove to turn `a` into `b`.
fn edit_distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = i;
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let changed = diagonal + usize::from(x != y);
            diagonal = row[j + 1];
            row[j + 1] = changed.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

/// Numbers the distinct words: the number of each word, and the words by number.
fn number(words: &[String]) -> (Vec<usize>, Vec<Letters>) {
    let mut numbers: HashMap<&str, usize> = HashMap::new();
    let mut distinct = Vec::new();
    let ids = words
        .iter()
        .map(|word| {
            *numbers.entry(word).or_insert_with(|| {
                distinct.push(Letters::new(word));
                distinct.len() - 1
            })
        })
        .collect();
    (ids, distinct)
}

/// Which words of two texts are alike. Each pair of distinct words is compared once, however
/// often the words occur.
struct Alike {
    a: Vec<usize>,
    b: Vec<usize>,
    /// One row per distinct word of `a`, with a column per distinct word of `b`.
    table: Vec<bool>,
    columns: usize,
}

impl Alike {
    fn new(a: &[String], b: &[String]) -> Self {
        let (a, distinct_a) = number(a);
        let (b, distinct_b) = number(b);
        let table = distinct_a
            .iter()
            .flat_map(|x| distinct_b.iter().map(|y| x.is_alike(y)))
            .collect();
        Self {
            a,
            b,
            table,
            columns: distinct_b.len(),
        }
    }

    /// For word `i` of `a`, whether each word of `b` is alike.
    fn row(&self, i: usize) -> impl Iterator<Item = bool> + '_ {
        let start = self.a[i] * self.columns;
        let row = &self.table[start..start + self.columns];
        self.b.iter().map(move |&id| row[id])
    }

    fn get(&self, i: usize, j: usize) -> bool {
        self.table[self.a[i] * self.columns + self.b[j]]
    }
}

/// Where a fragment is in a text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    /// The first word of the text that belongs to a word of the fragment.
    pub start: usize,
    /// 1 when every word was found, less the share of different, missing and extra words.
    pub score: f32,
}

/// Finds `fragment` in `text`, both from [`words`]; `lines[i]` is the line the word `text[i]`
/// is in.
///
/// A fragment of 6 or more words may differ from the text in a quarter of its words, and the
/// first of several equally good places is taken. A shorter one must be there word for word,
/// with one slip of spelling allowed from 4 words on, and is not found when it occurs in
/// lines that read differently, since nothing tells which one is meant.
pub fn find(fragment: &[String], text: &[String], lines: &[usize]) -> Option<Found> {
    debug_assert_eq!(text.len(), lines.len());
    if fragment.is_empty() || text.is_empty() {
        None
    } else if fragment.len() <= SHORT_FRAGMENT {
        find_exact(fragment, text, lines)
    } else {
        find_similar(fragment, text)
    }
}

/// [`find`] for short fragments: consecutive words of the text.
fn find_exact(fragment: &[String], text: &[String], lines: &[usize]) -> Option<Found> {
    let n = fragment.len();
    let alike = Alike::new(fragment, text);
    let mut fewest = if n <= 3 { 0 } else { 1 };
    let mut places: Vec<usize> = Vec::new();
    for (start, window) in text.windows(n).enumerate() {
        if !(0..n).all(|i| alike.get(i, start + i)) {
            continue;
        }
        let inexact = fragment.iter().zip(window).filter(|(a, b)| a != b).count();
        if inexact < fewest {
            fewest = inexact;
            places.clear();
        }
        if inexact == fewest {
            places.push(start);
        }
    }

    // All words of the lines a place is in.
    let context = |start: usize| {
        let (first, last) = (lines[start], lines[start + n - 1]);
        let before = lines[..start].iter().rev().take_while(|&&l| l == first);
        let after = lines[start + n..].iter().take_while(|&&l| l == last);
        &text[start - before.count()..start + n + after.count()]
    };
    let (&start, others) = places.split_first()?;
    others
        .iter()
        .all(|&other| context(other) == context(start))
        .then_some(Found { start, score: 1.0 })
}

/// [`find`] for longer fragments: the edit distance over words between the fragment and any
/// stretch of the text.
fn find_similar(fragment: &[String], text: &[String]) -> Option<Found> {
    /// The cheapest way to a cell, and the first word of the text paired on it.
    #[derive(Clone, Copy)]
    struct Path {
        cost: usize,
        start: usize,
    }
    /// The start of a path without a pair. It is the highest, because the first pair of such a
    /// path is still ahead and so comes later than that of any other path.
    const UNPAIRED: usize = usize::MAX;

    impl Path {
        fn plus(self, cost: usize) -> Self {
            Self {
                cost: self.cost + cost,
                ..self
            }
        }

        /// The cheaper path; of equal ones the one that starts later, so that an extra word at
        /// the start of the fragment is not paired with one further up in the text.
        fn or(self, other: Self) -> Self {
            if (other.cost, UNPAIRED - other.start) < (self.cost, UNPAIRED - self.start) {
                other
            } else {
                self
            }
        }
    }

    let n = fragment.len();
    let alike = Alike::new(fragment, text);
    let fresh = Path {
        cost: 0,
        start: UNPAIRED,
    };
    let mut row = vec![fresh; text.len() + 1];
    for i in 0..n {
        let mut diagonal = row[0];
        row[0] = fresh.plus(i + 1);
        for (j, alike) in alike.row(i).enumerate() {
            let paired = if alike {
                Path {
                    start: diagonal.start.min(j),
                    ..diagonal
                }
            } else {
                diagonal.plus(1)
            };
            diagonal = row[j + 1];
            row[j + 1] = paired.or(diagonal.plus(1)).or(row[j].plus(1));
        }
    }

    // `min_by_key` keeps the first of equal places.
    let best = row.into_iter().min_by_key(|path| path.cost)?;
    // A score of at least 0.75.
    (4 * best.cost <= n).then(|| Found {
        start: best.start,
        score: 1.0 - best.cost as f32 / n as f32,
    })
}

/// Pairs the words of two versions of the same lyrics: indices into `a` and `b` of words that
/// are alike, ascending in both. Words only one side has are left out. Looks at the first
/// [`MAX_WORDS`] words of each side.
pub fn align(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    // Scores in half points: 2 for a pair, -1.5 for different words, -0.5 for a skipped word.
    const PAIR: i32 = 4;
    const DIFFERENT: i32 = -3;
    const SKIP: i32 = -1;
    // The step that leads to a cell.
    const BOTH: u8 = 0;
    const SKIP_A: u8 = 1;
    const SKIP_B: u8 = 2;

    let a = &a[..a.len().min(MAX_WORDS)];
    let b = &b[..b.len().min(MAX_WORDS)];
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 {
        return Vec::new();
    }
    let alike = Alike::new(a, b);

    // Skipping is free before the first and after the last word of either side, so the scores
    // start at 0 along both edges and carry over along the opposite ones.
    let mut steps = vec![BOTH; n * m];
    let mut above = vec![0; m + 1];
    let mut row = vec![0; m + 1];
    for (i, steps) in steps.chunks_exact_mut(m).enumerate() {
        let skip_b = if i + 1 == n { 0 } else { SKIP };
        for (j, (alike, step)) in alike.row(i).zip(steps).enumerate() {
            let skip_a = if j + 1 == m { 0 } else { SKIP };
            let mut best = above[j] + if alike { PAIR } else { DIFFERENT };
            for (score, way) in [(above[j + 1] + skip_a, SKIP_A), (row[j] + skip_b, SKIP_B)] {
                if score > best {
                    best = score;
                    *step = way;
                }
            }
            row[j + 1] = best;
        }
        std::mem::swap(&mut above, &mut row);
    }

    let mut pairs = Vec::new();
    let (mut i, mut j) = (n, m);
    while i > 0 && j > 0 {
        match steps[(i - 1) * m + j - 1] {
            SKIP_A => i -= 1,
            SKIP_B => j -= 1,
            _ => {
                i -= 1;
                j -= 1;
                if alike.get(i, j) {
                    pairs.push((i, j));
                }
            }
        }
    }
    pairs.reverse();
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSE: &str = "Paper boats are drifting under the old stone bridge\n\
        Lanterns lean toward the quiet harbour wall\n\
        My brother keeps a compass in his winter coat\n\
        It never points to anywhere at all";
    const CHORUS: &str = "Carry me over silver water\n\
        Carry me slowly back to shore";
    const UNRELATED: &str = "Engines humming on the freeway tonight\n\
        Neon signs keep flashing red and green\n\
        She counts her money at a corner table\n\
        Fastest driver this town has ever seen\n\
        Turn the radio up and roll those windows down\n\
        Nobody sleeps when we come around";

    /// The words of a text and the line of each.
    fn read(text: &str) -> (Vec<String>, Vec<usize>) {
        let mut all = (Vec::new(), Vec::new());
        for (i, line) in text.lines().enumerate() {
            for word in words(line) {
                all.0.push(word);
                all.1.push(i);
            }
        }
        all
    }

    fn find_in(fragment: &str, text: &str) -> Option<Found> {
        let (text, lines) = read(text);
        find(&words(fragment), &text, &lines)
    }

    /// The word a fragment was found at, with its line and the score.
    fn place(fragment: &str, text: &str) -> Option<(String, usize, f32)> {
        let (all, lines) = read(text);
        find_in(fragment, text).map(|f| (all[f.start].clone(), lines[f.start], f.score))
    }

    fn at(word: &str, line: usize, score: f32) -> Option<(String, usize, f32)> {
        Some((word.to_owned(), line, score))
    }

    fn alike(a: &str, b: &str) -> bool {
        let (a, b) = (Letters::new(a), Letters::new(b));
        assert_eq!(a.is_alike(&b), b.is_alike(&a));
        a.is_alike(&b)
    }

    fn identity(n: usize) -> Vec<(usize, usize)> {
        (0..n).map(|i| (i, i)).collect()
    }

    fn assert_ascending(pairs: &[(usize, usize)]) {
        assert!(pairs.windows(2).all(|p| p[0].0 < p[1].0 && p[0].1 < p[1].1));
    }

    #[test]
    fn words_drop_case_apostrophes_and_punctuation() {
        assert_eq!(
            words("Don't you’re ‘Cause rock`n"),
            ["dont", "youre", "cause", "rockn"]
        );
        assert_eq!(
            words("Well, WAIT -- half-light... (oh!) 99"),
            ["well", "wait", "half", "light", "oh", "99"]
        );
        assert!(words("").is_empty());
        assert!(words(" ' -- \n").is_empty());
    }

    #[test]
    fn words_fold_diacritics() {
        assert_eq!(words("Élan Straße œuvre"), ["elan", "strasse", "oeuvre"]);
        assert_eq!(words("E\u{301}lan nin\u{303}o"), ["elan", "nino"]);
        assert_eq!(words("Мост"), ["мост"]);
    }

    #[test]
    fn words_split_scripts_without_spaces() {
        assert_eq!(words("夜の川、go月"), ["夜", "の", "川", "go", "月"]);
        assert_eq!(words("다리 위"), ["다리", "위"]);
    }

    #[test]
    fn brackets_are_removed_in_groups() {
        assert_eq!(without_brackets("row (hey) on [x2] now"), "row  on  now");
        assert_eq!(without_brackets("row (a (b) [c] d) on"), "row  on");
        assert_eq!(without_brackets("row on"), "row on");
        assert_eq!(without_brackets(""), "");
    }

    #[test]
    fn unclosed_brackets_remove_nothing() {
        assert_eq!(without_brackets("row (hey on"), "row (hey on");
        assert_eq!(without_brackets("row hey) on]"), "row hey) on]");
        assert_eq!(without_brackets("row (hey] on"), "row (hey] on");
        assert_eq!(without_brackets("row (a (b) on"), "row (a  on");
        assert_eq!(without_brackets("row (a [b) on"), "row  on");
    }

    #[test]
    fn alike_words() {
        assert!(alike("oar", "oar"));
        assert!(alike("boat", "boot"));
        assert!(alike("boat", "boats"));
        assert!(alike("lantern", "lentarn"));
        assert!(alike("compasses", "compass"));
        assert!(alike("мост", "мест"));
    }

    #[test]
    fn different_words() {
        assert!(!alike("oar", "oat"));
        assert!(!alike("oar", "oars"));
        assert!(!alike("stone", "stand"));
        assert!(!alike("bridge", "brigde"));
        assert!(!alike("lantern", "lentorm"));
        assert!(!alike("drifting", "drifin"));
        assert!(!alike("water", "waterfall"));
    }

    #[test]
    fn finds_a_fragment_inside_a_line() {
        assert_eq!(
            place("drifting under the old stone bridge", VERSE),
            at("drifting", 0, 1.0)
        );
    }

    #[test]
    fn finds_a_fragment_over_several_lines() {
        assert_eq!(
            place("the quiet harbor wall / My brother keeps a compass", VERSE),
            at("the", 1, 1.0)
        );
    }

    #[test]
    fn finds_a_fragment_with_ad_libs() {
        // Extra words in the fragment.
        assert_eq!(
            place("My brother keeps (yeah) a compass in his coat", VERSE),
            at("my", 2, 1.0 - 2.0 / 9.0)
        );
        // Extra words in the text.
        assert_eq!(
            place(
                "Lanterns lean toward the quiet harbour wall",
                "Paper boats\nLanterns lean, hey, toward the quiet harbour wall"
            ),
            at("lanterns", 1, 1.0 - 1.0 / 7.0)
        );
    }

    #[test]
    fn a_repeated_chorus_gives_its_first_place() {
        let song = format!("{VERSE}\n{CHORUS}\n{VERSE}\n{CHORUS}");
        assert_eq!(place(CHORUS, &song), at("carry", 4, 1.0));
        assert_eq!(place("over silver water", &song), at("over", 4, 1.0));
        assert_eq!(place("slowly", &song), at("slowly", 5, 1.0));
    }

    #[test]
    fn the_better_of_two_places_wins() {
        let text = "one tall ship sailed past our open window\n\
            one tall ship sailed past our broken window";
        assert_eq!(
            place("tall ship sailed past our broken window", text),
            at("tall", 1, 1.0)
        );
    }

    #[test]
    fn a_long_fragment_needs_three_quarters_of_its_words() {
        // 2 of 9, 2 of 8 and 2 of 7 words differ.
        assert_eq!(
            place("paper xx are drifting under the xx stone bridge", VERSE),
            at("paper", 0, 1.0 - 2.0 / 9.0)
        );
        assert_eq!(
            place("paper xx are drifting under the xx stone", VERSE),
            at("paper", 0, 0.75)
        );
        assert_eq!(place("paper xx are drifting under the xx", VERSE), None);
        assert_eq!(place(UNRELATED, VERSE), None);
    }

    #[test]
    fn up_to_three_words_must_be_exact() {
        assert_eq!(place("old stone bridge", VERSE), at("old", 0, 1.0));
        assert_eq!(place("compass", VERSE), at("compass", 2, 1.0));
        assert_eq!(place("old stone bridges", VERSE), None);
        assert_eq!(place("compas", VERSE), None);
        assert_eq!(place("old bridge", VERSE), None);
    }

    #[test]
    fn four_and_five_words_may_have_one_slip() {
        assert_eq!(
            place("under the old stone bridges", VERSE),
            at("under", 0, 1.0)
        );
        assert_eq!(place("the old stone bridges", VERSE), at("the", 0, 1.0));
        assert_eq!(place("under the old stones bridges", VERSE), None);
        assert_eq!(place("under the old stone tower", VERSE), None);
        assert_eq!(place("under the stone bridge", VERSE), None);
    }

    #[test]
    fn a_short_fragment_in_different_lines_is_not_found() {
        let text = "we row until the morning light comes in\n\
            nobody saw us\n\
            they row until the morning light comes back";
        for fragment in [
            "row",
            "row until",
            "row until the",
            "row until the morning",
            "row until the morning light",
        ] {
            assert_eq!(find_in(fragment, text), None, "{fragment}");
        }
        assert_eq!(
            place("row until the morning light comes", text),
            at("row", 0, 1.0)
        );
        assert_eq!(
            place("they row until the morning", text),
            at("they", 2, 1.0)
        );
    }

    #[test]
    fn a_short_fragment_repeated_in_one_line_is_found() {
        assert_eq!(
            place("row on", "start here\nrow on row on"),
            at("row", 1, 1.0)
        );
    }

    #[test]
    fn an_exact_place_wins_over_an_earlier_alike_one() {
        let text = "under the old stone bridges we sang\n\
            under the old stone bridge we slept";
        assert_eq!(
            place("under the old stone bridge", text),
            at("under", 1, 1.0)
        );
    }

    #[test]
    fn an_extra_first_word_does_not_give_the_line_before() {
        let text = "hey now listen\nLanterns lean toward the quiet harbour wall";
        for extra in ["so", "hey", "now", "listening"] {
            assert_eq!(
                place(
                    &format!("{extra} lanterns lean toward the quiet harbour wall"),
                    text
                ),
                at("lanterns", 1, 1.0 - 1.0 / 8.0),
                "{extra}"
            );
        }
    }

    #[test]
    fn find_with_empty_and_long_fragments() {
        assert_eq!(find_in("", VERSE), None);
        assert_eq!(find_in("paper", ""), None);
        assert_eq!(find_in(VERSE, ""), None);
        assert_eq!(find_in("paper boats are", "paper boats"), None);
        assert_eq!(find_in(VERSE, "Paper boats are drifting"), None);
        // Longer than the text, with enough of it there.
        assert_eq!(
            place(
                "paper boats are drifting under the bridge oh",
                "paper boats are drifting under the bridge"
            ),
            at("paper", 0, 1.0 - 1.0 / 8.0)
        );
    }

    #[test]
    fn align_identical_texts() {
        let text = words(VERSE);
        assert_eq!(align(&text, &text), identity(text.len()));
    }

    #[test]
    fn align_skips_extra_words() {
        let text = words(CHORUS);
        let n = text.len();
        for at in [0, 4, n] {
            let mut longer = text.clone();
            longer.splice(at..at, words("humming quietly along"));
            let expected: Vec<_> = (0..n)
                .map(|i| (i, if i < at { i } else { i + 3 }))
                .collect();
            assert_eq!(align(&text, &longer), expected, "extra in b at {at}");
            let swapped: Vec<_> = expected.iter().map(|&(i, j)| (j, i)).collect();
            assert_eq!(align(&longer, &text), swapped, "extra in a at {at}");
        }
    }

    #[test]
    fn align_skips_any_number_of_words_around_a_match() {
        let around = words(UNRELATED);
        let one = words("lantern");
        let long = [&around[..], &one, &around].concat();
        assert_eq!(align(&one, &long), [(0, around.len())]);
        assert_eq!(align(&long, &one), [(around.len(), 0)]);
    }

    #[test]
    fn align_pairs_slips_but_not_other_words() {
        assert_eq!(
            align(
                &words("lanterns lean toward the harbour wall"),
                &words("lantern lean against the harbor wall")
            ),
            [(0, 0), (1, 1), (3, 3), (4, 4), (5, 5)]
        );
    }

    #[test]
    fn align_keeps_a_repeated_chorus_in_order() {
        let song = format!("{CHORUS}\n{VERSE}\n{CHORUS}\n{UNRELATED}\n{CHORUS}");
        let song = words(&song);
        assert_eq!(align(&song, &song), identity(song.len()));

        // The second chorus is missing on one side.
        let shorter = words(&format!("{CHORUS}\n{VERSE}\n{UNRELATED}\n{CHORUS}"));
        let pairs = align(&shorter, &song);
        let (head, chorus) = (
            words(CHORUS).len() + words(VERSE).len(),
            words(CHORUS).len(),
        );
        let expected: Vec<_> = (0..shorter.len())
            .map(|i| (i, if i < head { i } else { i + chorus }))
            .collect();
        assert_eq!(pairs, expected);
    }

    #[test]
    fn align_pairs_little_of_unrelated_texts() {
        let (a, b) = (words(&format!("{VERSE}\n{CHORUS}")), words(UNRELATED));
        for (a, b) in [(&a, &b), (&b, &a)] {
            let pairs = align(a, b);
            assert_ascending(&pairs);
            assert!(pairs.len() * 10 < a.len().min(b.len()), "{pairs:?}");
        }
    }

    #[test]
    fn align_empty_texts() {
        let text = words(CHORUS);
        assert!(align(&[], &[]).is_empty());
        assert!(align(&text, &[]).is_empty());
        assert!(align(&[], &text).is_empty());
    }

    /// `n` words picked from `vocabulary` invented ones, the same for the same seed.
    fn babble(n: usize, vocabulary: u64, mut seed: u64) -> Vec<String> {
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        (0..n)
            .map(|_| {
                let mut x = (next() % vocabulary + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                let letters = 3 + x % 7;
                (0..letters)
                    .map(|_| {
                        x = x.rotate_left(11).wrapping_mul(0xD6E8_FEB8_6659_FD93);
                        char::from(b'a' + (x >> 32) as u8 % 26)
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn align_ascends_in_both_texts() {
        // Few distinct words, so that many pairings compete.
        for seed in 1..40 {
            let (a, b) = (babble(90, 12, seed), babble(70, 12, seed + 100));
            let pairs = align(&a, &b);
            assert!(!pairs.is_empty());
            assert_ascending(&pairs);
            let same = Alike::new(&a, &b);
            assert!(pairs.iter().all(|&(i, j)| same.get(i, j)));
        }
    }

    #[test]
    fn align_cuts_long_texts() {
        let long = babble(MAX_WORDS + 50, 300, 7);
        let few = &long[..40];
        assert_eq!(align(few, &long).len(), few.len());
        // The words past the limit are not looked at.
        let mut a = vec!["aaaa".to_owned(); MAX_WORDS];
        a.push("lantern".to_owned());
        assert!(align(&a, &words("lantern")).is_empty());
        assert!(align(&words("lantern"), &a).is_empty());
        assert_eq!(align(&a[1..], &words("lantern")), [(MAX_WORDS - 1, 0)]);
    }

    #[test]
    #[ignore = "prints a timing, for a release build"]
    fn align_speed() {
        for vocabulary in [400, 1_000_000] {
            // Two versions of a text that differ in every seventh word.
            let (a, mut b) = (babble(1600, vocabulary, 3), babble(1600, vocabulary, 4));
            for (i, word) in b.iter_mut().enumerate().filter(|(i, _)| i % 7 != 0) {
                word.clone_from(&a[i]);
            }
            let distinct = number(&a).1.len();
            let start = std::time::Instant::now();
            let pairs = align(&a, &b).len();
            println!(
                "1600 with 1600 words, {distinct} distinct: {pairs} pairs in {:.1?}",
                start.elapsed()
            );
        }
    }
}
