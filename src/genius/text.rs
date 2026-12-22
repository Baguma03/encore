//! Turns the plain text of an annotation into sentences, and cuts pieces of a given length.

use super::Paragraph;

/// Beginnings of paragraphs that are captions of a picture the plain text lacks.
const CAPTIONS: [&str; 3] = ["Pictured", "Picture:", "Image:"];
/// Words whose full stop does not end a sentence, in lowercase.
const ABBREVIATIONS: [&str; 22] = [
    "mr", "mrs", "ms", "dr", "st", "jr", "sr", "vs", "feat", "ft", "no", "nos", "vol", "vols",
    "pt", "pts", "prof", "rev", "gen", "sgt", "ie", "eg",
];
/// Opening quotes and brackets with their counterparts.
const PAIRS: [(char, char); 11] = [
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('<', '>'),
    ('"', '"'),
    ('\'', '\''),
    ('“', '”'),
    ('‘', '’'),
    ('«', '»'),
    ('「', '」'),
    ('『', '』'),
];

fn is_colon(c: char) -> bool {
    matches!(c, ':' | '：')
}

/// Full stops and marks of scripts written without spaces between sentences.
fn is_wide_stop(c: char) -> bool {
    matches!(c, '。' | '！' | '？')
}

fn is_stop(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…') || is_wide_stop(c)
}

/// Closing quotes and brackets. `“` is one in German.
fn is_closing(c: char) -> bool {
    matches!(c, '“' | '›' | '）' | '》') || PAIRS.iter().any(|&(_, close)| close == c)
}

fn is_opening_quote(c: char) -> bool {
    matches!(
        c,
        '"' | '\'' | '“' | '‘' | '„' | '‚' | '«' | '»' | '‹' | '「' | '『' | '《'
    )
}

/// Whether a sentence can start with `c`. Letters without case tell nothing, so they can.
fn is_start(c: char) -> bool {
    c.is_numeric() || is_opening_quote(c) || (c.is_alphabetic() && !c.is_lowercase())
}

/// Splits a word without spaces around the web address in it.
fn split_address(word: &str) -> Option<(&str, &str)> {
    let lower = word.to_ascii_lowercase();
    let start = ["http://", "https://", "www."]
        .iter()
        .filter_map(|scheme| lower.find(scheme))
        .min()?;
    if word[..start].ends_with(char::is_alphanumeric) {
        return None;
    }
    // Punctuation at the end belongs to the sentence, unless it closes a bracket that was
    // opened in the address.
    let mut address = &word[start..];
    while let Some(last) = address.chars().next_back() {
        let balanced = address.matches('(').count() >= address.matches(')').count();
        let is_punctuation = is_stop(last) || is_closing(last) || matches!(last, ',' | ';' | ':');
        if !is_punctuation || (last == ')' && balanced) {
            break;
        }
        address = &address[..address.len() - last.len_utf8()];
    }
    Some((&word[..start], &word[start + address.len()..]))
}

/// A paragraph on one line, with single spaces and without web addresses. Also tells whether
/// it ends in an address.
fn clean(lines: &[&str]) -> (String, bool) {
    let mut text = String::new();
    let mut ends_in_address = false;
    for word in lines.iter().flat_map(|line| line.split_whitespace()) {
        let address = split_address(word);
        ends_in_address = address.is_some();
        let (mut before, mut after) = address.unwrap_or((word, ""));
        // Quotes and brackets around nothing but the address go with it.
        while let (Some(open), Some(close)) = (before.chars().next_back(), after.chars().next()) {
            if !PAIRS.contains(&(open, close)) {
                break;
            }
            before = &before[..before.len() - open.len_utf8()];
            after = &after[close.len_utf8()..];
        }
        if !before.is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(before);
        } else if text.is_empty() {
            continue;
        } else if text.ends_with(is_colon) && after.starts_with(is_stop) {
            // "Listen here: <address>." reads "Listen here."
            text.pop();
        }
        text.push_str(after);
    }
    (text, ends_in_address)
}

/// Whether the full stop after `before` belongs to an initial ("K. Dot") or an abbreviation
/// ("No. 2") instead of ending a sentence.
fn is_abbreviated(before: &str) -> bool {
    let word = before
        .rsplit(|c: char| c.is_whitespace() || matches!(c, '.' | '/' | '–' | '—'))
        .next()
        .unwrap_or_default()
        .trim_start_matches(|c: char| !c.is_alphanumeric());
    let mut chars = word.chars();
    let is_initial = chars
        .next()
        .is_some_and(|c| c.is_lowercase() || c.is_uppercase())
        && chars.next().is_none();
    is_initial || ABBREVIATIONS.contains(&word.to_lowercase().as_str())
}

/// The sentences of a paragraph on one line.
fn sentences(text: &str) -> Paragraph {
    let mut sentences = Vec::new();
    let mut start = 0;
    let mut at = 0;
    while let Some(found) = text[at..].find(is_stop) {
        let stop = at + found;
        let after_stops = text[stop..].trim_start_matches(is_stop);
        let stops = &text[stop..text.len() - after_stops.len()];
        let rest = after_stops.trim_start_matches(is_closing);
        at = text.len() - rest.len();

        // After a quote that is closed here, the stop is the end of what is quoted.
        let is_abbreviation =
            stops == "." && rest.len() == after_stops.len() && is_abbreviated(&text[..stop]);
        let next = rest.trim_start();
        let is_end = stops.contains(is_wide_stop)
            || (next.len() < rest.len() && next.starts_with(is_start) && !is_abbreviation);
        if is_end {
            sentences.push(text[start..at].to_owned());
            start = text.len() - next.len();
            at = start;
        }
    }
    if start < text.len() {
        sentences.push(text[start..].to_owned());
    }
    sentences
}

/// The readable part of an annotation's plain text, as sentences.
///
/// Web addresses and captions of pictures are left out. So are quotations that a sentence
/// ending in a colon introduces, with that sentence: plain text does not tell them from the
/// author's own words. A lone "?" means that nothing is written yet.
pub fn paragraphs(plain: &str) -> Vec<Paragraph> {
    if plain.trim() == "?" {
        return Vec::new();
    }
    let lines: Vec<&str> = plain.lines().collect();
    let mut paragraphs = Vec::new();
    let mut is_quotation = false;
    for lines in lines.split(|line| line.trim().is_empty()) {
        if lines.is_empty() {
            continue;
        }
        let (text, ends_in_address) = clean(lines);
        // The colon can be inside a quoted title: On “Harbour:”
        let has_colon = text.trim_end_matches(is_closing).ends_with(is_colon);
        // A colon before an address introduces that address, not the next paragraph.
        let introduces = has_colon && !ends_in_address;
        if std::mem::replace(&mut is_quotation, introduces) {
            continue;
        }
        if CAPTIONS.iter().any(|caption| text.starts_with(caption)) {
            is_quotation = false;
            continue;
        }
        let mut sentences = sentences(&text);
        if has_colon {
            sentences.pop();
        }
        if !sentences.is_empty() {
            paragraphs.push(sentences);
        }
    }
    paragraphs
}

/// `sentence` cut after the last word with which it stays within `limit` characters, "…"
/// included. A text without a space to cut at is cut inside.
fn shorten(sentence: &str, limit: usize) -> String {
    let end = sentence
        .char_indices()
        .nth(limit.saturating_sub(1))
        .map_or(sentence.len(), |(i, _)| i);
    let (kept, rest) = sentence.split_at(end);
    let kept = match kept.rfind(char::is_whitespace) {
        Some(space) if !rest.starts_with(char::is_whitespace) => &kept[..space],
        _ => kept,
    };
    let kept = kept.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-' | '–' | '—' | '.' | '…')
    });
    format!("{kept}…")
}

/// Sentences from number `from` on, counted through all paragraphs, while they fit into
/// `budget` characters with a space between them, and the number of the sentence to go on
/// with. There is at least one unless none is left; when it is longer than `hard`, it is
/// shortened.
pub fn excerpt(
    paragraphs: &[Paragraph],
    from: usize,
    budget: usize,
    hard: usize,
) -> (Vec<Paragraph>, usize) {
    let mut excerpt: Vec<Paragraph> = Vec::new();
    let mut next = from;
    let mut used = 0;
    let mut last_paragraph = None;
    let numbered = paragraphs
        .iter()
        .enumerate()
        .flat_map(|(i, sentences)| sentences.iter().map(move |s| (i, s)));
    for (paragraph, sentence) in numbered.skip(from) {
        let length = sentence.chars().count();
        if last_paragraph.is_none() && length > hard {
            return (vec![vec![shorten(sentence, hard)]], next + 1);
        }
        let space = usize::from(last_paragraph.is_some());
        if last_paragraph.is_some() && used + space + length > budget {
            break;
        }
        used += space + length;
        next += 1;
        if last_paragraph.replace(paragraph) != Some(paragraph) {
            excerpt.push(Vec::new());
        }
        if let Some(sentences) = excerpt.last_mut() {
            sentences.push(sentence.clone());
        }
    }
    (excerpt, next)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kept paragraphs, each with its sentences separated by `|`.
    fn read(plain: &str) -> Vec<String> {
        paragraphs(plain).iter().map(|p| p.join("|")).collect()
    }

    fn assert_reads(plain: &str, expected: &[&str]) {
        assert_eq!(read(plain), expected, "{plain:?}");
    }

    #[test]
    fn blank_lines_separate_paragraphs() {
        assert_reads(
            "The boat is\nold.  It\tleaks. \n \n\n\nNobody sails it.\r\n\r\nThe end.",
            &["The boat is old.|It leaks.", "Nobody sails it.", "The end."],
        );
    }

    #[test]
    fn texts_without_content_are_empty() {
        for plain in ["", " \n\n ", "?", " ?\n", "https://example.com/clip?t=20"] {
            assert_reads(plain, &[]);
        }
        assert_reads("Is it a boat?", &["Is it a boat?"]);
        assert_reads("??", &["??"]);
    }

    #[test]
    fn web_addresses_are_left_out() {
        assert_reads(
            "The boat sank.\n\nhttps://example.com/a\nwww.example.com/b\n\nIt was old.",
            &["The boat sank.", "It was old."],
        );
        assert_reads(
            "The film HTTP://example.com/a, shot (https://example.com/b_(c)) at sea, shows it \
             https://example.com/d. The boat (via https://example.com/e) sank.",
            &["The film, shot at sea, shows it.|The boat (via) sank."],
        );
        // Not addresses.
        assert_reads(
            "Awww. The http code is 404.",
            &["Awww.|The http code is 404."],
        );
    }

    #[test]
    fn captions_are_left_out() {
        assert_reads(
            "The boat.\n\nPictured: a boat\n\nPictured above, a sail.\n\nPicture: a mast\n\n\
             Image: an oar\n\nThe end.",
            &["The boat.", "The end."],
        );
        assert_reads(
            "Pictures of boats are rare.\n\nImages too. Image: none.",
            &["Pictures of boats are rare.", "Images too.|Image: none."],
        );
    }

    #[test]
    fn introduced_quotations_are_left_out() {
        assert_reads(
            "The boat is a symbol. On “Harbour” she sings:\n\nBoats are old\nBoats are cold\n\n\
             It returns later.",
            &["The boat is a symbol.", "It returns later."],
        );
        // The colon inside a quoted title, and a wide colon.
        assert_reads(
            "As on “Harbour:”\n\nBoats are old\n\nIt returns.",
            &["It returns."],
        );
        assert_reads("她唱：\n\nBoats are old\n\nIt returns.", &["It returns."]);
        // An introduced paragraph that introduces the next one.
        assert_reads(
            "Ana says:\n\nBo said:\n\nBoats!\n\nIt returns.",
            &["It returns."],
        );
        // An address or a caption is what the colon introduces.
        assert_reads("Watch:\n\nhttps://example.com\n\nThe end.", &["The end."]);
        assert_reads("She rows:\n\nPictured: a boat\n\nThe end.", &["The end."]);
        assert_reads("Watch:\nhttps://example.com\n\nThe end.", &["The end."]);
    }

    #[test]
    fn other_colons_change_nothing() {
        assert_reads(
            "It has one meaning: boats. She says:\nBoats are old\n\nThe end.",
            &[
                "It has one meaning: boats.|She says: Boats are old",
                "The end.",
            ],
        );
        assert_reads(
            "At 13:18 it sank.\n\nThe end.",
            &["At 13:18 it sank.", "The end."],
        );
        // The caption of a picture introduces nothing.
        assert_reads("Image:\n\nThe end.", &["The end."]);
    }

    #[test]
    fn a_colon_at_the_end_of_the_text_drops_its_sentence() {
        assert_reads("The boat is old. She sings:", &["The boat is old."]);
        assert_reads("She sings:", &[]);
    }

    #[test]
    fn sentences_end_at_stops() {
        for (plain, expected) in [
            (
                "It sank. Then it rose! Why? Nobody knows… Or so.",
                "It sank.|Then it rose!|Why?|Nobody knows…|Or so.",
            ),
            (
                "It sank... Then what?! Nothing.",
                "It sank...|Then what?!|Nothing.",
            ),
            // Closing quotes and brackets belong to the sentence.
            (
                "She calls it “home.” He does not. (It sank.) Then “Why?” “Because.”",
                "She calls it “home.”|He does not. (It sank.)|Then “Why?”|“Because.”",
            ),
            ("The “boat”. It sank.", "The “boat”.|It sank."),
            // What a sentence can start with.
            ("It sank. 40 people saw it.", "It sank.|40 people saw it."),
            (
                "Built in 2011. Then it sank.",
                "Built in 2011.|Then it sank.",
            ),
            ("It sank. Écoute. Ça coule.", "It sank.|Écoute.|Ça coule."),
            ("It sank. 船. \"Boat\"", "It sank.|船.|\"Boat\""),
            // No sentence starts here.
            (
                "The band “Boats!” played, e.g. in 9.5 m.p.h. winds. and so on",
                "The band “Boats!” played, e.g. in 9.5 m.p.h. winds. and so on",
            ),
            ("K.Dot and …And a Boat", "K.Dot and …And a Boat"),
        ] {
            assert_reads(plain, &[expected]);
        }
    }

    #[test]
    fn initials_and_abbreviations_do_not_end_sentences() {
        for plain in [
            "As K. Dot said",
            "“K. Dot” is a name",
            "It was No. 2 for a week",
            "Mr. Reed, Mrs. Reed, Ms. Reed, Dr. Reed and St. Ives",
            "Ana feat. Bo, Bo ft. Cy, Ana vs. Cy, Vol. 3, Pt. 2",
            "Reed Jr. Reed Sr. Reed",
            "The U.S. Navy (Dr. Reed)",
            "Other boats (ie. Ana's, eg. Bo's)",
        ] {
            assert_reads(plain, &[plain]);
        }
        for (plain, expected) in [
            ("I listen to R&B. It helps.", "I listen to R&B.|It helps."),
            (
                "It is by Lil-Z. He can’t. She can't. Ok.",
                "It is by Lil-Z.|He can’t.|She can't.|Ok.",
            ),
            ("It was plan B! Then C? Yes.", "It was plan B!|Then C?|Yes."),
            ("She said “No.” He left.", "She said “No.”|He left."),
            (
                "Boats, oars, etc. They sank.",
                "Boats, oars, etc.|They sank.",
            ),
            ("Number 3. It is mist. Most.", "Number 3.|It is mist.|Most."),
        ] {
            assert_reads(plain, &[expected]);
        }
    }

    #[test]
    fn wide_stops_always_end_a_sentence() {
        assert_reads(
            "船很旧。它沉了！「为什么？」没人知道。\n\nIt sank。then rose",
            &[
                "船很旧。|它沉了！|「为什么？」|没人知道。",
                "It sank。|then rose",
            ],
        );
    }

    /// Paragraphs of sentences with the given lengths.
    fn sized(paragraphs: &[&[usize]]) -> Vec<Paragraph> {
        let sentence = |&length: &usize| "é".repeat(length - 1) + ".";
        paragraphs
            .iter()
            .map(|lengths| lengths.iter().map(sentence).collect())
            .collect()
    }

    fn lengths(paragraphs: &[Paragraph]) -> Vec<Vec<usize>> {
        let length = |s: &String| s.chars().count();
        paragraphs
            .iter()
            .map(|p| p.iter().map(length).collect())
            .collect()
    }

    #[test]
    fn excerpt_takes_what_fits() {
        let text = sized(&[&[10, 10], &[10, 5], &[3]]);
        // 10 + 10 + 10 characters and two spaces.
        let (exact, next) = excerpt(&text, 0, 32, 50);
        assert_eq!((lengths(&exact), next), (vec![vec![10, 10], vec![10]], 3));
        let (less, next) = excerpt(&text, 0, 31, 50);
        assert_eq!((lengths(&less), next), (vec![vec![10, 10]], 2));
        // A later sentence that would fit is not taken out of order.
        let (all, next) = excerpt(&text, 0, 100, 100);
        assert_eq!((all, next), (text, 5));
    }

    #[test]
    fn excerpt_goes_on_from_a_sentence() {
        let text = sized(&[&[10, 11], &[12, 5], &[3]]);
        let (rest, next) = excerpt(&text, 1, 24, 50);
        assert_eq!((lengths(&rest), next), (vec![vec![11], vec![12]], 3));
        let (rest, next) = excerpt(&text, 3, 24, 50);
        assert_eq!((lengths(&rest), next), (vec![vec![5], vec![3]], 5));
        for past in [5, 9] {
            assert_eq!(excerpt(&text, past, 24, 50), (vec![], past));
        }
        assert_eq!(excerpt(&[], 0, 24, 50), (vec![], 0));
    }

    #[test]
    fn excerpt_has_at_least_one_sentence() {
        let text = sized(&[&[40, 2]]);
        for hard in [40, 50] {
            let (one, next) = excerpt(&text, 0, 20, hard);
            assert_eq!((lengths(&one), next), (vec![vec![40]], 1));
        }
    }

    #[test]
    fn long_sentences_are_shortened() {
        let short = |sentence: &str, hard| {
            let (text, next) =
                excerpt(&[vec![sentence.to_owned(), "Next.".to_owned()]], 0, 5, hard);
            assert_eq!(next, 1);
            assert!(text[0][0].chars().count() <= hard);
            text.concat().concat()
        };
        let sentence = "The boat, which is old, sank.";
        assert_eq!(short(sentence, 29), sentence);
        assert_eq!(short(sentence, 28), "The boat, which is old…");
        assert_eq!(short(sentence, 19), "The boat, which is…");
        assert_eq!(short(sentence, 18), "The boat, which…");
        assert_eq!(short(sentence, 12), "The boat…");
        // Without spaces there is no better place.
        assert_eq!(short("船很旧它沉了没人知道。", 6), "船很旧它沉…");
        // A later one is left for the next piece instead.
        let (text, next) = excerpt(&sized(&[&[4, 60]]), 0, 50, 50);
        assert_eq!((lengths(&text), next), (vec![vec![4]], 1));
    }
}
