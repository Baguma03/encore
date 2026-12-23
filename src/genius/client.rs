//! Asks the Genius API which song is playing, and for what is written about it.

use std::cmp::Reverse;
use std::fmt;
use std::fs;
use std::path::Path;
use std::time::Duration;

use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ureq::config::RedirectAuthHeaders;
use ureq::http::header::AUTHORIZATION;
use ureq::http::{HeaderValue, Request, Uri};

use crate::artists::names_match;
use crate::lyrics::align::words;
use crate::lyrics::search::strip_features;
use crate::lyrics::sources::{artists, derive_title, primary_artist};
use crate::lyrics::SongKey;

/// The only host that is sent requests, and with them the token.
const HOST: &str = "api.genius.com";
const USER_AGENT: &str = concat!("encore/", env!("CARGO_PKG_VERSION"));
/// Limit for a whole request, including name resolution and the response body.
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
/// Limit for the TCP connection itself, so an unreachable address fails fast.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long an idle connection is kept for the next song.
const MAX_IDLE_AGE: Duration = Duration::from_secs(300);

/// Referents asked for at a time, the most the API gives.
const PAGE_SIZE: usize = 50;
const MAX_PAGES: usize = 6;
/// Equally good hits that are asked for their album.
const MAX_ALBUMS: usize = 3;

/// Words that tell one release of a recording from another. Years count as well.
const RELEASE_WORDS: [&str; 17] = [
    "explicit",
    "clean",
    "remaster",
    "remastered",
    "version",
    "album",
    "single",
    "original",
    "deluxe",
    "edition",
    "bonus",
    "track",
    "mono",
    "stereo",
    "official",
    "audio",
    "video",
];
/// Titles that an artist gives to a track of many albums.
const COMMON_TITLES: [&str; 7] = [
    "intro",
    "outro",
    "interlude",
    "skit",
    "prelude",
    "freestyle",
    "untitled",
];

/// The access token for the Genius API. It is readable in this module only.
pub struct Token(String);

impl Token {
    /// The token in the file at `path`, or `None` when there is no usable one.
    pub fn read(path: &Path) -> Option<Self> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => {
                log::warn!("failed to read {}: {e}", path.display());
                return None;
            }
        };
        let token = bytes.trim_ascii();
        if token.is_empty() {
            return None;
        }
        if !token.iter().all(u8::is_ascii_graphic) {
            log::warn!("{} does not hold a Genius token", path.display());
            return None;
        }
        String::from_utf8(token.to_vec()).ok().map(Self)
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(..)")
    }
}

/// Why Genius gave no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The token is not accepted.
    Refused,
    /// Too many requests.
    Busy,
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused => f.write_str("the token was not accepted"),
            Self::Busy => f.write_str("too many requests"),
            Self::Failed(reason) => f.write_str(reason),
        }
    }
}

/// An answer of the API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    /// Empty unless the status is a success.
    pub body: String,
}

/// Sends requests to the API.
pub trait Api {
    /// Gets `path`, which starts with a slash and can have a query.
    fn get(&self, path: &str) -> Result<Reply, Error>;
}

/// The API over the network.
#[derive(Debug)]
pub struct Client {
    agent: ureq::Agent,
    token: Token,
}

impl Client {
    pub fn new(token: Token) -> Self {
        let agent = ureq::Agent::config_builder()
            .https_only(true)
            // Redirects and error statuses are answers like any other.
            .max_redirects(0)
            .redirect_auth_headers(RedirectAuthHeaders::Never)
            .http_status_as_error(false)
            .timeout_global(Some(HTTP_TIMEOUT))
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .max_idle_age(MAX_IDLE_AGE)
            .user_agent(USER_AGENT)
            .build()
            .new_agent();
        Self { agent, token }
    }

    /// The request for `path`. The address is put together from its parts, so that no path can
    /// lead to another host.
    fn request(&self, path: &str) -> Result<Request<()>, Error> {
        let bad_path = || Error::Failed(format!("not a path: {path:?}"));
        if !path.starts_with('/') {
            return Err(bad_path());
        }
        let uri = Uri::builder()
            .scheme("https")
            .authority(HOST)
            .path_and_query(path)
            .build()
            .map_err(|_| bad_path())?;
        let mut bearer = HeaderValue::from_str(&format!("Bearer {}", self.token.0))
            .map_err(|_| Error::Failed("the token does not fit into a header".into()))?;
        // Keeps the value out of the header's debug output.
        bearer.set_sensitive(true);
        Request::get(uri)
            .header(AUTHORIZATION, bearer)
            .body(())
            .map_err(|_| bad_path())
    }
}

impl Api for Client {
    fn get(&self, path: &str) -> Result<Reply, Error> {
        // No error of ureq quotes a header of the request.
        let failed = |e: ureq::Error| Error::Failed(e.to_string());
        let mut response = self.agent.run(self.request(path)?).map_err(failed)?;
        let status = response.status();
        let body = if status.is_success() {
            response.body_mut().read_to_string().map_err(failed)?
        } else {
            String::new()
        };
        Ok(Reply {
            status: status.as_u16(),
            body,
        })
    }
}

/// The body at `path`, or `None` on a 404.
fn get(api: &dyn Api, path: &str) -> Result<Option<String>, Error> {
    let reply = api.get(path)?;
    match reply.status {
        200..=299 => Ok(Some(reply.body)),
        404 => Ok(None),
        401 | 403 => Err(Error::Refused),
        429 => Err(Error::Busy),
        status => Err(Error::Failed(format!("HTTP status {status}"))),
    }
}

/// The `response` of an answer.
fn parse(json: &str) -> Result<Value, Error> {
    let mut value: Value =
        serde_json::from_str(json).map_err(|e| Error::Failed(format!("not JSON: {e}")))?;
    Ok(value
        .get_mut("response")
        .map(Value::take)
        .unwrap_or_default())
}

/// The list `name` of a `response`.
fn list<'a>(response: &'a Value, name: &str) -> Result<&'a Vec<Value>, Error> {
    response[name]
        .as_array()
        .ok_or_else(|| Error::Failed(format!("no {name} in the answer")))
}

// ---------------------------------------------------------------------------------------------
// Finding the song

/// A song found by a search.
#[derive(Debug, PartialEq)]
struct Hit {
    id: u64,
    title: String,
    primary: Vec<String>,
    featured: Vec<String>,
}

/// The songs in the answer to a search, best first.
fn parse_search(json: &str) -> Result<Vec<Hit>, Error> {
    let names = |artists: &Value| -> Vec<String> {
        let artists = artists.as_array().into_iter().flatten();
        artists
            .filter_map(|a| a["name"].as_str())
            .map(str::to_owned)
            .collect()
    };
    let response = parse(json)?;
    Ok(list(&response, "hits")?
        .iter()
        .filter(|hit| hit["type"] == "song")
        .filter_map(|hit| {
            let song = &hit["result"];
            let mut primary = names(&song["primary_artists"]);
            if primary.is_empty() {
                primary.push(song["primary_artist"]["name"].as_str()?.to_owned());
            }
            Some(Hit {
                id: song["id"].as_u64()?,
                title: song["title"].as_str()?.to_owned(),
                primary,
                featured: names(&song["featured_artists"]),
            })
        })
        .collect())
}

/// A song's own record.
#[derive(Debug, PartialEq)]
struct Song {
    about: String,
    album: String,
    /// The address of its page, when that is a usable one.
    url: Option<String>,
}

/// `url` if it is the address of a page on genius.com, to be opened in a browser.
pub fn page_address(url: &str) -> Option<&str> {
    let is_plain = |c: char| !c.is_control() && !c.is_whitespace();
    (url.starts_with("https://genius.com/") && url.chars().all(is_plain)).then_some(url)
}

/// The song in the answer to a request for one; fields it lacks are empty.
fn parse_song(json: &str) -> Result<Song, Error> {
    let response = parse(json)?;
    let song = &response["song"];
    if !song.is_object() {
        return Err(Error::Failed("no song in the answer".into()));
    }
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    Ok(Song {
        about: text(&song["description"]["plain"]),
        album: text(&song["album"]["name"]),
        url: song["url"]
            .as_str()
            .and_then(page_address)
            .map(str::to_owned),
    })
}

/// The song `id`, or `None` when there is none.
fn song(api: &dyn Api, id: u64) -> Result<Option<Song>, Error> {
    get(api, &format!("/songs/{id}?text_format=plain"))?
        .map(|json| parse_song(&json))
        .transpose()
}

/// Whether an artist called `name` on one side is `other` on the other. A note in brackets
/// after a name, which tells artists of one name apart, does not count.
fn is_artist(name: &str, other: &str) -> bool {
    fn plain(name: &str) -> &str {
        let name = name.trim();
        let open = match name.chars().last() {
            Some(')') => name.rfind('('),
            Some(']') => name.rfind('['),
            _ => None,
        };
        match open.map(|at| name[..at].trim_end()) {
            Some(plain) if !plain.is_empty() => plain,
            _ => name,
        }
    }
    names_match(plain(name), plain(other))
}

/// A piece of a title, in lowercase.
struct Piece<'a> {
    text: &'a str,
    /// In brackets or after a dash.
    extra: bool,
}

/// The byte after the bracket that closes the one `text` starts with.
fn group_end(text: &str) -> Option<usize> {
    let (open, close) = match text.chars().next()? {
        '(' => ('(', ')'),
        '[' => ('[', ']'),
        _ => return None,
    };
    let mut depth = 0;
    for (at, c) in text.char_indices() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(at + 1);
            }
        }
    }
    None
}

/// Splits a title at its bracket groups and at ` - `.
fn pieces(title: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let (mut start, mut at, mut extra) = (0, 0, false);
    while let Some(c) = title[at..].chars().next() {
        let group = group_end(&title[at..]);
        if group.is_none() && !title[at..].starts_with(" - ") {
            at += c.len_utf8();
            continue;
        }
        pieces.push(Piece {
            text: &title[start..at],
            extra,
        });
        if let Some(len) = group {
            pieces.push(Piece {
                text: &title[at..at + len],
                extra: true,
            });
            at += len;
            start = at;
            extra = false;
        } else {
            // The space after the dash stays, as credits are looked for behind one.
            at += 2;
            start = at;
            extra = true;
        }
    }
    pieces.push(Piece {
        text: &title[start..],
        extra,
    });
    pieces.retain(|p| !p.text.trim().is_empty());
    pieces
}

/// Whether a piece of a title is a bracket group that credits artists with "with", all of them
/// among `names`. In "Stay (With Me)" it is part of the title.
fn is_with_credit(piece: &str, names: &[&str]) -> Option<bool> {
    let inner = piece.strip_prefix(['(', '['])?.strip_suffix([')', ']'])?;
    let credit = inner.trim_start().strip_prefix("with ")?;
    let known = |artist: &str| names.iter().any(|name| is_artist(artist, name));
    Some(known(credit) || artists(credit).into_iter().all(known))
}

fn is_release_word(word: &str) -> bool {
    let is_year = word.len() == 4
        && (word.starts_with("19") || word.starts_with("20"))
        && word.bytes().all(|b| b.is_ascii_digit());
    is_year || RELEASE_WORDS.contains(&word)
}

/// Whether the credit after a word such as "feat." names only artists among `names`.
fn is_credited(credit: &str, names: &[&str]) -> bool {
    let known = |artist: &str| names.iter().any(|name| is_artist(artist, name));
    let credit = credit.replace(", and ", " and ");
    known(&credit)
        || artists(&credit)
            .into_iter()
            .all(|artist| known(artist) || artist.split(" and ").all(known))
}

/// Whether "ft" stands for feet, as in "6 Ft Deep": it follows a number.
fn is_measure(before: &str, credit: &str) -> bool {
    let is_number = |word: &String| word.bytes().all(|b| b.is_ascii_digit());
    credit.starts_with("ft") && words(before).last().is_some_and(is_number)
}

/// A piece of a title, in lowercase, without the credits in it. A bracket group that starts
/// like one is a credit. Without brackets, as in "Tide feat. Ilse", only `names` tell a credit
/// from a part of the title, as in "6 Ft Deep". `is_credit` gets the text before and after the
/// place for those that name others.
fn without_credits(piece: &str, names: &[&str], is_credit: fn(&str, &str) -> bool) -> String {
    let mut from = 0;
    loop {
        let rest = &piece[from..];
        let kept = strip_features(rest);
        // `strip_features` takes away bracket groups, or all from the space before a credit on.
        let tail = rest.strip_prefix(kept.as_str());
        let Some(tail) = tail.and_then(|tail| tail.strip_prefix(' ')) else {
            return format!("{}{kept}", &piece[..from]);
        };
        let at = from + kept.len();
        let (before, credit) = (&piece[..at], tail.trim_end());
        let artists = credit.split_once(['.', ' ']).map_or("", |(_, names)| names);
        // The bracket around the piece.
        let artists = if piece.starts_with(['(', '[']) {
            artists.strip_suffix([')', ']']).unwrap_or(artists)
        } else {
            artists
        };
        if is_credited(artists, names) || is_credit(before, credit) {
            return before.to_owned();
        }
        from = at + 1;
    }
}

/// The pieces of a title, in lowercase, without credits and without what only tells releases
/// apart at its end. What makes it another recording or text stays: "live", "remix", the name
/// of a translation. `names` are the artists that can be credited, and `is_credit` is that of
/// [`without_credits`].
fn base(title: &str, names: &[&str], is_credit: fn(&str, &str) -> bool) -> Vec<String> {
    let title = title.trim().to_lowercase();
    let mut kept: Vec<(String, bool)> = Vec::new();
    for piece in pieces(&title) {
        let text = match is_with_credit(piece.text, names) {
            Some(true) => continue,
            Some(false) => piece.text.to_owned(),
            None => without_credits(piece.text, names, is_credit),
        };
        // Only a title itself can do without words, like "?".
        if !words(&text).is_empty() || (kept.is_empty() && !text.trim().is_empty()) {
            kept.push((text.trim().to_owned(), piece.extra));
        }
    }
    while kept.len() > 1
        && kept.last().is_some_and(|(text, extra)| {
            *extra && words(text).iter().all(|word| is_release_word(word))
        })
    {
        kept.pop();
    }
    if kept.is_empty() {
        return vec![title];
    }
    kept.into_iter().map(|(text, _)| text).collect()
}

/// The words titles are compared by. A title without any is compared as it is written.
fn title_words(pieces: &[String]) -> Vec<String> {
    let mut all = Vec::new();
    for (i, piece) in pieces.iter().enumerate() {
        let found = words(piece);
        if i == 0 && found.is_empty() {
            all.push(piece.trim().to_lowercase());
        }
        all.extend(found);
    }
    all
}

/// Whether two titles have the same words, wherever these are divided: "Night Call" is
/// "Nightcall".
fn same_title(a: &[String], b: &[String]) -> bool {
    a == b || a.concat() == b.concat()
}

fn same_album(a: &str, b: &str) -> bool {
    let words = |album: &str| title_words(&[album.to_owned()]);
    !a.trim().is_empty() && words(a) == words(b)
}

/// Whether a title is one that many albums have a track of, like "Intro" or "Skit 2".
fn is_common(title: &[String]) -> bool {
    let is_number = |word: &&String| word.bytes().all(|b| b.is_ascii_digit());
    let numbers = title.iter().filter(is_number).count();
    let common = title
        .iter()
        .filter(|word| COMMON_TITLES.contains(&word.as_str()))
        .count();
    common > 0 && numbers <= 1 && common + numbers == title.len()
}

/// The song that is looked for.
struct Wanted<'a> {
    title: &'a str,
    /// The whole artist tag.
    tag: &'a str,
    artists: Vec<&'a str>,
}

/// How well a hit matches, the better the greater.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    /// All artists of the tag are primary ones.
    joint: bool,
    /// The titles are the same including credits and releases.
    exact: bool,
}

impl Wanted<'_> {
    /// The words of `title`, the one looked for or that of `hit`, without the credits of their
    /// artists and those that `is_credit` accepts.
    fn words(&self, title: &str, hit: &Hit, is_credit: fn(&str, &str) -> bool) -> Vec<String> {
        let credited = hit.primary.iter().chain(&hit.featured);
        let names: Vec<&str> = credited
            .map(String::as_str)
            .chain(self.artists.iter().copied())
            .chain([self.tag])
            .collect();
        title_words(&base(title, &names, is_credit))
    }

    /// The words of a title that both must have.
    fn base_words(&self, title: &str, hit: &Hit) -> Vec<String> {
        self.words(title, hit, |_, _| false)
    }

    /// `None` when the hit is another song, or another version of this one.
    fn rank(&self, hit: &Hit) -> Option<Rank> {
        let is_primary = |artist: &str| hit.primary.iter().any(|name| is_artist(artist, name));
        let is_featured = |artist: &str| hit.featured.iter().any(|name| is_artist(artist, name));
        let mut artists = self.artists.iter();
        let joint = is_primary(self.tag) || artists.clone().all(|artist| is_primary(artist));
        let credited = artists.clone().any(|artist| is_primary(artist))
            && artists.all(|artist| is_primary(artist) || is_featured(artist));
        if !joint && !credited {
            return None;
        }
        if !same_title(
            &self.base_words(self.title, hit),
            &self.base_words(&hit.title, hit),
        ) {
            return None;
        }
        let whole = |title: &str| title_words(&[title.to_owned()]);
        Some(Rank {
            joint,
            exact: same_title(&whole(self.title), &whole(&hit.title)),
        })
    }
}

/// The id of the song on Genius, or `None` when it is not there or not told apart from others
/// with certainty: no song is better than another one's notes. A song without an artist is not
/// looked up.
pub fn find_song(api: &dyn Api, key: &SongKey) -> Result<Option<u64>, Error> {
    let title = derive_title(key);
    let tag = key.artist.trim();
    let mut artists = artists(tag);
    artists.retain(|artist| !artist.is_empty());
    if title.is_empty() || artists.is_empty() {
        return Ok(None);
    }
    let wanted = Wanted {
        title: &title,
        tag,
        artists,
    };
    // What looks like a credit is left out whoever it names, as the search needs few words.
    let query = base(&title, &wanted.artists, |before, credit| {
        !is_measure(before, credit)
    })
    .join(" ");
    let query = format!("{} {query}", primary_artist(tag));
    let query = utf8_percent_encode(query.trim(), NON_ALPHANUMERIC);
    let Some(json) = get(api, &format!("/search?q={query}"))? else {
        return Ok(None);
    };

    let hits = parse_search(&json)?;
    let ranked: Vec<(Rank, &Hit)> = hits
        .iter()
        .filter_map(|hit| Some((wanted.rank(hit)?, hit)))
        .collect();
    let best = ranked.iter().map(|&(rank, _)| rank).max();
    let mut ids: Vec<u64> = Vec::new();
    let mut common = false;
    for (rank, hit) in ranked {
        if Some(rank) == best && !ids.contains(&hit.id) {
            ids.push(hit.id);
            // An "Intro feat. Ilse" is common even when nothing else names Ilse.
            common |= is_common(&wanted.words(&hit.title, hit, |_, _| true));
        }
    }
    if let ([id], false) = (&ids[..], common) {
        return Ok(Some(*id));
    }

    // The album decides.
    if key.album.trim().is_empty() {
        return Ok(None);
    }
    let mut found = Vec::new();
    for id in ids.into_iter().take(MAX_ALBUMS) {
        if song(api, id)?.is_some_and(|song| same_album(&key.album, &song.album)) {
            found.push(id);
        }
    }
    Ok(match found[..] {
        [id] => Some(id),
        _ => None,
    })
}

// ---------------------------------------------------------------------------------------------
// What is written about a song

/// The texts about a song, as Genius has them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fetched {
    /// The address of the song's page, empty when the answer had no usable one. `None` in
    /// a cached answer that does not tell.
    pub url: Option<String>,
    pub about: String,
    pub notes: Vec<Annotation>,
}

/// An annotation, not yet placed on a line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: u64,
    /// The lyrics it explains, which can be several lines.
    pub fragment: String,
    pub text: String,
    /// Written or confirmed by the artist.
    pub verified: bool,
    pub votes: i64,
}

/// The annotations in one page of referents, at most one for each, and the number of referents
/// in it. Referents are the annotated places of a song.
fn parse_referents(json: &str) -> Result<(usize, Vec<Annotation>), Error> {
    let response = parse(json)?;
    let referents = list(&response, "referents")?;
    let notes = referents
        .iter()
        .filter(|referent| referent["is_description"] != true)
        .filter_map(|referent| {
            let fragment = referent["fragment"].as_str()?;
            referent["annotations"]
                .as_array()?
                .iter()
                .filter_map(|annotation| {
                    let verified = annotation["verified"] == true;
                    if !verified && annotation["state"] != "accepted" {
                        return None;
                    }
                    Some(Annotation {
                        id: annotation["id"].as_u64()?,
                        fragment: fragment.to_owned(),
                        text: annotation["body"]["plain"].as_str()?.to_owned(),
                        verified,
                        votes: annotation["votes_total"].as_i64().unwrap_or(0),
                    })
                })
                .min_by_key(|note| Reverse((note.verified, note.votes)))
        })
        .collect();
    Ok((referents.len(), notes))
}

/// The page's address, the About text and the annotations of the song `id`, or `None` when there
/// is no such song.
pub fn fetch(api: &dyn Api, id: u64) -> Result<Option<Fetched>, Error> {
    let Some(Song { about, url, .. }) = song(api, id)? else {
        return Ok(None);
    };
    let mut notes = Vec::new();
    for page in 1..=MAX_PAGES {
        let path =
            format!("/referents?song_id={id}&text_format=plain&per_page={PAGE_SIZE}&page={page}");
        let json = get(api, &path)?.ok_or_else(|| Error::Failed("HTTP status 404".into()))?;
        let (referents, found) = parse_referents(&json)?;
        notes.extend(found);
        if referents < PAGE_SIZE {
            break;
        }
    }
    Ok(Some(Fetched {
        url: Some(url.unwrap_or_default()),
        about,
        notes,
    }))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use serde_json::json;
    use ureq::config::AutoHeaderValue;

    use super::*;
    use crate::lyrics::sources::tests::temp_dir;

    const TOKEN: &str = "invented-Token_123";

    fn client() -> Client {
        Client::new(Token(TOKEN.into()))
    }

    /// Answers from a list, by the beginning of the path; anything else is a 404.
    #[derive(Default)]
    struct Fake {
        replies: Vec<(String, u16, String)>,
        asked: RefCell<Vec<String>>,
    }

    impl Fake {
        fn with(mut self, path: &str, status: u16, body: impl ToString) -> Self {
            self.replies.push((path.into(), status, body.to_string()));
            self
        }

        fn search(hits: &[Value]) -> Self {
            Self::default().with("/search?q=", 200, answer(json!({ "hits": hits })))
        }

        fn album(self, id: u64, album: &str) -> Self {
            let song = json!({"song": {"id": id, "album": {"name": album}}});
            self.with(&format!("/songs/{id}?"), 200, answer(song))
        }

        fn asked(&self) -> Vec<String> {
            self.asked.borrow().clone()
        }
    }

    impl Api for Fake {
        fn get(&self, path: &str) -> Result<Reply, Error> {
            self.asked.borrow_mut().push(path.to_owned());
            let reply = self.replies.iter().find(|(p, ..)| path.starts_with(p));
            Ok(match reply {
                Some((_, status, body)) => Reply {
                    status: *status,
                    body: body.clone(),
                },
                None => Reply {
                    status: 404,
                    body: String::new(),
                },
            })
        }
    }

    fn answer(response: Value) -> Value {
        json!({"meta": {"status": 200}, "response": response})
    }

    fn hit(id: u64, title: &str, primary: &[&str], featured: &[&str]) -> Value {
        let artists = |names: &[&str]| -> Vec<Value> {
            names.iter().map(|name| json!({ "name": name })).collect()
        };
        json!({"type": "song", "result": {
            "id": id,
            "title": title,
            "primary_artist": {"name": primary[0]},
            "primary_artists": artists(primary),
            "featured_artists": artists(featured),
        }})
    }

    fn key(artist: &str, title: &str, album: &str) -> SongKey {
        SongKey {
            file: String::new(),
            artist: artist.into(),
            title: title.into(),
            album: album.into(),
            duration: None,
        }
    }

    fn find(api: &Fake, artist: &str, title: &str, album: &str) -> Option<u64> {
        find_song(api, &key(artist, title, album)).unwrap()
    }

    /// Whether `title` by one artist finds a hit called `other` by the same one.
    fn finds(title: &str, other: &str) -> bool {
        let api = Fake::search(&[hit(1, other, &["Nora Vale"], &[])]);
        find(&api, "Nora Vale", title, "").is_some()
    }

    /// The same for the artist tag and the artists of the hit.
    fn finds_artist(tag: &str, primary: &[&str], featured: &[&str]) -> bool {
        let api = Fake::search(&[hit(1, "Paper Boats", primary, featured)]);
        find(&api, tag, "Paper Boats", "").is_some()
    }

    #[test]
    fn token_files() {
        let dir = temp_dir("genius-token");
        let path = dir.join("token");
        assert!(Token::read(&path).is_none());
        let read = |bytes: &[u8]| {
            fs::write(&path, bytes).unwrap();
            Token::read(&path).map(|token| token.0)
        };
        assert_eq!(read(b"abc-1_2").as_deref(), Some("abc-1_2"));
        assert_eq!(read(b" \t abc \r\n\n").as_deref(), Some("abc"));
        for bad in [
            &b""[..],
            b" \n",
            b"ab c",
            b"ab\nc",
            b"ab\x07",
            b"ab\xff",
            "abé".as_bytes(),
        ] {
            assert_eq!(read(bad), None, "{bad:?}");
        }
        // A folder is no token either.
        assert!(Token::read(&dir).is_none());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn token_is_not_in_debug_output() {
        assert_eq!(format!("{:?}", Token(TOKEN.into())), "Token(..)");
        let client = client();
        let request = client.request("/search?q=a").unwrap();
        for text in [
            format!("{client:?}"),
            format!("{client:#?}"),
            format!("{:?}", client.agent),
            format!("{request:?}"),
            format!("{:?}", client.request("nowhere")),
        ] {
            assert!(!text.contains(TOKEN), "{text}");
        }
    }

    #[test]
    fn agent_settings() {
        let client = client();
        let config = client.agent.config();
        assert!(config.https_only());
        assert_eq!(config.max_redirects(), 0);
        assert_eq!(config.redirect_auth_headers(), RedirectAuthHeaders::Never);
        assert!(!config.http_status_as_error());
        assert_eq!(config.timeouts().global, Some(HTTP_TIMEOUT));
        assert_eq!(config.timeouts().connect, Some(CONNECT_TIMEOUT));
        assert_eq!(config.max_idle_age(), MAX_IDLE_AGE);
        assert!(matches!(
            config.user_agent(),
            AutoHeaderValue::Provided(agent) if **agent == USER_AGENT
        ));
    }

    #[test]
    fn requests_go_to_the_api_only() {
        let client = client();
        for path in [
            "/search?q=a%20b",
            "//example.com/x",
            "/@example.com/",
            "/http://example.com/",
            "/..//example.com",
        ] {
            let request = client.request(path).unwrap();
            assert_eq!(request.uri().scheme_str(), Some("https"));
            assert_eq!(request.uri().authority().unwrap(), HOST, "{path}");
            assert_eq!(request.uri().path_and_query().unwrap(), path);
            assert_eq!(request.method(), "GET");
            assert_eq!(request.headers().len(), 1);
            let bearer = &request.headers()[AUTHORIZATION];
            assert_eq!(bearer, &format!("Bearer {TOKEN}"));
            assert!(bearer.is_sensitive());
        }
        for path in [
            "",
            "search",
            "@example.com/",
            ".example.com/",
            ":80/",
            "https://example.com/",
            "/a b",
            "/a\r\nHost: example.com",
        ] {
            assert!(
                matches!(client.request(path), Err(Error::Failed(_))),
                "{path:?}"
            );
        }
    }

    #[test]
    fn searches_for_first_artist_and_plain_title() {
        let api = Fake::search(&[]);
        let title = "Don't & Go (feat. Ilse Brandt) - Remastered 2011";
        assert_eq!(find(&api, "Nora Vale, Tom Reed", title, ""), None);
        assert_eq!(api.asked(), ["/search?q=Nora%20Vale%20don%27t%20%26%20go"]);
    }

    #[test]
    fn nothing_is_asked_without_artist_or_title() {
        let api = Fake::search(&[hit(1, "Paper Boats", &["Nora Vale"], &[])]);
        assert_eq!(find(&api, " ", "Paper Boats", ""), None);
        assert_eq!(find(&api, "Nora Vale", " ", ""), None);
        assert!(api.asked().is_empty());
        assert_eq!(find(&api, "Nora Vale", "Paper Boats", ""), Some(1));
        assert_eq!(api.asked().len(), 1);
    }

    #[test]
    fn titles_of_one_song() {
        for (title, other) in [
            ("Paper Boats", "Paper Boats"),
            ("paper boats!", "PAPER BOATS."),
            ("Café Nuit", "Cafe Nuit"),
            ("Paper Boats (feat. Ilse Brandt)", "Paper Boats"),
            ("Paper Boats", "Paper Boats (Ft. Ilse Brandt)"),
            ("Paper Boats [Featuring Ilse (Brandt)]", "Paper Boats"),
            ("Paper Boats (Explicit)", "Paper Boats"),
            ("Paper Boats", "Paper Boats [Clean]"),
            ("Paper Boats - Remastered 2011", "Paper Boats"),
            ("Paper Boats - 2011 Remaster", "Paper Boats"),
            ("Paper Boats (1999) - Single Version", "Paper Boats"),
            (
                "Paper Boats (Deluxe Edition) (feat. Ilse) [Bonus Track]",
                "Paper Boats",
            ),
            ("Night Call", "Nightcall"),
            ("Nightcall", "Night Call"),
            ("Paper Boats - Live", "Paper Boats (Live)"),
            ("Paper Boats (Live) - Remastered", "Paper Boats (Live)"),
            ("Stay (With Me)", "Stay (With Me)"),
            ("?", "?"),
            ("? (Explicit)", "?"),
            ("? (feat. Ilse)", "?"),
            ("6 Ft Deep", "6 Ft Deep"),
            ("6 Ft. Deep", "6 ft deep"),
            ("6 Ft Deep (feat. Ilse)", "6 Ft Deep"),
            ("Tide feat. Nora Vale", "Tide"),
            ("!!!", "!!!"),
            // Words of a release that are all of the title.
            ("Original", "Original"),
            ("1999", "1999 (Remastered)"),
            ("(Single)", "(Single)"),
        ] {
            assert!(finds(title, other), "{title:?}, {other:?}");
        }
    }

    #[test]
    fn titles_of_other_songs() {
        for (title, other) in [
            ("Paper Boats", "Paper Planes"),
            ("Paper Boats", "Paper Boats (Tom Reed Remix)"),
            ("Paper Boats", "Paper Boats (Live at the Pier 2022)"),
            ("Paper Boats", "Paper Boats - Live"),
            ("Paper Boats (Live)", "Paper Boats"),
            ("Paper Boats feat. Ilse (Live)", "Paper Boats"),
            ("Paper Boats feat. Ilse - Live", "Paper Boats"),
            ("Paper Boats (Live feat. Ilse)", "Paper Boats"),
            ("Paper Boats", "Paper Boats (Radio Edit)"),
            ("Paper Boats", "Paper Boats (Sped Up)"),
            ("Paper Boats", "Paper Boats (Slowed)"),
            ("Paper Boats", "Paper Boats (Acoustic)"),
            ("Paper Boats", "Paper Boats (Instrumental)"),
            ("Paper Boats", "Paper Boats (Cover)"),
            ("Paper Boats", "Paper Boats (Original Mix)"),
            ("Paper Boats", "Paper Boats (Deutsche Übersetzung)"),
            ("Paper Boats", "Nora Vale - Paper Boats"),
            ("Paper Boats", "Paper Boats, Pt. 2"),
            ("Stay", "Stay (With Me)"),
            ("Stay (With Me)", "Stay"),
            ("!", "?"),
            ("?", "!"),
            ("! (Live)", "? (Live)"),
            ("Original", "Single"),
            ("1999", "2001"),
            ("6 Ft Deep", "6 Ft Under"),
            ("6 Ft Deep", "6"),
            ("Grave (6 Ft Deep)", "Grave (6 Ft Under)"),
            // Nobody names the artist.
            ("Tide feat. Ilse", "Tide"),
            ("Tide", "Tide ft Ilse"),
            ("Tide (Live feat. Ilse)", "Tide (Live)"),
        ] {
            assert!(!finds(title, other), "{title:?}, {other:?}");
        }
    }

    #[test]
    fn credits_without_brackets_name_known_artists() {
        let found = |tag, title, other, primary: &[&str], featured: &[&str]| {
            let api = Fake::search(&[hit(1, other, primary, featured)]);
            find(&api, tag, title, "").is_some()
        };
        let (nora, ilse) = (&["Nora Vale"][..], &["Ilse"][..]);
        for title in [
            "Tide feat. Ilse",
            "Tide feat Ilse",
            "Tide ft. Ilse",
            "Tide ft Ilse",
            "Tide featuring Ilse",
            "Tide feat. ILSE - Remastered",
            "Tide - feat. Ilse",
        ] {
            // The hit names her as one of its artists, or the tag does.
            assert!(found("Nora Vale", title, "Tide", nora, ilse), "{title}");
            assert!(found("Nora Vale", "Tide", title, nora, ilse), "{title}");
            let both = &["Nora Vale", "Ilse"];
            assert!(found("Nora Vale", title, "Tide", both, &[]), "{title}");
            let tag = "Nora Vale feat. Ilse";
            assert!(found(tag, title, "Tide", nora, ilse), "{title}");
            assert!(!found("Nora Vale", title, "Tide", nora, &["Bo"]), "{title}");
        }

        let more = &["Ilse", "Bo", "Cy"][..];
        for title in [
            "Tide ft. Ilse and Bo",
            "Tide ft. Ilse & Bo",
            "Tide feat. Ilse, Bo and Cy",
            "Tide feat. Ilse, Bo, and Cy",
        ] {
            assert!(found("Nora Vale", title, "Tide", nora, more), "{title}");
            assert!(!found("Nora Vale", title, "Tide", nora, ilse), "{title}");
        }
        let title = "Tide feat. Ilse and the Gulls";
        let band = &["Ilse and the Gulls"];
        assert!(found("Nora Vale", title, "Tide", nora, band));
        assert!(!found("Nora Vale", title, "Tide", nora, ilse));

        // More than names, which makes it another recording.
        for title in ["Tide feat. Ilse Live", "Tide feat. Ilse - Live"] {
            assert!(!found("Nora Vale", title, "Tide", nora, ilse), "{title}");
        }
        let live = "Tide (Live feat. Ilse)";
        assert!(found("Nora Vale", live, "Tide (Live)", nora, ilse));
        assert!(!found("Nora Vale", live, "Tide", nora, ilse));

        // A credit behind a part of the title that looks like one.
        let deep = "6 Ft Deep feat. Ilse";
        assert!(found("Nora Vale", deep, "6 Ft Deep", nora, ilse));
        assert!(!found("Nora Vale", deep, "6 Ft Under", nora, ilse));
        assert!(!found("Nora Vale", deep, "6", nora, ilse));
    }

    #[test]
    fn searches_without_credits() {
        for (title, query) in [
            ("6 Ft Deep", "6 ft deep"),
            ("6 Ft. Deep", "6 ft. deep"),
            ("Grave (6 Ft Deep)", "grave (6 ft deep)"),
            ("6 Ft Deep feat. Bo", "6 ft deep"),
            ("Tide feat. Ilse", "tide"),
            ("Tide ft Bo", "tide"),
            ("Tide feat. Ilse Live", "tide"),
            ("Tide (feat. Bo)", "tide"),
            ("Tide (Live feat. Bo)", "tide (live"),
            ("Tide (with Ilse)", "tide"),
            ("Tide (with Bo)", "tide (with bo)"),
            ("Six Ft Deep", "six"),
            ("1999 feat. Bo", "1999"),
            // After a number, but an artist of the tag.
            ("1999 ft. Ilse", "1999"),
        ] {
            let api = Fake::search(&[]);
            assert_eq!(find(&api, "Nora Vale, Ilse", title, ""), None);
            let query = format!("Nora Vale {query}");
            let query = utf8_percent_encode(&query, NON_ALPHANUMERIC);
            assert_eq!(api.asked(), [format!("/search?q={query}")], "{title}");
        }
    }

    #[test]
    fn with_in_brackets_credits_only_known_artists() {
        let with = "Paper Boats (with Ilse Brandt)";
        let search = |title, primary: &[&str], featured: &[&str]| {
            Fake::search(&[hit(1, title, primary, featured)])
        };
        // In the tag, or credited by the hit.
        let api = search("Paper Boats", &["Nora Vale", "Ilse Brandt"], &[]);
        assert_eq!(find(&api, "Nora Vale, Ilse Brandt", with, ""), Some(1));
        assert_eq!(find(&api, "Nora Vale", with, ""), Some(1));
        let api = search("Paper Boats", &["Nora Vale"], &["Ilse Brandt"]);
        assert_eq!(find(&api, "Nora Vale", with, ""), Some(1));
        let both = "Paper Boats [with Ilse Brandt & Nora Vale]";
        assert_eq!(find(&api, "Nora Vale", both, ""), Some(1));
        let api = search(with, &["Nora Vale"], &["Ilse Brandt"]);
        assert_eq!(find(&api, "Nora Vale", "Paper Boats", ""), Some(1));

        let api = search("Paper Boats", &["Nora Vale"], &[]);
        assert_eq!(find(&api, "Nora Vale", with, ""), None);
        let api = search("Paper Boats", &["Nora Vale"], &["Ilse Brandt"]);
        let orchestra = "Paper Boats (with Ilse Brandt & Orchestra)";
        assert_eq!(find(&api, "Nora Vale", orchestra, ""), None);
    }

    #[test]
    fn artists_of_a_song() {
        assert!(finds_artist("nora vale", &["Nora Vale"], &[]));
        assert!(finds_artist("Nora Vale", &["Nora Vale (UK)"], &[]));
        assert!(finds_artist("Nora Vale", &["Nora Vale", "Tom Reed"], &[]));
        assert!(finds_artist(
            "Tom Reed; Nora Vale",
            &["Nora Vale", "Tom Reed"],
            &[]
        ));
        assert!(finds_artist(
            "Nora Vale feat. Tom Reed",
            &["Nora Vale"],
            &["Tom Reed", "Ilse Brandt"]
        ));
        assert!(finds_artist(
            "Simon & Garfunkel",
            &["Simon & Garfunkel"],
            &[]
        ));

        assert!(!finds_artist("Nora Vale", &["Tom Reed"], &[]));
        assert!(!finds_artist("Nora Vale", &["Nora Vale Tribute"], &[]));
        assert!(!finds_artist("Nora Vale", &["Tom Reed"], &["Nora Vale"]));
        assert!(!finds_artist("Nora Vale & Tom Reed", &["Nora Vale"], &[]));
        assert!(!finds_artist("Simon & Garfunkel", &["Simon"], &[]));
        assert!(!finds_artist(
            "Nora Vale, Tom Reed",
            &["Ilse Brandt"],
            &["Nora Vale", "Tom Reed"]
        ));
    }

    #[test]
    fn live_song_finds_the_live_hit() {
        let api = Fake::search(&[
            hit(1, "Paper Boats", &["Nora Vale"], &[]),
            hit(2, "Paper Boats (Live)", &["Nora Vale"], &[]),
            hit(3, "Paper Boats (Remix)", &["Nora Vale"], &[]),
        ]);
        assert_eq!(find(&api, "Nora Vale", "Paper Boats - Live", ""), Some(2));
        assert_eq!(find(&api, "Nora Vale", "Paper Boats", ""), Some(1));
        assert_eq!(find(&api, "Nora Vale", "Paper Boats (Demo)", ""), None);
    }

    #[test]
    fn best_hits_first() {
        // A joint song before one with a featured artist, wherever it is in the list.
        let api = Fake::search(&[
            hit(1, "Paper Boats", &["Nora Vale"], &["Tom Reed"]),
            hit(2, "Paper Boats (Explicit)", &["Nora Vale", "Tom Reed"], &[]),
        ]);
        assert_eq!(
            find(&api, "Nora Vale & Tom Reed", "Paper Boats", ""),
            Some(2)
        );
        // Then the title as it is.
        let api = Fake::search(&[
            hit(1, "Paper Boats", &["Nora Vale"], &[]),
            hit(2, "Paper Boats (Single Version)", &["Nora Vale"], &[]),
        ]);
        let title = "Paper Boats - Single Version";
        assert_eq!(find(&api, "Nora Vale", title, ""), Some(2));
        assert_eq!(find(&api, "Nora Vale", "Paper Boats", ""), Some(1));
        assert_eq!(api.asked().len(), 2);
    }

    #[test]
    fn album_tells_equal_hits_apart() {
        let same = |id| hit(id, "Paper Boats", &["Nora Vale"], &[]);
        let search =
            |ids: &[u64]| Fake::search(&ids.iter().map(|&id| same(id)).collect::<Vec<_>>());
        let title = "Paper Boats";
        let api = search(&[1, 2]).album(1, "First Light").album(2, "Harbour");
        assert_eq!(find(&api, "Nora Vale", title, "harbour!"), Some(2));
        assert_eq!(api.asked().len(), 3);
        assert_eq!(find(&api, "Nora Vale", title, "Elsewhere"), None);

        let api = search(&[1, 2]).album(1, "First Light").album(2, "Harbour");
        assert_eq!(find(&api, "Nora Vale", title, ""), None);
        assert_eq!(api.asked().len(), 1);

        let api = search(&[1, 2]).album(1, "Harbour").album(2, "Harbour");
        assert_eq!(find(&api, "Nora Vale", title, "Harbour"), None);
        // Only three are asked, and one that is gone does not count.
        let api = search(&[1, 2, 3, 4]).album(2, "Harbour").album(4, "Pier");
        assert_eq!(find(&api, "Nora Vale", title, "Harbour"), Some(2));
        assert_eq!(find(&api, "Nora Vale", title, "Pier"), None);
        assert!(!api.asked().iter().any(|path| path.starts_with("/songs/4")));
        // One song listed twice is one song.
        assert_eq!(find(&search(&[7, 7]), "Nora Vale", title, ""), Some(7));
        // An error is not a miss.
        let api = search(&[1, 2]).with("/songs/1?", 429, "");
        let song = key("Nora Vale", title, "Harbour");
        assert_eq!(find_song(&api, &song), Err(Error::Busy));
    }

    #[test]
    fn common_titles_need_the_album() {
        for title in [
            "Intro",
            "Skit 2",
            "Interlude (Skit)",
            "Untitled - Remastered",
        ] {
            let api = || Fake::search(&[hit(1, title, &["Nora Vale"], &[])]);
            let harbour = || api().album(1, "Harbour");
            assert_eq!(find(&harbour(), "Nora Vale", title, "Harbour"), Some(1));
            assert_eq!(find(&harbour(), "Nora Vale", title, "First Light"), None);
            assert_eq!(find(&harbour(), "Nora Vale", title, ""), None);
            let no_album = api().with("/songs/1?", 200, answer(json!({"song": {"album": null}})));
            assert_eq!(find(&no_album, "Nora Vale", title, "Harbour"), None);
        }
        for title in ["Intro to Rain", "The Skit", "Skit 2 3", "2"] {
            let api = Fake::search(&[hit(1, title, &["Nora Vale"], &[])]);
            assert_eq!(find(&api, "Nora Vale", title, ""), Some(1), "{title:?}");
        }
        // The credit of the hit's own artist does not make the title a rarer one.
        let api = Fake::search(&[hit(1, "Intro", &["Nora Vale"], &["Ilse"])]);
        assert_eq!(find(&api, "Nora Vale", "Intro (with Ilse)", ""), None);
        // Nor does one of somebody whom nothing else names.
        let title = "Intro feat. Ilse";
        let api = Fake::search(&[hit(1, title, &["Nora Vale"], &[])]).album(1, "Harbour");
        assert_eq!(find(&api, "Nora Vale", title, ""), None);
        assert_eq!(find(&api, "Nora Vale", title, "Harbour"), Some(1));
    }

    #[test]
    fn search_answers() {
        let plain = |id| hit(id, "A", &["B"], &["C"]);
        let mut no_list = plain(3);
        no_list["result"]["primary_artists"] = Value::Null;
        no_list["result"]["featured_artists"] = Value::Null;
        let mut album = plain(4);
        album["type"] = "album".into();
        let mut broken = vec![plain(5), plain(6), plain(7), json!({}), json!(null)];
        broken[0]["result"]["id"] = "5".into();
        broken[1]["result"]["title"] = Value::Null;
        broken[2]["result"] = json!({"id": 7, "title": "A"});
        let mut hits = vec![plain(1), album];
        hits.extend(broken);
        hits.push(no_list);
        let found = parse_search(&answer(json!({ "hits": hits })).to_string()).unwrap();
        let expected = |id, featured: &[&str]| Hit {
            id,
            title: "A".into(),
            primary: vec!["B".into()],
            featured: featured.iter().map(|&name| name.into()).collect(),
        };
        assert_eq!(found, [expected(1, &["C"]), expected(3, &[])]);

        assert_eq!(parse_search(r#"{"response":{"hits":[]}}"#), Ok(vec![]));
        for bad in ["<html>", "", "[]", "{}", r#"{"response":{"hits":7}}"#] {
            assert!(matches!(parse_search(bad), Err(Error::Failed(_))), "{bad}");
        }
    }

    #[test]
    fn song_answers() {
        let song = json!({"description": {"plain": "About."}, "album": {"name": "Harbour"}});
        assert_eq!(
            parse_song(&answer(json!({ "song": song })).to_string()),
            Ok(Song {
                about: "About.".into(),
                album: "Harbour".into(),
                url: None,
            })
        );
        let empty = Song {
            about: String::new(),
            album: String::new(),
            url: None,
        };
        for song in [json!({}), json!({"album": null, "description": "?"})] {
            assert_eq!(
                parse_song(&answer(json!({ "song": song })).to_string()).as_ref(),
                Ok(&empty)
            );
        }
        for bad in ["nope", "{}", r#"{"response":{"song":null}}"#] {
            assert!(matches!(parse_song(bad), Err(Error::Failed(_))), "{bad}");
        }
    }

    #[test]
    fn only_addresses_on_genius_are_taken() {
        let fetched = |url: Value| {
            let song = json!({"song": {"url": url, "description": {"plain": "About."}}});
            let api = Fake::default().with("/songs/9?", 200, answer(song)).with(
                "/referents?",
                200,
                referents(&[]),
            );
            let fetched = fetch(&api, 9).unwrap().unwrap();
            assert_eq!(fetched.about, "About.", "{url}");
            // The address costs no request.
            assert_eq!(api.asked().len(), 2);
            fetched.url.expect("known whether there is one")
        };
        for good in [
            "https://genius.com/Nora-vale-paper-boats-lyrics",
            "https://genius.com/songs/9?a=%20b#note",
        ] {
            assert_eq!(fetched(good.into()), good);
        }
        for bad in [
            "",
            "https://genius.com",
            "http://genius.com/a",
            "HTTPS://genius.com/a",
            "https://example.com/a",
            "https://api.genius.com/a",
            "https://genius.com.example/",
            "https://genius.com@example.com/",
            "https://genius.com:80/a",
            " https://genius.com/a",
            "https://genius.com/a b",
            "https://genius.com/a\u{a0}b",
            "https://genius.com/a\n",
            "https://genius.com/a\tb",
            "https://genius.com/a\0",
            "https://genius.com/a\u{7f}",
            "//genius.com/a",
            "file:///etc/hosts",
            "--help",
        ] {
            assert_eq!(fetched(bad.into()), "", "{bad:?}");
        }
        for bad in [Value::Null, json!(7), json!(["https://genius.com/a"])] {
            assert_eq!(fetched(bad), "");
        }
    }

    fn annotation(id: u64, state: &str, verified: bool, votes: i64) -> Value {
        json!({
            "id": id,
            "state": state,
            "verified": verified,
            "votes_total": votes,
            "body": {"plain": format!("Text {id}.")},
        })
    }

    fn referent(annotations: &[Value]) -> Value {
        json!({"fragment": "line", "is_description": false, "annotations": annotations})
    }

    fn referents(referents: &[Value]) -> String {
        answer(json!({ "referents": referents })).to_string()
    }

    /// The ids of the annotations taken from one referent.
    fn taken(annotations: &[Value]) -> Vec<u64> {
        let (_, notes) = parse_referents(&referents(&[referent(annotations)])).unwrap();
        notes.iter().map(|note| note.id).collect()
    }

    #[test]
    fn annotations_of_a_referent() {
        let (count, notes) = parse_referents(&referents(&[referent(&[annotation(
            1, "accepted", false, -3,
        )])]))
        .unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            notes,
            [Annotation {
                id: 1,
                fragment: "line".into(),
                text: "Text 1.".into(),
                verified: false,
                votes: -3
            }]
        );
        assert!(taken(&[annotation(1, "pending", false, 90)]).is_empty());
        assert_eq!(taken(&[annotation(1, "pending", true, 0)]), [1]);
        assert!(taken(&[]).is_empty());
        let accepted = |id, votes| annotation(id, "accepted", false, votes);
        assert_eq!(
            taken(&[accepted(1, 5), accepted(2, 9), accepted(3, 9)]),
            [2]
        );
        let verified = annotation(4, "accepted", true, 1);
        assert_eq!(taken(&[accepted(1, 5), verified]), [4]);
        assert_eq!(
            taken(&[annotation(1, "pending", false, 90), accepted(2, 0)]),
            [2]
        );
    }

    #[test]
    fn unusable_referents_are_skipped() {
        let good = || annotation(1, "accepted", false, 1);
        let mut description = referent(&[good()]);
        description["is_description"] = true.into();
        let mut no_fragment = referent(&[good()]);
        no_fragment["fragment"] = Value::Null;
        let mut no_mark = referent(&[good()]);
        no_mark.as_object_mut().unwrap().remove("is_description");
        let mut no_body = good();
        no_body["body"] = json!({});
        let mut no_state = good();
        no_state.as_object_mut().unwrap().remove("state");
        let mut no_votes = annotation(2, "accepted", false, 0);
        no_votes.as_object_mut().unwrap().remove("votes_total");
        let all = [
            description,
            no_fragment,
            json!({"fragment": "line"}),
            json!(7),
            referent(&[no_body, no_state]),
            no_mark,
            referent(&[no_votes]),
        ];
        let (count, notes) = parse_referents(&referents(&all)).unwrap();
        assert_eq!(count, all.len());
        let ids: Vec<u64> = notes.iter().map(|note| note.id).collect();
        assert_eq!(ids, [1, 2]);
        for bad in ["nope", "{}", r#"{"response":{}}"#] {
            assert!(
                matches!(parse_referents(bad), Err(Error::Failed(_))),
                "{bad}"
            );
        }
    }

    /// A song with pages of so many referents.
    fn paged(pages: &[usize]) -> Fake {
        let song = json!({"song": {"description": {"plain": "About."}}});
        let mut api = Fake::default().with("/songs/9?text_format=plain", 200, answer(song));
        for (i, &count) in pages.iter().enumerate() {
            let one = referent(&[annotation(i as u64 + 1, "accepted", false, 0)]);
            let page = i + 1;
            api = api.with(
                &format!("/referents?song_id=9&text_format=plain&per_page=50&page={page}"),
                200,
                referents(&vec![one; count]),
            );
        }
        api
    }

    #[test]
    fn referents_are_fetched_page_by_page() {
        for (pages, requests, notes) in [
            (&[0][..], 1, 0),
            (&[50, 15], 2, 65),
            (&[50, 0], 2, 50),
            (&[50; 7], 6, 300),
        ] {
            let api = paged(pages);
            let fetched = fetch(&api, 9).unwrap().unwrap();
            assert_eq!(fetched.about, "About.");
            assert_eq!(fetched.notes.len(), notes);
            assert_eq!(api.asked().len(), 1 + requests);
        }
        // A page that is refused leaves no half of an answer.
        let api = paged(&[50]).with("/referents", 500, "");
        assert!(matches!(fetch(&api, 9), Err(Error::Failed(_))));
    }

    #[test]
    fn statuses() {
        let song = key("Nora Vale", "Paper Boats", "");
        for (status, error) in [
            (301, Error::Failed("HTTP status 301".into())),
            (401, Error::Refused),
            (403, Error::Refused),
            (429, Error::Busy),
            (500, Error::Failed("HTTP status 500".into())),
        ] {
            let api = Fake::default()
                .with("/search", status, "")
                .with("/songs/", status, "");
            assert_eq!(find_song(&api, &song), Err(error.clone()));
            assert_eq!(fetch(&api, 9), Err(error));
        }
        let gone = Fake::default();
        assert_eq!(find_song(&gone, &song), Ok(None));
        assert_eq!(fetch(&gone, 9), Ok(None));
        let half = Fake::default().with("/songs/", 200, answer(json!({"song": {}})));
        assert!(matches!(fetch(&half, 9), Err(Error::Failed(_))));
    }
}
