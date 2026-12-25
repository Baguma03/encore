//! Who sings which line of a song: performer names from the headings of pasted lyrics
//! (`[Verse 1: Name]`), placed on the song's own synced lyrics by comparing the words.
//!
//! They are stored in the manual lyrics folder as `<key>.performers.json`, where `<key>` is
//! [`cache_key`](super::sources::cache_key): line numbers with names, and a fingerprint of the
//! lyrics they belong to. The pasted text is not stored.

use std::fmt;
use std::fs;
use std::io;
use std::ops::Range;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::align::{self, MAX_WORDS};
use super::manual::{path, remove_if_present};
use super::{Lyrics, SongKey};

/// Bytes of pasted text that are looked at; more is not the lyrics of one song.
const MAX_PASTED: usize = 100_000;
/// Characters of a performer's name; a longer one is some other note.
const MAX_NAME: usize = 80;
/// Lines in a row without a counterpart in the pasted text that take the name next to them.
/// More of them are a part of the song that the pasted text lacks.
const MAX_UNPLACED: usize = 3;
/// Lines with the same time that are taken for one line in several forms: the words, how they
/// are read and what they mean. Where more lines share a time, the times say nothing.
const MAX_TOGETHER: usize = 3;
/// First words of bracketed labels that hold something else than a performer after the colon:
/// numbered parts, credits, notes on the page, and the tags of LRC files (`[ar:...]`).
const NOT_PERFORMERS: [&str; 27] = [
    "part",
    "pt",
    "act",
    "chapter",
    "scene",
    "movement",
    "disc",
    "produced",
    "producer",
    "prod",
    "written",
    "directed",
    "sample",
    "samples",
    "video",
    "language",
    "text",
    "translation",
    "ar",
    "al",
    "ti",
    "au",
    "by",
    "re",
    "ve",
    "length",
    "offset",
];
/// Words that stand in a heading where the performer would be, but name nobody.
const REMARKS: [&str; 3] = ["repeat", "unknown", "spoken"];

/// Who sings which lines of a song's synced lyrics.
///
/// Lines are counted as [`sung`] lists them.
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct Singers {
    /// [`fingerprint`] of the lyrics.
    lyrics: u64,
    /// In ascending order from line 0; neighbours have different names, and at least one has
    /// a name.
    runs: Vec<Run>,
}

/// Lines in a row with the same performer.
#[derive(Clone, Debug, PartialEq, Hash)]
struct Run {
    /// The first line; the run lasts until the next one starts.
    line: usize,
    /// None: the song's artist.
    name: Option<String>,
}

/// Why pasted lyrics give no performers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteError {
    /// The song's lyrics are plain text.
    NotSynced,
    TooLong,
    NoHeadings,
    NoNames,
    /// The pasted words are not those of the song's lyrics.
    OtherSong,
}

impl fmt::Display for PasteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PasteError::NotSynced => "These lyrics have no times",
            PasteError::TooLong => "The pasted text is too long",
            PasteError::NoHeadings => "No headings like [Verse 1: Name] in the pasted text",
            PasteError::NoNames => "The headings name no performers",
            PasteError::OtherSong => "The pasted lyrics are not this song's",
        })
    }
}

/// The lines that hold a word, with their times when the lyrics are synced. Gaps and lines
/// such as "♪" are left out, so line numbers do not depend on them.
pub fn sung(lyrics: &Lyrics) -> Vec<(Option<Duration>, &str)> {
    let lines: Vec<(Option<Duration>, &str)> = match lyrics {
        Lyrics::Synced(lines) => lines
            .iter()
            .map(|l| (Some(l.time), l.text.as_str()))
            .collect(),
        Lyrics::Plain(lines) => lines.iter().map(|l| (None, l.as_str())).collect(),
    };
    lines
        .into_iter()
        .filter(|(_, text)| !align::words(text).is_empty())
        .collect()
}

/// Identifies the words of the [`sung`] lines and how they are split into lines: 64-bit
/// FNV-1a, which gives the same value in every build. Times and spelling variants that
/// [`align::words`] evens out do not matter.
pub fn fingerprint(lyrics: &Lyrics) -> u64 {
    // Bytes that do not occur in UTF-8.
    const END_OF_WORD: u8 = 0xFE;
    const END_OF_LINE: u8 = 0xFF;

    let mut hash: u64 = 0xCBF2_9CE4_8422_2325;
    let mut add = |byte: u8| hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3);
    for (_, text) in sung(lyrics) {
        for word in align::words(text) {
            word.bytes().for_each(&mut add);
            add(END_OF_WORD);
        }
        add(END_OF_LINE);
    }
    hash
}

/// Characters that take no room: zero-width spaces and marks for the direction of writing.
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'
        | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

/// Characters that end a line or have no place in one.
fn is_control(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// The text between the brackets of a line that is one `[...]` group with a letter in it.
/// `[?]` and `[...]` stand for words nobody could make out and are no headings.
fn heading(line: &str) -> Option<&str> {
    let inner = line.trim().strip_prefix('[')?.strip_suffix(']')?;
    let mut depth = 0;
    for c in inner.chars() {
        match c {
            '[' => depth += 1,
            // The first group ends before the end of the line.
            ']' if depth == 0 => return None,
            ']' => depth -= 1,
            _ => {}
        }
    }
    (depth == 0 && inner.chars().any(char::is_alphabetic)).then_some(inner)
}

/// The performer a heading names: what follows its first colon.
fn performer(heading: &str) -> Option<String> {
    let (label, name) = heading.split_once([':', '：'])?;
    let label = align::words(label);
    if label
        .first()
        .is_some_and(|word| NOT_PERFORMERS.contains(&word.as_str()))
    {
        return None;
    }
    let name = name.replace(is_control, " ");
    let name = name.trim();
    (is_name(name) && !is_remark(name)).then(|| name.to_owned())
}

/// Whether `name` is no performer but a placeholder or a remark: it holds no word ("?"), or
/// nothing but words such as "unknown" and counts such as "x2".
fn is_remark(name: &str) -> bool {
    let is_count = |word: &str| {
        let number = word.strip_prefix('x').or_else(|| word.strip_suffix('x'));
        number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    let mut rest = align::words(&name.replace('×', "x"));
    rest.retain(|word| !REMARKS.contains(&word.as_str()) && !is_count(word));
    // A count can be written with a space, like "x 2".
    rest.is_empty() || is_count(&rest.concat())
}

/// Whether `name` can be shown as a performer: one line of a sensible length.
fn is_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= MAX_NAME && !name.contains(is_control)
}

/// Pasted lyrics cut into sections at their headings.
struct Pasted {
    /// The performer of each section. The first section is the text before the first heading.
    names: Vec<Option<String>>,
    words: Vec<String>,
    /// The section of each word.
    sections: Vec<usize>,
}

impl Pasted {
    fn read(text: &str) -> Self {
        let text = text.replace(is_invisible, "");
        let mut pasted = Self {
            names: vec![None],
            words: Vec::new(),
            sections: Vec::new(),
        };
        for line in text.split(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}']) {
            if let Some(heading) = heading(line) {
                pasted.names.push(performer(heading));
            } else {
                pasted.words.extend(align::words(line));
                pasted
                    .sections
                    .resize(pasted.words.len(), pasted.names.len() - 1);
            }
        }
        pasted
    }
}

/// The section most of a line's paired words are in, the earlier of equal ones. None when
/// fewer than half of the line's `words` are paired: a single common word can be paired with a
/// section that does not hold the line.
fn section_of_line(words: usize, paired: &[usize]) -> Option<usize> {
    if words == 0 || paired.len() * 2 < words {
        return None;
    }
    let count = |section: usize| paired.iter().filter(|&&s| s == section).count();
    // Pairs ascend, so the earlier section comes first; only a larger count replaces it.
    paired.iter().copied().reduce(|best, section| {
        if count(section) > count(best) {
            section
        } else {
            best
        }
    })
}

/// The [`sung`] lines divided into those that are sung together: a line, or up to
/// [`MAX_TOGETHER`] lines with the same time, such as a line and its translation.
fn together(times: &[Option<Duration>]) -> Vec<Range<usize>> {
    let mut groups = Vec::new();
    let mut start = 0;
    for same in times.chunk_by(|a, b| a == b) {
        let end = start + same.len();
        if same.len() <= MAX_TOGETHER {
            groups.push(start..end);
        } else {
            groups.extend((start..end).map(|line| line..line + 1));
        }
        start = end;
    }
    groups
}

/// The line of a group with the largest share of paired words; of equal ones the longest, and
/// of these the first. `paired` and `lengths` are the paired words and all words of each line.
fn best_paired(group: Range<usize>, paired: &[usize], lengths: &[usize]) -> Option<usize> {
    group.reduce(|best, line| {
        // The shares as fractions with the same denominator.
        let (share, best_share) = (paired[line] * lengths[best], paired[best] * lengths[line]);
        if (share, lengths[line]) > (best_share, lengths[best]) {
            line
        } else {
            best
        }
    })
}

/// Whether so many of `all` words are paired that two texts are the same song.
fn is_enough(paired: usize, all: usize) -> bool {
    all > 0 && paired * 10 >= all * 6
}

/// The words of the lines `chosen` from the [`sung`] ones, and for each word the place of its
/// line in `chosen`.
fn words_of(chosen: &[usize], sung: &[Vec<String>]) -> (Vec<String>, Vec<usize>) {
    let words = |(at, &line): (usize, &usize)| sung[line].iter().map(move |w| (w.clone(), at));
    chosen.iter().enumerate().flat_map(words).unzip()
}

/// Moves the end of a section up to the lines it follows on, where [`align::align`] has paired
/// it further down.
///
/// When the pasted text lacks a part of the song that ends in the same words as the section
/// before it, both places are equally good for these words. Paired with the lower one, they
/// would make the whole part look like lines of the section. So where whole lines are between
/// two pairs of a section, the rest of the section is compared with the words right after the
/// first pair, and is paired there if at least half as many words match.
fn close_gaps(
    pairs: &mut Vec<(usize, usize)>,
    words: &[String],
    sections: &[usize],
    timed: &[String],
    lines: &[usize],
) {
    let mut k = 0;
    while k + 1 < pairs.len() {
        let ((i, j), (next_i, next_j)) = (pairs[k], pairs[k + 1]);
        k += 1;
        if sections[i] != sections[next_i] || lines[next_j] <= lines[j] + 1 {
            continue;
        }
        let end = sections.partition_point(|&s| s <= sections[i]);
        let rest = pairs.partition_point(|&(i, _)| i < end);
        let tail = &words[i + 1..end];
        let after = &timed[j + 1..next_j.min(j + 1 + 2 * tail.len())];
        let closer = align::align(tail, after);
        if closer.len() * 2 >= rest - k {
            let closer = closer.into_iter().map(|(a, b)| (i + 1 + a, j + 1 + b));
            pairs.splice(k..rest, closer);
        }
    }
}

/// The performer of each line, given the section of the lines that could be placed.
fn performers<'a>(placed: &[Option<usize>], names: &'a [Option<String>]) -> Vec<Option<&'a str>> {
    let name = |section: usize| names[section].as_deref();
    let mut result = Vec::with_capacity(placed.len());
    let mut before = None;
    while result.len() < placed.len() {
        let start = result.len();
        if let Some(section) = placed[start] {
            result.push(name(section));
            before = Some(section);
            continue;
        }
        let unplaced = placed[start..].iter().take_while(|p| p.is_none()).count();
        let after = placed.get(start + unplaced).copied().flatten();
        let inside_section = before.is_some() && before == after;
        let filled = if inside_section || unplaced <= MAX_UNPLACED {
            before.or(after).and_then(name)
        } else {
            None
        };
        result.resize(start + unplaced, filled);
    }
    result
}

impl Singers {
    /// Reads the performers from the headings of `pasted` and gives each line of `lyrics` the
    /// performer of the section its words are in. The two texts may differ in spelling, in
    /// ad-libs and in how they are split into lines, and `lyrics` may have translations that
    /// share the times of their lines. A longer part of the song that `pasted` lacks has no
    /// performer.
    pub fn from_pasted(pasted: &str, lyrics: &Lyrics) -> Result<Self, PasteError> {
        if !lyrics.is_synced() {
            return Err(PasteError::NotSynced);
        }
        if pasted.len() > MAX_PASTED {
            return Err(PasteError::TooLong);
        }
        let Pasted {
            names,
            words,
            sections,
        } = Pasted::read(pasted);
        if names.len() == 1 {
            return Err(PasteError::NoHeadings);
        }
        if names.iter().all(Option::is_none) {
            return Err(PasteError::NoNames);
        }

        let (times, sung): (Vec<Option<Duration>>, Vec<Vec<String>>) = sung(lyrics)
            .into_iter()
            .map(|(time, text)| (time, align::words(text)))
            .unzip();
        let lengths: Vec<usize> = sung.iter().map(Vec::len).collect();
        let mut compared: Vec<usize> = (0..sung.len()).collect();
        let (mut timed, mut lines) = words_of(&compared, &sung);
        // Words past the limit of `align` are never paired, which would look like a part that
        // the other text lacks.
        if words.len().max(timed.len()) > MAX_WORDS {
            return Err(PasteError::TooLong);
        }
        let groups = together(&times);
        let mut pairs = align::align(&words, &timed);
        if !is_enough(pairs.len(), timed.len()) {
            // The pasted text lacks the translations that lyrics can have under their lines, so
            // of lines that are sung together only the one it has is compared.
            let mut paired = vec![0; sung.len()];
            for &(_, j) in &pairs {
                paired[lines[j]] += 1;
            }
            compared = groups
                .iter()
                .filter_map(|group| best_paired(group.clone(), &paired, &lengths))
                .collect();
            if compared.len() == sung.len() {
                return Err(PasteError::OtherSong);
            }
            (timed, lines) = words_of(&compared, &sung);
            pairs = align::align(&words, &timed);
            // Lines that were chosen because they fit prove less: an "Oh" beside every line is
            // in many songs. So most of the pasted words have to be in them too.
            if !is_enough(pairs.len(), timed.len()) || !is_enough(pairs.len(), words.len()) {
                return Err(PasteError::OtherSong);
            }
        }
        // Closing gaps can cost pairs, so the share of paired words is measured before it.
        close_gaps(&mut pairs, &words, &sections, &timed, &lines);

        let mut paired: Vec<Vec<usize>> = vec![Vec::new(); sung.len()];
        for (i, j) in pairs {
            paired[compared[lines[j]]].push(sections[i]);
        }
        let mut placed: Vec<Option<usize>> = lengths
            .iter()
            .zip(&paired)
            .map(|(&words, paired)| section_of_line(words, paired))
            .collect();
        // A translation belongs to the section of its line, whichever of the two comes first.
        for group in groups {
            let placed = &mut placed[group.clone()];
            if placed.iter().any(Option::is_some) {
                let paired = paired[group].concat();
                let section = section_of_line(paired.len(), &paired);
                for line in placed {
                    *line = line.or(section);
                }
            }
        }

        let mut runs: Vec<Run> = Vec::new();
        for (line, name) in performers(&placed, &names).into_iter().enumerate() {
            if runs.last().is_none_or(|run| run.name.as_deref() != name) {
                let name = name.map(str::to_owned);
                runs.push(Run { line, name });
            }
        }
        if runs.iter().all(|run| run.name.is_none()) {
            return Err(PasteError::NoNames);
        }
        Ok(Self {
            lyrics: fingerprint(lyrics),
            runs,
        })
    }

    /// The performer of a line, counted over the [`sung`] lines. None: the song's artist.
    pub fn at(&self, line: usize) -> Option<&str> {
        let next = self.runs.partition_point(|run| run.line <= line);
        self.runs[..next].last()?.name.as_deref()
    }

    /// Whether these are the performers of `lyrics`: synced, with the same words in the same
    /// lines as those they were made for.
    pub fn fits(&self, lyrics: &Lyrics) -> bool {
        lyrics.is_synced() && self.lyrics == fingerprint(lyrics)
    }

    /// The performers in the order of their first line.
    pub fn names(&self) -> Vec<&str> {
        let mut names = Vec::new();
        for name in self.runs.iter().filter_map(|run| run.name.as_deref()) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// How many parts the performers divide the song into, counting those of the song's artist.
    pub fn sections(&self) -> usize {
        self.runs.len()
    }
}

/// The contents of a performers file.
#[derive(Serialize, Deserialize)]
struct Stored {
    /// The fingerprint in 16 hexadecimal digits: JSON numbers do not hold 64 bits everywhere.
    lyrics: String,
    /// The first line and the name of each run.
    singers: Vec<(usize, Option<String>)>,
}

impl From<&Singers> for Stored {
    fn from(singers: &Singers) -> Self {
        Self {
            lyrics: format!("{:016x}", singers.lyrics),
            singers: singers
                .runs
                .iter()
                .map(|run| (run.line, run.name.clone()))
                .collect(),
        }
    }
}

impl Stored {
    /// None when the contents break a rule of [`Singers`].
    fn into_singers(self) -> Option<Singers> {
        let is_hex = self.lyrics.len() == 16 && self.lyrics.bytes().all(|b| b.is_ascii_hexdigit());
        let lyrics = u64::from_str_radix(&self.lyrics, 16)
            .ok()
            .filter(|_| is_hex)?;
        let runs = self.singers;
        let valid = runs.first().is_some_and(|(line, _)| *line == 0)
            && runs.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 != w[1].1)
            && runs.iter().any(|(_, name)| name.is_some())
            && runs.iter().filter_map(|(_, n)| n.as_deref()).all(is_name);
        valid.then(|| Singers {
            lyrics,
            runs: runs
                .into_iter()
                .map(|(line, name)| Run { line, name })
                .collect(),
        })
    }
}

const EXTENSION: &str = "performers.json";

/// The song's saved performers, for whichever lyrics they were made: see [`Singers::fits`].
/// None when there are none or the file is not valid.
pub fn read(dir: &Path, key: &SongKey) -> Option<Singers> {
    let path = path(dir, key, EXTENSION);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                log::warn!("failed to read {}: {e}", path.display());
            }
            return None;
        }
    };
    let stored: Stored = match serde_json::from_slice(&bytes) {
        Ok(stored) => stored,
        Err(e) => {
            log::warn!("ignoring {}: {e}", path.display());
            return None;
        }
    };
    let singers = stored.into_singers();
    if singers.is_none() {
        log::warn!("ignoring {}: the performers are not valid", path.display());
    }
    singers
}

/// Saves the song's performers in place of earlier ones.
pub fn write(dir: &Path, key: &SongKey, singers: &Singers) -> io::Result<()> {
    let json = serde_json::to_string(&Stored::from(singers)).map_err(io::Error::other)?;
    fs::create_dir_all(dir)?;
    let part = path(dir, key, &format!("{EXTENSION}.part"));
    let result = fs::write(&part, json).and_then(|()| fs::rename(&part, path(dir, key, EXTENSION)));
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

/// Removes the song's saved performers, if there are any.
pub fn delete(dir: &Path, key: &SongKey) -> io::Result<()> {
    remove_if_present(&path(dir, key, EXTENSION))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::sources::tests::temp_dir;
    use crate::lyrics::{Adjustments, LyricLine};

    const VERSE_1: &str = "Paper boats are drifting under the old stone bridge\n\
        Lanterns lean toward the quiet harbour wall\n\
        My brother keeps a compass in his winter coat\n\
        It never points to anywhere at all";
    const CHORUS: &str = "Carry me over silver water\n\
        Carry me slowly back to shore\n\
        Every rope we tied is coming loose\n\
        Nobody rows here anymore";
    const VERSE_2: &str = "Seven gulls were counting broken chimneys\n\
        Smoke was writing letters to the rain\n\
        I left a candle burning in the boathouse\n\
        Hoping you would find the path again";
    const BRIDGE: &str = "Midnight trains don't stop for little stations\n\
        Cardboard suitcase, buttons made of tin\n\
        Grandma said the river has a memory\n\
        Open up the door and let it in";
    const OUTRO: &str = "Now the tide is folding up the evening\n\
        Yellow windows hum a lower tune\n\
        Put the kettle on and wake the neighbours\n\
        We'll be dancing underneath the moon";

    /// Five sections with their performers.
    const SONG: [(&str, &str); 5] = [
        ("Ana", VERSE_1),
        ("Bo", CHORUS),
        ("Ana", VERSE_2),
        ("Cy", BRIDGE),
        ("Dee", OUTRO),
    ];

    fn synced<'a>(lines: impl IntoIterator<Item = &'a str>) -> Lyrics {
        let line = |(i, text): (usize, &str)| LyricLine {
            time: Duration::from_secs(3 * i as u64),
            text: text.to_owned(),
        };
        Lyrics::Synced(lines.into_iter().enumerate().map(line).collect())
    }

    fn timed(sections: &[(&str, &str)]) -> Lyrics {
        synced(sections.iter().flat_map(|(_, text)| text.lines()))
    }

    fn paste(sections: &[(&str, &str)]) -> String {
        sections
            .iter()
            .map(|(name, text)| format!("[Verse: {name}]\n{text}\n\n"))
            .collect()
    }

    /// The performer of each line.
    fn all<'a>(singers: &'a Singers, lyrics: &Lyrics) -> Vec<Option<&'a str>> {
        (0..sung(lyrics).len()).map(|i| singers.at(i)).collect()
    }

    fn named(pasted: &str, lyrics: &Lyrics) -> Vec<Option<String>> {
        let singers = Singers::from_pasted(pasted, lyrics).unwrap();
        let names = all(&singers, lyrics);
        names.into_iter().map(|n| n.map(str::to_owned)).collect()
    }

    /// `(lines, name)` for each part of a song, as [`named`] gives it.
    fn parts(parts: &[(usize, Option<&str>)]) -> Vec<Option<String>> {
        parts
            .iter()
            .flat_map(|&(n, name)| vec![name.map(str::to_owned); n])
            .collect()
    }

    /// The name of the performer in a heading above the whole song.
    fn heading_name(heading: &str) -> Option<String> {
        let pasted = format!("{heading}\n{VERSE_1}\n[Chorus: Bo]\n{CHORUS}");
        let lyrics = timed(&SONG[..2]);
        let names = named(&pasted, &lyrics);
        assert_eq!(names[4..], parts(&[(4, Some("Bo"))]), "{heading:?}");
        assert!(names[..4].iter().all(|n| *n == names[0]), "{heading:?}");
        names[0].clone()
    }

    fn error(pasted: &str, lyrics: &Lyrics) -> PasteError {
        Singers::from_pasted(pasted, lyrics).unwrap_err()
    }

    fn key() -> SongKey {
        SongKey {
            file: "a.flac".into(),
            artist: "Artist".into(),
            title: "Song".into(),
            album: String::new(),
            duration: None,
        }
    }

    #[test]
    fn lists_of_performers_have_the_same_hash_only_when_equal() {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        let list = |lyrics: u64, runs: &[(usize, Option<&str>)]| {
            let run = |&(line, name): &(usize, Option<&str>)| Run {
                line,
                name: name.map(str::to_owned),
            };
            Singers {
                lyrics,
                runs: runs.iter().map(run).collect(),
            }
        };
        let hash = |s: &Singers| BuildHasherDefault::<DefaultHasher>::default().hash_one(s);
        let lists = [
            list(1, &[(0, Some("Ana")), (4, Some("Bo"))]),
            list(2, &[(0, Some("Ana")), (4, Some("Bo"))]),
            list(1, &[(0, Some("Ana")), (5, Some("Bo"))]),
            list(1, &[(0, Some("Ana")), (4, Some("Cy"))]),
            list(1, &[(0, Some("Ana")), (4, None)]),
            list(1, &[(0, Some("Ana")), (4, Some(""))]),
            list(1, &[(0, Some("An")), (4, Some("aBo"))]),
            list(1, &[(0, Some("Ana"))]),
        ];
        for (i, a) in lists.iter().enumerate() {
            for (j, b) in lists.iter().enumerate() {
                assert_eq!(hash(a) == hash(&b.clone()), i == j, "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn a_pasted_page_names_every_line() {
        let pasted = "14 Contributors\nHarbour Lyrics\n\
            [Verse 1: Ana]\n\
            Paper boats are drifting under the old stone bridge\n\
            Lanterns lean toward the quiet harbor wall\n\
            My brother keeps a compass (compass) in his winter coat\n\
            It never points to anywhere at all\n\n\
            [Chorus: Ana & Bo]\n\
            Carry me over silver water, carry me slowly back to shore\n\
            Every rope we tied is comin' loose\n\
            Nobody rows here anymore (No, no)\n\n\
            See Harbour Live\nGet tickets as low as $40\nYou might also like\n\
            [Verse 2: Bo]\n\
            Seven gulls were counting broken chimneys\n\
            Smoke was writing letters to the rain\n\
            I left a candle burning in the boathouse, hoping\n\
            You would find the path again\n\n\
            [Bridge: Cy]\n\
            Midnight trains don’t stop for little stations\n\
            Cardboard suitcase\nButtons made of tin\n\
            Grandma said the river has a memory\n\
            Open up the door and let it in\n\n\
            [Outro]\n\
            Now the tide is folding up the evening\n\
            Yellow windows hum a lower tune\n\
            Put the kettle on and wake the neighbours\n\
            We’ll be dancing underneath the moon\n12Embed\n";
        let lyrics = synced(
            [VERSE_1, CHORUS, VERSE_2, BRIDGE, OUTRO]
                .iter()
                .flat_map(|text| ["", "♪"].into_iter().chain(text.lines())),
        );
        let singers = Singers::from_pasted(pasted, &lyrics).unwrap();
        let names: Vec<_> = all(&singers, &lyrics)
            .into_iter()
            .map(|n| n.map(str::to_owned))
            .collect();
        assert_eq!(
            names,
            parts(&[
                (4, Some("Ana")),
                (4, Some("Ana & Bo")),
                (4, Some("Bo")),
                (4, Some("Cy")),
                (4, None)
            ])
        );
        assert_eq!(singers.names(), ["Ana", "Ana & Bo", "Bo", "Cy"]);
        assert_eq!(singers.sections(), 5);
        assert!(singers.fits(&lyrics));
    }

    #[test]
    fn a_line_over_two_sections_takes_the_larger_part() {
        let lyrics = synced([
            "Paper boats are drifting under the old stone bridge carry me",
            "over silver water",
        ]);
        let pasted = "[A: Ana]\nPaper boats are drifting under the old stone bridge\n\
            [B: Bo]\nCarry me over silver water";
        assert_eq!(
            named(pasted, &lyrics),
            parts(&[(1, Some("Ana")), (1, Some("Bo"))])
        );
        // As many words of each section: the earlier one.
        assert_eq!(section_of_line(4, &[1, 1, 2, 2]), Some(1));
        assert_eq!(section_of_line(5, &[1, 2, 2]), Some(2));
        assert_eq!(section_of_line(4, &[1, 1]), Some(1));
        assert_eq!(section_of_line(5, &[1, 1]), None);
        assert_eq!(section_of_line(3, &[]), None);
    }

    #[test]
    fn a_chorus_that_comes_back_has_its_own_performer() {
        let song = [
            ("Ana", VERSE_1),
            ("Bo", CHORUS),
            ("Ana", VERSE_2),
            ("Cy", CHORUS),
            ("Dee", OUTRO),
            ("Ana & Bo", CHORUS),
        ];
        let expected: Vec<_> = song.iter().map(|&(name, _)| (4, Some(name))).collect();
        assert_eq!(named(&paste(&song), &timed(&song)), parts(&expected));
    }

    #[test]
    fn neighbours_with_the_same_name_are_one_part() {
        let song = [("Ana", VERSE_1), ("Ana", CHORUS), ("Bo", VERSE_2)];
        let singers = Singers::from_pasted(&paste(&song), &timed(&song)).unwrap();
        assert_eq!(singers.sections(), 2);
        assert_eq!(singers.names(), ["Ana", "Bo"]);
        assert_eq!(singers.at(7), Some("Ana"));
        assert_eq!(singers.at(8), Some("Bo"));
        assert_eq!(singers.at(99), Some("Bo"));
    }

    /// The song with the first `n` lines of a text the paste lacks before section `at`.
    fn with_extra(n: usize, at: usize) -> Lyrics {
        let extra = "Copper kettles whistle\nWooden ladders wobble\n\
            Velvet curtains tremble\nGolden beetles gather";
        let mut texts: Vec<&str> = SONG.iter().map(|(_, text)| *text).collect();
        texts.insert(at, extra);
        synced(
            texts
                .iter()
                .enumerate()
                .flat_map(|(i, text)| text.lines().take(if i == at { n } else { usize::MAX })),
        )
    }

    #[test]
    fn up_to_three_lines_the_paste_lacks_take_the_name_before() {
        let pasted = paste(&SONG);
        let named = |at, n| named(&pasted, &with_extra(n, at));
        let song = |at: usize, extra: (usize, Option<&'static str>)| {
            let mut expected: Vec<_> = SONG.iter().map(|&(name, _)| (4, Some(name))).collect();
            expected.insert(at, extra);
            parts(&expected)
        };
        for n in 1..=3 {
            assert_eq!(named(2, n), song(2, (n, Some("Bo"))), "{n} between");
            assert_eq!(named(5, n), song(5, (n, Some("Dee"))), "{n} at the end");
            assert_eq!(named(0, n), song(0, (n, Some("Ana"))), "{n} at the start");
        }
        for at in [0, 2, 5] {
            assert_eq!(named(at, 4), song(at, (4, None)), "4 before section {at}");
        }
    }

    #[test]
    fn four_lines_between_sections_of_one_performer_have_none() {
        let song = [("Ana", VERSE_1), ("Ana", CHORUS), ("Bo", VERSE_2)];
        let lacking = [song[0], ("", OUTRO), song[1], song[2]];
        assert_eq!(
            named(&paste(&song), &timed(&lacking)),
            parts(&[
                (4, Some("Ana")),
                (4, None),
                (4, Some("Ana")),
                (4, Some("Bo"))
            ])
        );
    }

    #[test]
    fn lines_the_paste_lacks_inside_a_section_belong_to_it() {
        let (first, second) = CHORUS.split_at(CHORUS.find("Every").unwrap());
        let chorus = format!("{first}{OUTRO}\n{second}");
        let lyrics = timed(&[SONG[0], ("Bo", &chorus), SONG[2]]);
        assert_eq!(
            named(&paste(&SONG[..3]), &lyrics),
            parts(&[(4, Some("Ana")), (8, Some("Bo")), (4, Some("Ana"))])
        );
    }

    /// Names of the whole song from a paste without some sections, which must have no name.
    fn assert_cut(song: &[(&str, &str)], missing: &[usize]) {
        let mut rest = song.to_vec();
        for &i in missing.iter().rev() {
            rest.remove(i);
        }
        let expected: Vec<_> = song
            .iter()
            .enumerate()
            .map(|(i, (name, text))| {
                (
                    text.lines().count(),
                    (!missing.contains(&i)).then_some(*name),
                )
            })
            .collect();
        assert_eq!(
            named(&paste(&rest), &timed(song)),
            parts(&expected),
            "without {missing:?}"
        );
    }

    #[test]
    fn sections_the_paste_lacks_have_no_name() {
        // A longer first verse, so that the first three sections are enough of the song.
        let verse = format!("{VERSE_1}\nStill we follow every turn he takes us");
        let mut song = SONG;
        song[0].1 = &verse;
        for missing in [&[4][..], &[3, 4], &[0], &[1], &[2], &[3]] {
            assert_cut(&song, missing);
        }
    }

    #[test]
    fn a_missing_section_may_end_like_the_one_before() {
        const LAST: &str = "Carry me back to shore";
        let ending = |text: &str, last: &str| {
            let (rest, _) = text.rsplit_once('\n').unwrap();
            format!("{rest}\n{last}")
        };
        let verse = ending(VERSE_1, LAST);
        let same = ending(CHORUS, LAST);
        let two_words = ending(CHORUS, "To shore");
        let third = ending(VERSE_2, LAST);
        let song = |second, third| {
            let mut song = SONG;
            song[0].1 = &verse;
            song[1].1 = second;
            song[2].1 = third;
            song
        };
        assert_cut(&song(&same, VERSE_2), &[1]);
        assert_cut(&song(&two_words, VERSE_2), &[1]);
        assert_cut(&song(&same, &third), &[2]);
    }

    #[test]
    fn closing_a_gap_does_not_refuse_the_paste() {
        // 36 of 60 words are paired. The last line of the first section has all four of its
        // words at the end of the missing part and two of them where it belongs.
        let words = three_letters(52);
        let words: Vec<&str> = words.split_whitespace().collect();
        let first = words[..20].join(" ");
        let missing: Vec<String> = words[20..40].chunks(5).map(|line| line.join(" ")).collect();
        let last = words[40..].join(" ");
        let pasted = format!("[Verse: Ana]\n{first}\nCarry me back home\n[Verse: Bo]\n{last}");
        let lyrics = synced(
            [first.as_str(), "Carry me over there"]
                .into_iter()
                .chain(missing.iter().map(String::as_str))
                .chain(["Carry me back home", &last]),
        );
        assert_eq!(
            named(&pasted, &lyrics),
            parts(&[(2, Some("Ana")), (5, None), (1, Some("Bo"))])
        );
    }

    #[test]
    fn a_common_word_does_not_name_a_missing_end() {
        // The missing end has a line that is a single word of the section before.
        for word in BRIDGE.split_whitespace() {
            for line in 0..4 {
                let mut lines: Vec<&str> = OUTRO.lines().collect();
                lines[line] = word;
                let outro = lines.join("\n");
                let mut song = SONG;
                song[4].1 = &outro;
                assert_cut(&song, &[4]);
            }
        }
    }

    #[test]
    fn a_heading_names_what_follows_the_colon() {
        for (heading, name) in [
            ("[Verse 1: Ana]", "Ana"),
            ("  [Verse 1:Ana & Bo]  ", "Ana & Bo"),
            ("[Verse 1：Ana]", "Ana"),
            ("[Refrain: Ana, Bo: Live]", "Ana, Bo: Live"),
            ("[Verse 1: Ana [Live]]", "Ana [Live]"),
            ("[Verse (Part 2): Ana]", "Ana"),
            ("[Partner: Ana]", "Ana"),
        ] {
            assert_eq!(heading_name(heading).as_deref(), Some(name), "{heading}");
        }
        for heading in ["[Verse 1]", "[Verse 1:]", "[Verse 1:  ]", "[Verse 1：]"] {
            assert_eq!(heading_name(heading), None, "{heading}");
        }
    }

    #[test]
    fn a_heading_with_a_long_name_has_none() {
        let name = "é".repeat(80);
        assert_eq!(heading_name(&format!("[Verse: {name}]")), Some(name));
        assert_eq!(heading_name(&format!("[Verse: {}]", "é".repeat(81))), None);
    }

    #[test]
    fn placeholders_and_remarks_name_nobody() {
        for name in [
            "?",
            "...",
            "!!!",
            "x2",
            "X2",
            "2x",
            "x 2",
            "×2",
            "(x2)",
            "Repeat 2x",
            "Repeat x 2",
            "Unknown",
            "Unknown?",
            "Spoken",
        ] {
            assert_eq!(heading_name(&format!("[Verse: {name}]")), None, "{name}");
        }
        for name in [
            "311",
            "X",
            "Xx",
            "Ana x2 Bo",
            "Ana × Bo",
            "Unknown Mortal",
            "2x4",
        ] {
            let heading = format!("[Verse: {name}]");
            assert_eq!(heading_name(&heading).as_deref(), Some(name));
        }
    }

    #[test]
    fn labels_of_other_notes_name_nobody() {
        for word in NOT_PERFORMERS {
            assert_eq!(heading_name(&format!("[{word}: Xenia]")), None, "{word}");
        }
        for heading in [
            "[Part II: Xenia]",
            "[Produced by: Xenia]",
            "[PT. 2: Xenia]",
            "[ar:Xenia]",
            "[by: Xenia]",
        ] {
            assert_eq!(heading_name(heading), None, "{heading}");
        }
    }

    #[test]
    fn control_characters_stay_out_of_names() {
        for (heading, name) in [
            ("[Verse: Ana\tBo]", "Ana Bo"),
            ("[Verse: \u{7}Ana\u{0}\u{1b}]", "Ana"),
            ("\u{200b}[Verse: \u{202e}Ana\u{feff}]\r", "Ana"),
        ] {
            assert_eq!(heading_name(heading).as_deref(), Some(name), "{heading:?}");
        }
        assert_eq!(heading_name("[Verse: \u{200b}]"), None);
        assert_eq!(heading_name("[Verse: \u{1b}\u{0}]"), None);
    }

    #[test]
    fn every_kind_of_line_break_ends_a_heading() {
        let lyrics = timed(&SONG[..2]);
        for ending in ["\r\n", "\r", "\u{2028}"] {
            let pasted = paste(&SONG[..2]).replace('\n', ending);
            assert_eq!(
                named(&pasted, &lyrics),
                parts(&[(4, Some("Ana")), (4, Some("Bo"))]),
                "{ending:?}"
            );
        }
    }

    #[test]
    fn marks_for_missing_words_are_no_headings() {
        let verse = CHORUS.replace("Every", "[?]\n[...]\nEvery");
        let song = [SONG[0], ("Guest", &verse), SONG[2]];
        assert_eq!(
            named(&paste(&song), &timed(&SONG[..3])),
            parts(&[(4, Some("Ana")), (4, Some("Guest")), (4, Some("Ana"))])
        );
        assert_eq!(heading("[?]"), None);
        assert_eq!(heading("[...]"), None);
        assert_eq!(heading("[Intro] [Verse]"), None);
        assert_eq!(heading("[Intro] oh"), None);
        assert_eq!(heading("[Intro"), None);
    }

    #[test]
    fn paste_errors() {
        let lyrics = timed(&SONG);
        let pasted = paste(&SONG);
        let plain = Lyrics::Plain(VERSE_1.lines().map(str::to_owned).collect());
        let bare = SONG.map(|(_, text)| text).join("\n");
        assert_eq!(error(&pasted, &plain), PasteError::NotSynced);
        assert_eq!(error(&bare, &lyrics), PasteError::NoHeadings);
        assert_eq!(error("", &lyrics), PasteError::NoHeadings);
        assert_eq!(
            error(&format!("[Verse 1]\n{bare}\n[Part 2: Ana]"), &lyrics),
            PasteError::NoNames
        );
        // The only name belongs to a section the song's lyrics do not have.
        assert_eq!(
            error(
                &format!("[Verse]\n{bare}\n[Verse: Ana]\nCopper kettles whistle"),
                &lyrics
            ),
            PasteError::NoNames
        );
        assert_eq!(
            error(&paste(&SONG[3..]), &timed(&SONG[..3])),
            PasteError::OtherSong
        );
        assert_eq!(error(&pasted, &synced(["♪", ""])), PasteError::OtherSong);
        assert_eq!(error("[Verse: Ana]", &lyrics), PasteError::OtherSong);
        for (e, text) in [
            (PasteError::NotSynced, "These lyrics have no times"),
            (PasteError::TooLong, "The pasted text is too long"),
            (
                PasteError::NoHeadings,
                "No headings like [Verse 1: Name] in the pasted text",
            ),
            (PasteError::NoNames, "The headings name no performers"),
            (
                PasteError::OtherSong,
                "The pasted lyrics are not this song's",
            ),
        ] {
            assert_eq!(e.to_string(), text);
        }
    }

    /// `n` different words of three letters, ten in a line.
    fn three_letters(n: usize) -> String {
        let letter = |i: usize| char::from(b'a' + (i % 26) as u8);
        (0..n)
            .map(|i| {
                let end = if i % 10 == 9 { '\n' } else { ' ' };
                format!("{}{}{}{end}", letter(i / 676), letter(i / 26), letter(i))
            })
            .collect()
    }

    #[test]
    fn three_fifths_of_the_words_must_be_there() {
        let song = three_letters(100);
        let lyrics = synced(song.lines());
        let pasted = |n| format!("[Verse: Ana]\n{}\n{VERSE_1}", three_letters(n));
        assert_eq!(error(&pasted(59), &lyrics), PasteError::OtherSong);
        for n in [60, 61] {
            assert_eq!(
                named(&pasted(n), &lyrics),
                parts(&[(6, Some("Ana")), (4, None)])
            );
        }
    }

    /// Lyrics from the lines that are sung at each time.
    fn at_once(groups: &[Vec<&str>]) -> Lyrics {
        let lines = groups.iter().enumerate().flat_map(|(i, group)| {
            group.iter().map(move |text| LyricLine {
                time: Duration::from_secs(3 * i as u64),
                text: (*text).to_owned(),
            })
        });
        Lyrics::Synced(lines.collect())
    }

    /// The lines of [`SONG`], each with a translation.
    const TRANSLATED: [&str; 20] = [
        "Papierboote treiben unter der alten Steinbrücke her",
        "Laternen lehnen sich zur stillen Hafenmauer",
        "Mein Bruder trägt im Wintermantel einen Kompass",
        "Er zeigt nie irgendwohin, kein einziges Mal",
        "Trag mich über silbernes Wasser",
        "Trag mich langsam zurück ans Ufer",
        "Jedes Seil, das wir banden, geht auf",
        "Niemand rudert hier jetzt noch",
        "Sieben Möwen zählten zerbrochene Schornsteine",
        "Der Rauch schrieb dem Regen lange Briefe",
        "Ich ließ eine Kerze im Bootshaus brennen",
        "Hoffte, du findest den Weg wieder",
        "Mitternachtszüge halten nicht an kleinen Bahnhöfen",
        "Koffer aus Pappe, die Knöpfe aus Blech",
        "Oma sagte, der Fluss vergisst nichts",
        "Mach die Tür auf und lass es herein",
        "Jetzt faltet die Flut den Abend zusammen",
        "Gelbe Fenster summen eine tiefere Melodie",
        "Setz den Kessel auf und weck die Nachbarn",
        "Wir werden unter dem Mond tanzen",
    ];

    /// The lines of [`SONG`].
    fn song_lines() -> Vec<&'static str> {
        SONG.iter().flat_map(|(_, text)| text.lines()).collect()
    }

    /// `lines`, each with the one of `others` at the same time, below it or above it.
    fn beside<'a>(lines: &[&'a str], others: &[&'a str]) -> [Lyrics; 2] {
        let both = |above: bool| {
            let group = |(&line, &other)| match above {
                true => vec![other, line],
                false => vec![line, other],
            };
            at_once(&lines.iter().zip(others).map(group).collect::<Vec<_>>())
        };
        [both(false), both(true)]
    }

    /// The names of [`SONG`] with `n` lines at each time.
    fn song_names(n: usize) -> Vec<Option<String>> {
        parts(&SONG.map(|(name, _)| (4 * n, Some(name))))
    }

    #[test]
    fn translations_take_the_name_of_their_line() {
        let song = song_lines();
        for lyrics in beside(&song, &TRANSLATED) {
            assert_eq!(named(&paste(&SONG), &lyrics), song_names(2));
        }
        // So short that the pasted words are enough of all.
        let short = TRANSLATED.map(|line| line.split(' ').next().unwrap());
        for lyrics in beside(&song, &short) {
            assert_eq!(named(&paste(&SONG), &lyrics), song_names(2));
        }
        // A script in which each character counts as a word.
        for lyrics in beside(&song, &["紙の舟が古い橋の下を流れていく"; 20]) {
            assert_eq!(named(&paste(&SONG), &lyrics), song_names(2));
        }
        // Lines that are the same in both languages.
        for lyrics in beside(&song, &song) {
            assert_eq!(named(&paste(&SONG), &lyrics), song_names(2));
        }
        // How it is read, the words, and what they mean.
        let read: Vec<String> = song.iter().map(|l| l.chars().rev().collect()).collect();
        let groups: Vec<Vec<&str>> = (0..20)
            .map(|i| vec![read[i].as_str(), song[i], TRANSLATED[i]])
            .collect();
        assert_eq!(named(&paste(&SONG), &at_once(&groups)), song_names(3));
    }

    #[test]
    fn a_translated_part_the_paste_lacks_has_no_name() {
        let pasted = paste(&[SONG[0], SONG[1], SONG[3], SONG[4]]);
        let mut expected = song_names(2);
        expected[16..24].fill(None);
        for lyrics in beside(&song_lines(), &TRANSLATED) {
            assert_eq!(named(&pasted, &lyrics), expected);
        }
    }

    #[test]
    fn a_translated_line_the_paste_lacks_goes_with_its_neighbours() {
        let missing = "Nobody rows here anymore\n";
        let pasted = paste(&SONG).replace(missing, "");
        for lyrics in beside(&song_lines(), &TRANSLATED) {
            assert_eq!(named(&pasted, &lyrics), song_names(2));
        }
    }

    #[test]
    fn lines_sung_together_keep_their_performers() {
        // Ana's last line and Bo's first one start together.
        let (verse, chorus): (Vec<_>, Vec<_>) =
            (VERSE_1.lines().collect(), CHORUS.lines().collect());
        let mut groups: Vec<Vec<&str>> = verse[..3].iter().map(|&line| vec![line]).collect();
        groups.push(vec![verse[3], chorus[0]]);
        groups.extend(chorus[1..].iter().map(|&line| vec![line]));
        assert_eq!(
            named(&paste(&SONG[..2]), &at_once(&groups)),
            parts(&[(4, Some("Ana")), (4, Some("Bo"))])
        );
    }

    #[test]
    fn translated_lyrics_of_another_song_are_refused() {
        // "Oh" beside every line is in the pasted text as well, but little else of either.
        let other = format!("{}\n{}", BRIDGE.replace('\n', " oh oh\n"), OUTRO);
        let pasted = format!("[Verse: Ana]\n{other}");
        let ours: Vec<&str> = song_lines()[..12].to_vec();
        for others in [&TRANSLATED[..12], &["Oh"; 12], &["Oh, oh"; 6]] {
            for lyrics in beside(&ours, others) {
                assert_eq!(error(&pasted, &lyrics), PasteError::OtherSong, "{others:?}");
            }
        }
        for lyrics in beside(&ours[..6], &["Oh"; 6]) {
            assert_eq!(error(&pasted, &lyrics), PasteError::OtherSong);
        }
        // Here every "Oh" is there, and so one line of each time in full.
        let short = ours.iter().map(|line| line.split_inclusive(' ').take(2));
        let short: Vec<String> = short.map(Iterator::collect).collect();
        let short: Vec<&str> = short.iter().map(String::as_str).collect();
        let pasted = format!("{pasted}\n{}", "Oh, oh, oh\n".repeat(4));
        for lyrics in beside(&short, &["Oh"; 12]) {
            assert_eq!(error(&pasted, &lyrics), PasteError::OtherSong);
        }
        // The song itself is not.
        for lyrics in beside(&ours, &["Oh"; 12]) {
            assert!(Singers::from_pasted(&paste(&SONG[..3]), &lyrics).is_ok());
        }
    }

    #[test]
    fn many_lines_with_one_time_count_one_by_one() {
        let song = song_lines();
        // One line of twenty is there, which alone would be all that counts.
        let pasted = format!("[Verse: Ana]\n{}\nCopper kettles", song[0]);
        assert_eq!(
            error(&pasted, &at_once(std::slice::from_ref(&song))),
            PasteError::OtherSong
        );
        assert_eq!(
            named(&paste(&SONG), &at_once(std::slice::from_ref(&song))),
            song_names(1)
        );
        // In groups of up to three the best one counts.
        for (n, accepted) in [(3, true), (4, false)] {
            let groups: Vec<Vec<&str>> = song.chunks(n).map(<[_]>::to_vec).collect();
            let first: Vec<&str> = groups.iter().map(|group| group[0]).collect();
            let pasted = format!("[Verse: Ana]\n{}", first.join("\n"));
            let result = Singers::from_pasted(&pasted, &at_once(&groups));
            assert_eq!(result.is_ok(), accepted, "{n}");
        }
    }

    #[test]
    fn a_translation_counts_only_at_the_time_of_its_line() {
        let both: Vec<&str> = song_lines()
            .into_iter()
            .zip(TRANSLATED)
            .flat_map(|(line, other)| [line, other])
            .collect();
        assert_eq!(error(&paste(&SONG), &synced(both)), PasteError::OtherSong);
    }

    #[test]
    fn three_fifths_of_both_texts_must_be_there_with_translations() {
        // Ten lines of ten words with as many of a translation.
        let song = three_letters(100);
        let other = "Zwölf Boxkämpfer jagen Viktor quer über den großen Sylter Deich";
        let lines: Vec<&str> = song.lines().collect();
        let pasted = |n, more: usize| {
            let more = "Copper ".repeat(more);
            format!("[Verse: Ana]\n{}\n{more}", three_letters(n))
        };
        for lyrics in beside(&lines, &[other; 10]) {
            assert_eq!(error(&pasted(59, 0), &lyrics), PasteError::OtherSong);
            assert_eq!(
                named(&pasted(60, 40), &lyrics),
                parts(&[(12, Some("Ana")), (8, None)])
            );
            assert_eq!(error(&pasted(60, 41), &lyrics), PasteError::OtherSong);
        }
    }

    #[test]
    fn the_best_paired_line_of_a_group() {
        let best = |paired: &[usize], lengths: &[usize]| {
            best_paired(0..paired.len(), paired, lengths).unwrap()
        };
        assert_eq!(best(&[4, 1], &[8, 8]), 0);
        assert_eq!(best(&[1, 4], &[8, 8]), 1);
        assert_eq!(best(&[3, 2], &[8, 4]), 1);
        // The longest, then the first.
        assert_eq!(best(&[0, 0], &[1, 8]), 1);
        assert_eq!(best(&[1, 6], &[1, 6]), 1);
        assert_eq!(best(&[6, 6], &[6, 6]), 0);

        let time = |s| Some(Duration::from_secs(s));
        let groups = together(&[1, 2, 2, 3, 3, 3, 4, 4, 4, 4, 5].map(time));
        assert_eq!(groups, [0..1, 1..3, 3..6, 6..7, 7..8, 8..9, 9..10, 10..11]);
        assert!(together(&[]).is_empty());
    }

    #[test]
    fn long_texts_are_refused() {
        let lyrics = timed(&SONG);
        let mut pasted = paste(&SONG);
        pasted.push_str(&"-".repeat(MAX_PASTED - pasted.len()));
        assert!(Singers::from_pasted(&pasted, &lyrics).is_ok());
        pasted.push('-');
        assert_eq!(error(&pasted, &lyrics), PasteError::TooLong);

        // More words than are compared, in either text.
        let pasted = |n| format!("[Verse: Ana]\n{VERSE_1}\n{}", three_letters(n));
        let verse = synced(VERSE_1.lines());
        let room = MAX_WORDS - align::words(VERSE_1).len();
        assert!(Singers::from_pasted(&pasted(room), &verse).is_ok());
        assert_eq!(error(&pasted(room + 1), &verse), PasteError::TooLong);
        let long = three_letters(MAX_WORDS + 1);
        assert_eq!(
            error(&pasted(9), &synced(long.lines())),
            PasteError::TooLong
        );
    }

    #[test]
    fn performers_fit_the_same_words_in_the_same_lines() {
        let lyrics = timed(&SONG);
        let singers = Singers::from_pasted(&paste(&SONG), &lyrics).unwrap();
        let text = SONG.map(|(_, text)| text).join("\n");
        assert!(singers.fits(&lyrics));

        let changed = text.replace("silver", "golden");
        assert!(!singers.fits(&synced(changed.lines())));
        let resplit = text.replace("water\nCarry", "water Carry");
        assert!(!singers.fits(&synced(resplit.lines())));
        let moved = text.replace("water\nCarry me", "water Carry\nme");
        assert!(!singers.fits(&synced(moved.lines())));
        let joined = text.replace("silver water", "silverwater");
        assert!(!singers.fits(&synced(joined.lines())));
        assert!(!singers.fits(&Lyrics::Plain(text.lines().map(str::to_owned).collect())));

        let gaps = text.replace("shore\n", "shore\n\n♪\n");
        assert!(singers.fits(&synced(gaps.lines())));
        let respelled = text.replace("don't", "Don’t");
        assert!(singers.fits(&synced(respelled.lines())));
        let Lyrics::Synced(mut lines) = lyrics.clone() else {
            unreachable!()
        };
        for line in &mut lines {
            line.time = line.time * 2 + Duration::from_millis(70);
        }
        assert!(singers.fits(&Lyrics::Synced(lines)));
        let offset = Adjustments {
            offset_ms: -4000,
            stretch: false,
        };
        let timing = crate::lyrics::timing::Timing::new(offset, None, None);
        assert!(singers.fits(&timing.apply(&lyrics)));
    }

    #[test]
    fn the_fingerprint_is_the_same_in_every_build() {
        // FNV-1a over "hi", 0xFE, "you", 0xFE, 0xFF.
        let expected = b"hi\xFEyou\xFE\xFF"
            .iter()
            .fold(0xcbf29ce484222325_u64, |hash, &byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            });
        assert_eq!(fingerprint(&synced(["♪", "Hi, you!"])), expected);
        assert_eq!(fingerprint(&Lyrics::Plain(vec!["hi you".into()])), expected);
        assert_eq!(fingerprint(&synced([])), 0xcbf29ce484222325);
    }

    #[test]
    fn sung_lines_hold_a_word() {
        let lyrics = synced(["One", "", "♪", "two (three)"]);
        assert_eq!(
            sung(&lyrics),
            [
                (Some(Duration::ZERO), "One"),
                (Some(Duration::from_secs(9)), "two (three)")
            ]
        );
        let plain = Lyrics::Plain(vec!["♪".into(), "One".into()]);
        assert_eq!(sung(&plain), [(None, "One")]);
    }

    #[test]
    fn file_round_trip() {
        let dir = temp_dir("singers");
        let folder = dir.join("manual");
        let k = key();
        assert!(read(&folder, &k).is_none());
        delete(&folder, &k).unwrap();

        let mut song = SONG;
        song[1].0 = "Bo \"Quote\" \\ Ébène";
        let pasted = format!("[Intro]\nCopper kettles\n{}", paste(&song[1..]));
        let singers = Singers::from_pasted(&pasted, &timed(&song)).unwrap();
        assert_eq!(singers.at(0), None);
        write(&folder, &k, &singers).unwrap();
        assert_eq!(read(&folder, &k), Some(singers.clone()));

        // One file, which holds names but none of the lyrics.
        let files: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(files, ["artist - song.performers.json"]);
        let file = folder.join("artist - song.performers.json");
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.starts_with(&format!(
            r#"{{"lyrics":"{:016x}","singers":[[0,null],[4,"#,
            singers.lyrics
        )));
        let stored = align::words(&text);
        for word in align::words(&pasted.replace("[Verse: ", "["))
            .iter()
            .filter(|w| !["bo", "quote", "ebene", "ana", "cy", "dee"].contains(&w.as_str()))
        {
            assert!(!stored.contains(word), "{word}");
        }

        // Saving again replaces the file.
        let other = Singers::from_pasted(&paste(&SONG), &timed(&SONG)).unwrap();
        write(&folder, &k, &other).unwrap();
        assert_eq!(read(&folder, &k), Some(other));

        delete(&folder, &k).unwrap();
        assert!(!file.exists());
        delete(&folder, &k).unwrap();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_write_leaves_no_part_file() {
        let dir = temp_dir("singers-fail");
        let singers = Singers::from_pasted(&paste(&SONG), &timed(&SONG)).unwrap();
        // A folder where the file belongs.
        fs::create_dir_all(dir.join("artist - song.performers.json/x")).unwrap();
        assert!(write(&dir, &key(), &singers).is_err());
        assert!(!dir.join("artist - song.performers.json.part").exists());
        assert!(read(&dir, &key()).is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_files_are_ignored() {
        let dir = temp_dir("singers-invalid");
        let read = |text: &str| {
            fs::write(dir.join("artist - song.performers.json"), text).unwrap();
            read(&dir, &key())
        };
        let with = |singers: &str| {
            read(&format!(
                r#"{{"lyrics": "00000000000000ff", "singers": {singers}}}"#
            ))
        };
        let valid = with(r#"[[0, null], [4, "Ana"], [9, "Bo"]]"#).unwrap();
        assert_eq!((valid.lyrics, valid.at(4)), (255, Some("Ana")));

        for singers in [
            r#"[[0, "Ana"], [9, "Bo"], [4, "Cy"]]"#,
            r#"[[0, "Ana"], [4, "Bo"], [4, "Cy"]]"#,
            r#"[[1, "Ana"]]"#,
            r#"[[0, "Ana"], [4, "Ana"]]"#,
            r#"[[0, null]]"#,
            r#"[[0, " "]]"#,
            r#"[[0, "Ana\nBo"]]"#,
            r#"[[-1, "Ana"]]"#,
            r#"[["0", "Ana"]]"#,
            "[]",
            "null",
        ] {
            assert_eq!(with(singers), None, "{singers}");
        }
        let long = "x".repeat(MAX_NAME + 1);
        assert_eq!(with(&format!(r#"[[0, "{long}"]]"#)), None);
        for text in [
            "",
            "{",
            "[]",
            "{}",
            r#"{"lyrics": "ff", "singers": [[0, "Ana"]]}"#,
            r#"{"lyrics": "+0000000000000ff", "singers": [[0, "Ana"]]}"#,
            r#"{"lyrics": 255, "singers": [[0, "Ana"]]}"#,
        ] {
            assert_eq!(read(text), None, "{text}");
        }
        let _ = fs::remove_dir_all(dir);
    }
}
