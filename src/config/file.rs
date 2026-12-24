//! The optional configuration file, `$XDG_CONFIG_HOME/encore/config.toml`. Its settings sit
//! between the built-in defaults and the environment variables: each key stands in for the
//! variable of the same meaning when that variable is unset. The file is only read; settings
//! changed while running are not written back.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use log::{info, warn};
use toml::{Table, Value};

use super::{text_size, FontEntry, TextSizes};
use crate::layout::Layout;

/// Commented-out starter file written when none exists; every key shows its default.
pub fn starter() -> String {
    let ids: Vec<_> = Layout::all().map(|l| format!("{:?}", l.id)).collect();
    let layouts = match ids.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => ids.concat(),
    };
    STARTER.replace("{layouts}", &layouts)
}

/// Text of [`starter`], with `{layouts}` standing for the layouts' ids.
const STARTER: &str = r#"# Encore configuration.
#
# Every setting is optional: remove the leading `#` to change one. Settings left commented out
# use the default shown. An ENCORE_* or MPD_* environment variable overrides the matching
# setting here. Encore only reads this file: changes made with the keyboard while it runs are
# not saved.

# Where playback comes from: "auto" (MPD while it is reachable, otherwise a desktop media player
# over MPRIS), "mpd" or "mpris".
# source = "auto"

# Follow only the MPRIS player whose bus name contains this text, such as "spotify" or
# "firefox". Left unset, the playing player is followed.
# mpris_player = "spotify"

# Starting layout: {layouts}.
# layout = "encore-classic"

# Lyrics on or off.
# lyrics = true

# Look lyrics up on LRCLIB when there is no local file.
# lyrics_online = true

# Look artist background images up on TheAudioDB and Deezer when there is no image in the
# artists folder.
# artists_online = true

# Lyrics alignment in the Encore Classic and Blend layouts: "left", "center", "right" or "right-left"
# (the right-hand column with left-aligned lines).
# lyrics_align = "right"

# How synced lyrics move in the Encore Classic and Blend layouts: "classic", "stacked" or "scrolling".
# lyrics_flow = "stacked"

# When the Handwritten layout writes each line: "ahead" (while the line before it is sung),
# "highlight" (likewise, with a highlighter drawn over the line being sung) or "live" (as it is
# sung itself).
# lyrics_writing = "highlight"

# Moving album art backdrop.
# motion = true

# Artist image as the background in every layout that can show it. Left unset, it is on for the
# Encore Classic layout and off for the others.
# artist_bg = true

# Text, icons and bars take their colours from the album art.
# tint = true

# Look of the panels and notifications: "dark", "light" or "cover" (light while the song's cover is
# bright, otherwise dark).
# window_theme = "dark"

# Previous and next buttons beside the Encore Classic layout's progress bar.
# skip_buttons = true

# Date and clock overlay shown at startup.
# clock = true

# Folder for exported clips. Defaults to "~/Videos/encore".
# export_dir = "~/Videos/encore"

# Font of the now playing display (title, artist, album, lyrics, clock, times and, unless
# up_next_font is set, the Up next card) and of exported clips: "Figtree" (bundled), the family
# name of an installed font, or the path to a .ttf or .otf file. Panels, overlays and
# notifications always use the bundled Lexend Deca.
# display_font = "Figtree"

# Fonts the u key cycles through (Shift+u backwards), in the same forms as display_font. A
# file named "...Regular..." takes its bold face from the file named "...Bold..." beside it.
# Left unset, the list holds Figtree and display_font.
# display_fonts = ["Figtree", "Inter", "~/.local/share/fonts/Poppins-Regular.ttf"]

# An entry can also be a table that gives its font its own text sizes, for fonts that render
# larger or smaller than others. title_size, artist_size, lyrics_size and clock_size each
# multiply that text's default size (1.0 is the default, 0.7 is 70%, at most 4.0); a size left
# out stays at the default. The album and the times have no size setting.
# display_fonts = [
#   "Figtree",
#   { display_font = "Inter", lyrics_size = 0.7, title_size = 0.8 },
# ]

# Font of the Up next card, in the same forms as display_font. Left unset, the card follows the
# display font; set, it stays when u changes the display font.
# up_next_font = "Inter"

# Multiplier of the Up next card's title and artist size, whichever font the card uses.
# up_next_size = 1.0

[mpd]
# MPD server host. For a server with a password, use "password@host".
# host = "localhost"

# MPD server port.
# port = 6600

# MPD music directory, for sidecar lyrics files and audio in exported clips. Left unset, it is
# read from MPD's own config file.
# music_dir = "~/Music"
"#;

/// Path of the file: `$XDG_CONFIG_HOME/encore/config.toml`, else under `~/.config`.
pub fn path(xdg_config: Option<PathBuf>, home: Option<&Path>) -> Option<PathBuf> {
    let base = xdg_config.or_else(|| home.map(|h| h.join(".config")))?;
    Some(base.join("encore").join("config.toml"))
}

/// Writes [`starter`] to `path` when nothing is there. Never replaces an existing file; a
/// failure is only logged.
pub fn write_starter_if_missing(path: &Path) {
    if path.exists() {
        return;
    }
    let result = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
        })
        .and_then(|mut file| std::io::Write::write_all(&mut file, starter().as_bytes()));
    match result {
        Ok(()) => info!("wrote a starter config to {}", path.display()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => warn!(
            "could not write a starter config to {}: {e}",
            path.display()
        ),
    }
}

/// The kind of value a key takes.
enum Kind {
    Bool,
    /// One of these strings, compared case-insensitively.
    Choice(&'static [&'static str]),
    /// The id of a layout, compared case-insensitively.
    Layout,
    Text,
    Port,
    /// A text size multiplier, written as a float or an integer.
    Size,
    /// A list of strings and font tables, or one string holding a comma-separated list.
    FontList,
}

/// Keys of the top level and of `[mpd]`, with the variable each stands in for.
const TOP_KEYS: &[(&str, &str, Kind)] = &[
    (
        "source",
        "ENCORE_SOURCE",
        Kind::Choice(&["auto", "mpd", "mpris"]),
    ),
    ("mpris_player", "ENCORE_MPRIS_PLAYER", Kind::Text),
    ("layout", "ENCORE_LAYOUT", Kind::Layout),
    ("lyrics", "ENCORE_LYRICS", Kind::Bool),
    ("lyrics_online", "ENCORE_LYRICS_ONLINE", Kind::Bool),
    ("artists_online", "ENCORE_ARTISTS_ONLINE", Kind::Bool),
    (
        "lyrics_align",
        "ENCORE_LYRICS_ALIGN",
        Kind::Choice(&["left", "center", "centre", "right", "right-left"]),
    ),
    (
        "lyrics_flow",
        "ENCORE_LYRICS_FLOW",
        Kind::Choice(&["classic", "stacked", "scrolling"]),
    ),
    (
        "lyrics_writing",
        "ENCORE_LYRICS_WRITING",
        Kind::Choice(&["ahead", "highlight", "live"]),
    ),
    ("motion", "ENCORE_MOTION", Kind::Bool),
    ("artist_bg", "ENCORE_ARTIST_BG", Kind::Bool),
    ("tint", "ENCORE_TINT", Kind::Bool),
    (
        "window_theme",
        "ENCORE_WINDOW_THEME",
        Kind::Choice(&["dark", "light", "cover"]),
    ),
    ("skip_buttons", "ENCORE_SKIP_BUTTONS", Kind::Bool),
    ("clock", "ENCORE_CLOCK", Kind::Bool),
    ("export_dir", "ENCORE_EXPORT_DIR", Kind::Text),
    ("display_font", "ENCORE_DISPLAY_FONT", Kind::Text),
    ("display_fonts", "ENCORE_DISPLAY_FONTS", Kind::FontList),
    ("up_next_font", "ENCORE_UP_NEXT_FONT", Kind::Text),
    ("up_next_size", "ENCORE_UP_NEXT_SIZE", Kind::Size),
];
const MPD_KEYS: &[(&str, &str, Kind)] = &[
    ("host", "MPD_HOST", Kind::Text),
    ("port", "MPD_PORT", Kind::Port),
    ("music_dir", "MPD_MUSIC_DIR", Kind::Text),
];

/// What a config file sets.
#[derive(Debug, Default)]
pub struct FileSettings {
    /// Settings keyed by the variable each stands in for, in the variables' own spelling
    /// (`on`/`off` for switches).
    pub values: HashMap<&'static str, String>,
    /// The entries of a `display_fonts` array, with sizes no variable can carry. The names of
    /// the list still come from `values`, where a variable can replace them.
    pub display_fonts: Vec<FontEntry>,
}

/// The file's settings. Unknown keys and bad values are logged and left out, so one mistake
/// only drops that setting; a file that is not valid TOML gives no settings.
pub fn parse(text: &str) -> FileSettings {
    let table: Table = match text.parse() {
        Ok(t) => t,
        Err(e) => {
            warn!("ignoring the config file, it is not valid TOML: {e}");
            return FileSettings::default();
        }
    };
    let mut out = FileSettings::default();
    read_table(&table, "", TOP_KEYS, &mut out);
    match table.get("mpd") {
        Some(Value::Table(mpd)) => read_table(mpd, "mpd.", MPD_KEYS, &mut out),
        Some(other) => warn!("ignoring config key \"mpd\": expected a table, got {other}"),
        None => {}
    }
    out
}

fn read_table(
    table: &Table,
    prefix: &str,
    keys: &[(&str, &'static str, Kind)],
    out: &mut FileSettings,
) {
    for (key, value) in table {
        if prefix.is_empty() && key == "mpd" {
            continue;
        }
        let Some((_, var, kind)) = keys.iter().find(|(k, ..)| k == key) else {
            warn!("ignoring unknown config key \"{prefix}{key}\"");
            continue;
        };
        let converted = match (kind, value) {
            (Kind::FontList, Value::Array(items)) => font_entries(items).map(|entries| {
                let names: Vec<_> = entries.iter().map(|e| e.font.as_str()).collect();
                let names = names.join("\n");
                out.display_fonts = entries;
                names
            }),
            _ => convert(value, kind),
        };
        match converted {
            Some(v) => {
                out.values.insert(*var, v);
            }
            None => warn!("ignoring config key \"{prefix}{key}\": invalid value {value}"),
        }
    }
}

/// The entries of a `display_fonts` array, whose names are joined with newlines in
/// [`FileSettings::values`] so names holding commas, such as some font file names, survive; see
/// [`crate::config::split_list`]. A table that cannot be used is skipped; `None` when no entry
/// is left, or when one is neither a string nor a table.
fn font_entries(items: &[Value]) -> Option<Vec<FontEntry>> {
    let mut entries = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::String(name) => entries.extend(
                Some(name.trim())
                    .filter(|n| !n.is_empty())
                    .map(FontEntry::plain),
            ),
            Value::Table(table) => entries.extend(font_table(table)),
            _ => return None,
        }
    }
    (!entries.is_empty()).then_some(entries)
}

/// A `display_fonts` table as an entry, or `None` without a usable `display_font`. An unknown
/// key or a bad size only drops that key, the element keeping its default size.
fn font_table(table: &Table) -> Option<FontEntry> {
    let name = table.get("display_font").and_then(Value::as_str);
    let Some(font) = name.map(str::trim).filter(|n| !n.is_empty()) else {
        warn!("skipping a display_fonts entry without a usable display_font");
        return None;
    };
    let mut sizes = TextSizes::default();
    for (key, value) in table {
        let size = match key.as_str() {
            "display_font" => continue,
            "title_size" => &mut sizes.title,
            "artist_size" => &mut sizes.artist,
            "lyrics_size" => &mut sizes.lyrics,
            "clock_size" => &mut sizes.clock,
            _ => {
                warn!("ignoring unknown key \"{key}\" of display font {font}");
                continue;
            }
        };
        match multiplier(value) {
            Some(v) => *size = v,
            None => warn!("ignoring \"{key}\" of display font {font}: invalid value {value}"),
        }
    }
    Some(FontEntry {
        font: font.to_owned(),
        sizes,
    })
}

/// `value` as a text size multiplier, or `None` when it is not a number in range.
fn multiplier(value: &Value) -> Option<f32> {
    match value {
        Value::Float(f) => text_size(*f as f32),
        Value::Integer(n) => text_size(*n as f32),
        _ => None,
    }
}

/// `value` in its variable's spelling, or `None` when it is not a valid `kind`.
fn convert(value: &Value, kind: &Kind) -> Option<String> {
    match (kind, value) {
        (Kind::Bool, Value::Boolean(b)) => Some(if *b { "on" } else { "off" }.to_owned()),
        (Kind::Choice(choices), Value::String(s)) => {
            let s = s.trim().to_lowercase();
            choices.contains(&s.as_str()).then_some(s)
        }
        (Kind::Layout, Value::String(s)) => {
            Layout::from_id(&s.trim().to_lowercase()).map(|l| l.id.to_owned())
        }
        (Kind::Text, Value::String(s)) => Some(s.trim().to_owned()).filter(|s| !s.is_empty()),
        (Kind::Port, Value::Integer(n)) => u16::try_from(*n)
            .ok()
            .filter(|&p| p > 0)
            .map(|p| p.to_string()),
        (Kind::Size, value) => multiplier(value).map(|m| m.to_string()),
        (Kind::FontList, Value::String(s)) => Some(s.trim().to_owned()).filter(|s| !s.is_empty()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_file() {
        let values = parse(
            r#"
            source = "MPRIS"
            mpris_player = "spotify"
            layout = "Encore-Classic"
            lyrics = false
            lyrics_online = false
            artists_online = false
            lyrics_align = "right-left"
            lyrics_flow = "scrolling"
            lyrics_writing = "live"
            motion = false
            artist_bg = true
            tint = false
            window_theme = "Cover"
            skip_buttons = false
            clock = false
            export_dir = "~/clips"
            display_font = " Inter "
            display_fonts = ["Figtree", "Inter", "~/f/A,B-Regular.ttf"]
            up_next_font = " Lato "
            up_next_size = 0.9

            [mpd]
            host = "secret@media.lan"
            port = 6601
            music_dir = "/srv/music"
            "#,
        )
        .values;
        let expected: HashMap<&str, String> = [
            ("ENCORE_SOURCE", "mpris"),
            ("ENCORE_MPRIS_PLAYER", "spotify"),
            ("ENCORE_LAYOUT", "encore-classic"),
            ("ENCORE_LYRICS", "off"),
            ("ENCORE_LYRICS_ONLINE", "off"),
            ("ENCORE_ARTISTS_ONLINE", "off"),
            ("ENCORE_LYRICS_ALIGN", "right-left"),
            ("ENCORE_LYRICS_FLOW", "scrolling"),
            ("ENCORE_LYRICS_WRITING", "live"),
            ("ENCORE_MOTION", "off"),
            ("ENCORE_ARTIST_BG", "on"),
            ("ENCORE_TINT", "off"),
            ("ENCORE_WINDOW_THEME", "cover"),
            ("ENCORE_SKIP_BUTTONS", "off"),
            ("ENCORE_CLOCK", "off"),
            ("ENCORE_EXPORT_DIR", "~/clips"),
            ("ENCORE_DISPLAY_FONT", "Inter"),
            (
                "ENCORE_DISPLAY_FONTS",
                "Figtree\nInter\n~/f/A,B-Regular.ttf",
            ),
            ("ENCORE_UP_NEXT_FONT", "Lato"),
            ("ENCORE_UP_NEXT_SIZE", "0.9"),
            ("MPD_HOST", "secret@media.lan"),
            ("MPD_PORT", "6601"),
            ("MPD_MUSIC_DIR", "/srv/music"),
        ]
        .into_iter()
        .map(|(k, v)| (k, v.to_owned()))
        .collect();
        assert_eq!(values, expected);
    }

    #[test]
    fn partial_file() {
        let values = parse("layout = \"vibrant\"\n[mpd]\nport = 6602\n").values;
        assert_eq!(values.len(), 2);
        assert_eq!(values["ENCORE_LAYOUT"], "vibrant");
        assert_eq!(values["MPD_PORT"], "6602");
        assert!(parse("").values.is_empty());
    }

    #[test]
    fn bad_values_drop_only_their_key() {
        let values = parse(
            r#"
            layout = "sideways"
            source = "pulse"
            mpris_player = 4
            lyrics = "maybe"
            tint = false
            lyrics_flow = 3
            colour = "red"
            export_dir = ""

            [mpd]
            port = 70000
            host = "box"
            "#,
        )
        .values;
        let mut keys: Vec<_> = values.keys().copied().collect();
        keys.sort_unstable();
        assert_eq!(keys, ["ENCORE_TINT", "MPD_HOST"]);
        assert!(parse("mpd = 3\nmotion = false")
            .values
            .contains_key("ENCORE_MOTION"));
        assert_eq!(parse("[mpd]\nport = 0").values.get("MPD_PORT"), None);
    }

    #[test]
    fn font_lists() {
        let fonts = |text: &str| parse(text).values.get("ENCORE_DISPLAY_FONTS").cloned();
        assert_eq!(
            fonts("display_fonts = \"Inter, Poppins\""),
            Some("Inter, Poppins".into())
        );
        assert_eq!(
            fonts("display_fonts = [\" Inter \", \"\", \"Poppins\"]"),
            Some("Inter\nPoppins".into())
        );
        assert_eq!(fonts("display_fonts = []"), None);
        assert_eq!(fonts("display_fonts = [\"Inter\", 3]"), None);
        assert_eq!(fonts("display_fonts = 3"), None);
    }

    /// The entries the `display_fonts` of a file gives.
    fn entries(list: &str) -> Vec<FontEntry> {
        parse(&format!("display_fonts = {list}")).display_fonts
    }

    #[test]
    fn font_tables() {
        let settings = parse(
            r#"display_fonts = [
                "Figtree",
                { display_font = " Inter ", lyrics_size = 0.7, title_size = 0.8 },
                { display_font = "~/f/A,B.ttf", artist_size = 2, clock_size = 1.1 },
                { display_font = "Lato" },
            ]"#,
        );
        assert_eq!(
            settings.values["ENCORE_DISPLAY_FONTS"],
            "Figtree\nInter\n~/f/A,B.ttf\nLato"
        );
        let [figtree, inter, file, lato] = settings.display_fonts.as_slice() else {
            panic!("{:?}", settings.display_fonts);
        };
        assert_eq!(*figtree, FontEntry::plain("Figtree"));
        assert_eq!(inter.font, "Inter");
        assert_eq!(
            inter.sizes,
            TextSizes {
                lyrics: 0.7,
                title: 0.8,
                ..Default::default()
            }
        );
        assert_eq!(
            file.sizes,
            TextSizes {
                artist: 2.0,
                clock: 1.1,
                ..Default::default()
            }
        );
        assert_eq!(*lato, FontEntry::plain("Lato"));
        // An array of tables is the same list spelt differently.
        let tables = "[[display_fonts]]\ndisplay_font = \"Inter\"\nlyrics_size = 0.5\n";
        assert_eq!(parse(tables).display_fonts[0].sizes.lyrics, 0.5);
    }

    #[test]
    fn bad_sizes_drop_only_that_size() {
        for bad in [
            "0", "-1", "0.0", "4.01", "5", "nan", "inf", "-inf", "\"0.7\"", "true", "[1.0]",
        ] {
            let entries = entries(&format!(
                "[{{ display_font = \"Inter\", title_size = {bad}, lyrics_size = 0.7 }}]"
            ));
            assert_eq!(entries.len(), 1, "{bad}");
            assert_eq!(entries[0].sizes.title, 1.0, "{bad}");
            assert_eq!(entries[0].sizes.lyrics, 0.7, "{bad}");
        }
        // The ends of the range are fine.
        let entries =
            entries("[{ display_font = \"Inter\", title_size = 4, lyrics_size = 0.0001 }]");
        assert_eq!(entries[0].sizes.title, 4.0);
        assert_eq!(entries[0].sizes.lyrics, 0.0001);
    }

    #[test]
    fn unknown_table_keys_are_ignored() {
        let entries = entries("[{ display_font = \"Inter\", album_size = 2, lyrics_size = 0.7 }]");
        assert_eq!(entries[0].sizes.lyrics, 0.7);
        assert_eq!(entries[0].font, "Inter");
    }

    #[test]
    fn tables_without_a_usable_font_are_skipped() {
        let settings = parse(
            r#"display_fonts = [
                { lyrics_size = 0.7 },
                "Inter",
                { display_font = "" },
                { display_font = 3 },
                { display_font = "Lato", title_size = 0.5 },
            ]"#,
        );
        assert_eq!(settings.values["ENCORE_DISPLAY_FONTS"], "Inter\nLato");
        assert_eq!(settings.display_fonts.len(), 2);
        assert_eq!(settings.display_fonts[1].sizes.title, 0.5);
        // With nothing left the setting is unset.
        let settings = parse("display_fonts = [{ lyrics_size = 0.7 }]");
        assert!(settings.values.is_empty());
        assert!(settings.display_fonts.is_empty());
    }

    #[test]
    fn a_wrongly_typed_entry_drops_the_list_with_its_sizes() {
        let settings = parse("display_fonts = [{ display_font = \"Inter\", title_size = 1 }, 3]");
        assert!(settings.values.is_empty());
        assert!(settings.display_fonts.is_empty());
    }

    #[test]
    fn a_comma_separated_list_has_no_tables() {
        let settings = parse("display_fonts = \"Inter, Poppins\"");
        assert_eq!(settings.values["ENCORE_DISPLAY_FONTS"], "Inter, Poppins");
        assert!(settings.display_fonts.is_empty());
    }

    #[test]
    fn up_next_keys() {
        let size = |value: &str| {
            parse(&format!("up_next_size = {value}"))
                .values
                .get("ENCORE_UP_NEXT_SIZE")
                .cloned()
        };
        assert_eq!(size("0.9"), Some("0.9".into()));
        assert_eq!(size("2"), Some("2".into()));
        for bad in ["0", "-1.5", "4.5", "nan", "inf", "\"0.9\"", "true"] {
            assert_eq!(size(bad), None, "{bad}");
        }
        let font = |text: &str| parse(text).values.get("ENCORE_UP_NEXT_FONT").cloned();
        assert_eq!(font("up_next_font = \" Inter \""), Some("Inter".into()));
        assert_eq!(font("up_next_font = \"\""), None);
        assert_eq!(font("up_next_font = 3"), None);
    }

    #[test]
    fn invalid_toml_gives_no_settings() {
        assert!(parse("layout = \"vibrant\"\nthis is not toml")
            .values
            .is_empty());
    }

    #[test]
    fn starter_sets_nothing() {
        let settings = parse(&starter());
        assert!(settings.values.is_empty());
        assert!(settings.display_fonts.is_empty());
    }

    #[test]
    fn starter_examples_parse() {
        let text = starter();
        let layouts = text.lines().find(|l| l.starts_with("# Starting layout: "));
        let layouts = layouts.expect("the layout comment");
        assert!(Layout::all().all(|l| layouts.contains(&format!("{:?}", l.id))));
        let uncommented = text
            .lines()
            .filter_map(|l| l.strip_prefix("# "))
            .skip_while(|l| *l != "display_fonts = [")
            .take_while(|l| *l != "]")
            .collect::<Vec<_>>()
            .join("\n");
        let settings = parse(&format!("{uncommented}\n]\n"));
        assert_eq!(settings.display_fonts.len(), 2);
        assert_eq!(settings.display_fonts[1].sizes.lyrics, 0.7);
    }

    #[test]
    fn starter_shows_the_default_way_of_writing() {
        let text = starter();
        let line = text
            .lines()
            .find_map(|l| {
                l.strip_prefix("# ")
                    .filter(|l| l.starts_with("lyrics_writing = "))
            })
            .expect("the lyrics_writing line");
        assert_eq!(parse(line).values["ENCORE_LYRICS_WRITING"], "highlight");
    }

    #[test]
    fn file_path() {
        let home = Path::new("/home/u");
        assert_eq!(
            path(Some("/xdg".into()), Some(home)),
            Some(PathBuf::from("/xdg/encore/config.toml"))
        );
        assert_eq!(
            path(None, Some(home)),
            Some(PathBuf::from("/home/u/.config/encore/config.toml"))
        );
        assert_eq!(path(None, None), None);
    }

    #[test]
    fn starter_is_written_once() {
        let dir = std::env::temp_dir().join(format!("encore-config-test-{}", std::process::id()));
        let file = dir.join("encore").join("config.toml");
        let _ = std::fs::remove_dir_all(&dir);
        write_starter_if_missing(&file);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), starter());
        std::fs::write(&file, "layout = \"vibrant\"\n").unwrap();
        write_starter_if_missing(&file);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "layout = \"vibrant\"\n"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
