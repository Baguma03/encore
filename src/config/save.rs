//! Saving settings in the configuration file. The file belongs to the user, so only the values of
//! the settings saved change in it, and everything else stays as it is, byte for byte. Nothing is
//! written unless the new text sets exactly what the old one did, apart from those settings.
//!
//! The file can hold a password: no message has anything of its text, and at no time can anybody
//! read a copy who cannot read the file.

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Write};
use std::ops::Range;
use std::os::unix::fs::{fchown, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

use toml::de::{DeTable, DeValue};
use toml::{Table, Value};

use super::file::{self, Broken};
use super::{env_value, overriding};

/// Settings that are to be saved.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unsaved {
    /// Keys of the top level with their new values.
    pub values: Vec<(&'static str, Value)>,
    /// The display fonts to list where neither the file nor a variable has a list.
    pub fonts: Option<Vec<String>>,
}

impl Unsaved {
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// Why nothing was saved. Shown, it says what happened and what to do.
#[derive(Debug)]
pub enum SaveError {
    /// No folder is known for the file.
    NoPlace,
    /// The file could not be read, or not be created.
    Read(io::Error),
    Create(io::Error),
    Broken(Broken),
    /// This key cannot be set without changing something else.
    Stuck(&'static str),
    ReadOnly,
    Write(io::Error),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPlace => write!(f, "There is no home folder for the config file. Set HOME"),
            Self::Read(e) => write!(f, "The config file could not be read: {e}"),
            Self::Create(e) => write!(f, "The config file could not be created: {e}"),
            Self::Broken(Broken { line: None, .. }) => write!(
                f,
                "The config file could not be read as TOML. Correct it and save again"
            ),
            Self::Broken(Broken {
                line: Some(line), ..
            }) => write!(
                f,
                "The config file could not be read as TOML. Correct line {line} and save again"
            ),
            Self::Stuck(key) => write!(
                f,
                "Setting \"{key}\" would change more of the config file. Set it there by hand"
            ),
            Self::ReadOnly => write!(
                f,
                "The config file is read-only. Allow changes to it and save again"
            ),
            Self::Write(e) => write!(f, "The config file could not be written: {e}"),
        }
    }
}

/// Saves `unsaved` in the config file at `path`, which is created when it is missing, and returns
/// the names of the variables of `env` that override a setting saved.
pub fn save(
    path: &Path,
    env: &impl Fn(&str) -> Option<String>,
    unsaved: &Unsaved,
) -> Result<Vec<String>, SaveError> {
    let old = match fs::read_to_string(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            match file::write_starter(path) {
                Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(SaveError::Create(e)),
                _ => {}
            }
            fs::read_to_string(path)
        }
        read => read,
    }
    .map_err(SaveError::Read)?;
    let table = file::table(&old).map_err(SaveError::Broken)?;
    let mut values = unsaved.values.clone();
    let listed =
        table.contains_key("display_fonts") || env_value(env, "ENCORE_DISPLAY_FONTS").is_some();
    if let Some(fonts) = unsaved.fonts.as_ref().filter(|_| !listed) {
        values.push(("display_fonts", fonts.clone().into()));
    }
    let new = edit(&old, table, &values)?;
    if new != old {
        replace(path, &new)?;
    }
    let variables = values.iter().filter_map(|(key, _)| file::variable(key));
    Ok(variables.filter_map(|key| overriding(env, key)).collect())
}

/// `text`, which sets what is in `table`, with the keys of its top level in `values` set to their
/// values.
fn edit(
    text: &str,
    mut table: Table,
    values: &[(&'static str, Value)],
) -> Result<String, SaveError> {
    let mut text = text.to_owned();
    for (key, value) in values {
        if table.get(*key) == Some(value) {
            continue;
        }
        let new = match DeTable::parse(&text) {
            Ok(root) => set(&text, root.get_ref(), key, value),
            Err(_) => return Err(SaveError::Stuck(key)),
        };
        table.insert((*key).to_owned(), value.clone());
        // Compared as they are printed, as a number that is none does not equal itself.
        let same = |new: Table| format!("{new:?}") == format!("{table:?}");
        if !file::table(&new).is_ok_and(same) {
            return Err(SaveError::Stuck(key));
        }
        text = new;
    }
    Ok(text)
}

/// `text`, whose tables are in `root`, with `key` set to `value`: in place of the value that it
/// has, else on a line below the first one that has the key commented out, else before the first
/// table and the comment directly above that, or at the end.
fn set(text: &str, root: &DeTable<'_>, key: &str, value: &Value) -> String {
    if let Some((_, old)) = root.iter().find(|(name, _)| name.get_ref() == key) {
        let mut new = text.to_owned();
        new.replace_range(old.span(), &written(value));
        return new;
    }
    let mut values = Vec::new();
    collect_values(root, &mut values);
    let inside = |at: usize| {
        values
            .iter()
            .any(|value| value.start < at && at < value.end)
    };
    let start = text.len() - text.trim_start_matches('\u{feff}').len();
    let mut at = start;
    // Where the comment begins that ends directly above the current line.
    let mut comment = start;
    let mut place = None;
    for line in text[start..].split_inclusive('\n') {
        let end = at + line.len();
        let whole = !inside(at);
        if whole && is_commented(line, key) {
            place = Some(end);
            break;
        }
        if whole && line.trim_start().starts_with('[') {
            place = Some(comment);
            break;
        }
        if !(whole && line.trim_start().starts_with('#')) {
            comment = end;
        }
        at = end;
    }
    let line = format!("{key} = {}", written(value));
    with_line(text, place.unwrap_or(text.len()), &line)
}

/// Adds to `spans` where the values of `table` are that stand behind a key.
fn collect_values(table: &DeTable<'_>, spans: &mut Vec<Range<usize>>) {
    for (key, value) in table {
        if value.span().start >= key.span().end {
            spans.push(value.span());
        } else if let DeValue::Table(table) = value.get_ref() {
            // A dotted key or a header, whose values are further on.
            collect_values(table, spans);
        }
    }
}

/// Whether `line` is a comment that sets `key`.
fn is_commented(line: &str, key: &str) -> bool {
    let blank = [' ', '\t'];
    let rest = line.strip_prefix('#');
    let rest = rest.and_then(|rest| rest.trim_start_matches(blank).strip_prefix(key));
    rest.is_some_and(|rest| rest.trim_start_matches(blank).starts_with('='))
}

/// `text` with `line` added at `at`, where a line begins or the text ends, with the line ending
/// that the text has.
fn with_line(text: &str, at: usize, line: &str) -> String {
    let (before, after) = text.split_at(at);
    let ending = match text.find('\n') {
        Some(end) if text[..end].ends_with('\r') => "\r\n",
        _ => "\n",
    };
    let open = after.is_empty() && !before.is_empty() && !before.ends_with('\n');
    if open {
        format!("{before}{ending}{line}")
    } else {
        format!("{before}{line}{ending}{after}")
    }
}

/// `value` as it is written in the file.
fn written(value: &Value) -> String {
    match value {
        Value::String(text) => quoted(text),
        Value::Array(items) => {
            let items: Vec<_> = items.iter().map(written).collect();
            format!("[{}]", items.join(", "))
        }
        value => value.to_string(),
    }
}

/// `text` as a basic string of TOML.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c.is_ascii_control() => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Puts `text` in the place of the file at `path`, or of the one that a link there leads to. The
/// file is the old or the new one at any time, never a part of it.
fn replace(path: &Path, text: &str) -> Result<(), SaveError> {
    let path = &fs::canonicalize(path).map_err(SaveError::Write)?;
    let old = fs::metadata(path).map_err(SaveError::Write)?;
    if !old.is_file() {
        let e = io::Error::other("it is not a regular file");
        return Err(SaveError::Write(e));
    }
    // To take its place needs no permission of the file itself, so that is asked for here.
    let open = OpenOptions::new().write(true).open(path);
    match open {
        Ok(_) if !old.permissions().readonly() => {}
        Err(e) if e.kind() != ErrorKind::PermissionDenied => return Err(SaveError::Write(e)),
        _ => return Err(SaveError::ReadOnly),
    }
    let mut name = OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    name.push(format!(".{}-{}", std::process::id(), now.as_nanos()));
    let copy = &path.with_file_name(name);
    let mut options = OpenOptions::new();
    let options = options.write(true).create_new(true).mode(0o600);
    let file = options.open(copy).map_err(SaveError::Write)?;
    let written = fill(file, &old, text).and_then(|()| fs::rename(copy, path));
    if let Err(e) = written {
        let _ = fs::remove_file(copy);
        return Err(SaveError::Write(e));
    }
    // The new name lasts through a power cut as well. The file is in place either way.
    let folder = path.parent().map(File::open);
    if let Some(Ok(folder)) = folder {
        let _ = folder.sync_all();
    }
    Ok(())
}

/// Writes `text` to `file`, down to the disk. The file gets the user, the group and the mode of
/// `old`.
fn fill(mut file: File, old: &fs::Metadata, text: &str) -> io::Result<()> {
    // Only root can give a file to somebody else.
    let _ = fchown(&file, Some(old.uid()), None);
    let mut mode = old.mode() & 0o777;
    if fchown(&file, None, Some(old.gid())).is_err() {
        // Another group than that of the file may do no more than everybody.
        mode = mode & !0o070 | (mode & 0o007) << 3;
    }
    file.set_permissions(Permissions::from_mode(mode))?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::app::settings::{Change, Settings};
    use crate::config::{Config, LyricsAlign, WindowTheme};
    use crate::layout::Layout;
    use crate::ui::fonts::{DisplayFonts, TextLook};

    /// A folder of a test's own, which goes with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("encore-save-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        /// A config file with `text`.
        fn with(name: &str, text: &str) -> (Self, PathBuf) {
            let folder = Self::new(name);
            let file = folder.0.join("config.toml");
            fs::write(&file, text).unwrap();
            (folder, file)
        }

        fn names(&self) -> Vec<String> {
            let files = fs::read_dir(&self.0).unwrap();
            let name = |file: io::Result<fs::DirEntry>| file.unwrap().file_name();
            let mut names: Vec<_> = files.map(|f| name(f).into_string().unwrap()).collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, Permissions::from_mode(0o700));
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().mode() & 0o7777
    }

    fn unsaved(values: &[(&'static str, Value)]) -> Unsaved {
        Unsaved {
            values: values.to_vec(),
            fonts: None,
        }
    }

    fn blend() -> Unsaved {
        unsaved(&[("layout", "blend".into())])
    }

    fn edited(text: &str, values: &[(&'static str, Value)]) -> Result<String, SaveError> {
        edit(text, file::table(text).unwrap(), values)
    }

    /// `text` with the layout set to Blend and the clock turned off.
    fn both(text: &str) -> String {
        edited(text, &[("layout", "blend".into()), ("clock", false.into())]).unwrap()
    }

    /// A value for every key that can be saved.
    fn every_value() -> Vec<(&'static str, Value)> {
        let fonts = vec!["Figtree".to_owned(), "/f/A \"b\" \\ c.ttf".to_owned()];
        vec![
            ("layout", "blend".into()),
            ("lyrics", false.into()),
            ("lyrics_align", "left".into()),
            ("lyrics_flow", "classic".into()),
            ("lyrics_writing", "live".into()),
            ("motion", false.into()),
            ("artist_bg", false.into()),
            ("tint", false.into()),
            ("window_theme", "cover".into()),
            ("skip_buttons", false.into()),
            ("clock", false.into()),
            ("display_font", "Inter".into()),
            ("display_fonts", fonts.into()),
        ]
    }

    #[test]
    fn each_key_lands_below_its_comment_in_the_starter() {
        let starter = file::starter();
        for (key, value) in every_value() {
            let new = edited(&starter, &[(key, value.clone())]).unwrap();
            let lines: Vec<&str> = new.split_inclusive('\n').collect();
            let set = format!("{key} = ");
            let place = lines.iter().position(|line| line.starts_with(&set));
            let place = place.expect(key);
            assert!(lines[place - 1].starts_with(&format!("# {set}")), "{key}");
            let rest = [&lines[..place], &lines[place + 1..]].concat().concat();
            assert_eq!(rest, starter, "{key}");
            let table = file::table(&new).unwrap();
            assert_eq!(table[key], value);
        }
        // All of them at once, and then once more, when they are only replaced.
        let all = edited(&starter, &every_value()).unwrap();
        let added = every_value().len();
        assert_eq!(all.lines().count(), starter.lines().count() + added);
        assert_eq!(edited(&all, &every_value()).unwrap(), all);
        let other = edited(&all, &[("layout", "vibrant".into())]).unwrap();
        assert_eq!(other, all.replace("\"blend\"\n", "\"vibrant\"\n"));
    }

    #[test]
    fn a_value_is_replaced_and_nothing_beside_it() {
        for (old, new) in [
            (
                "layout = \"classic\" # mine\n",
                "layout = \"blend\" # mine\n",
            ),
            ("  layout='classic'#mine", "  layout=\"blend\"#mine"),
            (
                "\"layout\"\t=\t\"\"\"\nclassic\"\"\"\r\nlyrics = true",
                "\"layout\"\t=\t\"blend\"\r\nlyrics = true",
            ),
            // The commented one above it stays a comment.
            (
                "# layout = \"a\"\nlayout = 3\n",
                "# layout = \"a\"\nlayout = \"blend\"\n",
            ),
            (
                "layout = { a = 1 } # b\n[mpd]\n",
                "layout = \"blend\" # b\n[mpd]\n",
            ),
            ("layout = \"blend\"\n", "layout = \"blend\"\n"),
            ("layout = 'blend'\n", "layout = 'blend'\n"),
        ] {
            let edited = edited(old, &[("layout", "blend".into())]);
            assert_eq!(edited.unwrap(), new);
        }
    }

    #[test]
    fn a_new_line_goes_before_the_first_table() {
        let set = "layout = \"blend\"\nclock = false\n";
        for (old, new) in [
            ("", set.to_owned()),
            ("lyrics = true\n", format!("lyrics = true\n{set}")),
            (
                "lyrics = true",
                "lyrics = true\nlayout = \"blend\"\nclock = false".to_owned(),
            ),
            ("[mpd]\nport = 1\n", format!("{set}[mpd]\nport = 1\n")),
            ("[mpd]", format!("{set}[mpd]")),
            ("  [ mpd ]\n", format!("{set}  [ mpd ]\n")),
            // Above the comment on the table, but below one that stands apart.
            (
                "# Mine\n\n# Server\n#\n[mpd]\n",
                format!("# Mine\n\n{set}# Server\n#\n[mpd]\n"),
            ),
            (
                "lyrics = true # a\n# Server\n[mpd]\n",
                format!("lyrics = true # a\n{set}# Server\n[mpd]\n"),
            ),
            // The keys of a table are others, and so are comments there.
            (
                "[other]\n# layout = \"a\"\nlayout = \"b\"\nclock = 1\n",
                format!("{set}[other]\n# layout = \"a\"\nlayout = \"b\"\nclock = 1\n"),
            ),
            (
                "[[display_fonts]]\ndisplay_font = \"A\"\nclock = 1\n",
                format!("{set}[[display_fonts]]\ndisplay_font = \"A\"\nclock = 1\n"),
            ),
            ("\u{feff}[mpd]\n", format!("\u{feff}{set}[mpd]\n")),
        ] {
            assert_eq!(both(old), new, "{old}");
        }
    }

    #[test]
    fn a_new_line_ends_like_the_others() {
        for text in [
            "lyrics = true\n# layout = \"a\"\n#clock=true\n\n[mpd]\nport = 1\n",
            "# Mine\n\nlyrics = true\n",
            "lyrics = true\n[mpd]",
        ] {
            let windows = text.replace('\n', "\r\n");
            assert_eq!(both(&windows), both(text).replace('\n', "\r\n"));
        }
    }

    #[test]
    fn only_a_comment_that_sets_the_key_is_one() {
        let line = "layout = \"blend\"\n";
        for (text, below) in [
            ("#layout=\"a\"\n", true),
            ("#  \tlayout \t= \"a\"\n", true),
            ("# layouts = 1\n", false),
            ("# my layout = 1\n", false),
            ("# layout\n", false),
            ("## layout = 1\n", false),
        ] {
            let text = format!("{text}lyrics = true\n");
            let new = edited(&text, &[("layout", "blend".into())]).unwrap();
            let expected = if below {
                text.replace("lyrics", &format!("{line}lyrics"))
            } else {
                format!("{text}{line}")
            };
            assert_eq!(new, expected);
        }
        // The first of two.
        let new = edited("# layout = 1\n# layout = 2\n", &blend().values);
        assert_eq!(new.unwrap(), format!("# layout = 1\n{line}# layout = 2\n"));
    }

    #[test]
    fn what_is_inside_a_value_is_neither_a_comment_nor_a_table() {
        let array = "display_fonts = [\n# layout = \"a\"\n  \"A\",\n[\n\"B\"\n],\n]\n";
        let string = "mpris_player = \"\"\"\n# clock = 1\n[mpd]\n\"\"\"\n";
        let dotted = "a.b = [\n# layout = 1\n[1],\n]\n";
        for text in [array, string, dotted, &[array, string, dotted].concat()] {
            let set = "layout = \"blend\"\nclock = false\n";
            assert_eq!(both(text), format!("{text}{set}"));
            let (port, server) = ("lyrics = true\n", "# a\n[mpd]\n");
            assert_eq!(
                both(&format!("{text}{port}{server}")),
                format!("{text}{port}{set}{server}")
            );
        }
    }

    #[test]
    fn font_tables_keep_their_keys() {
        let text = "display_fonts = [\n  \"Figtree\",\n  { display_font = \"A\", clock = 2 }, # a\n]\ndisplay_font = \"A\"\n";
        let new = edited(text, &[("display_font", "B".into())]).unwrap();
        assert_eq!(
            new,
            text.replace("\ndisplay_font = \"A\"", "\ndisplay_font = \"B\"")
        );
    }

    #[test]
    fn a_text_is_written_as_a_basic_string() {
        for text in [
            "/f/A \"b\"/C:\\new\\Ünï.ttf",
            "it's",
            "",
            "a\tb\nc\r\u{0}\u{1b}\u{7f}",
        ] {
            let new = edited("", &[("display_font", text.into())]).unwrap();
            assert!(new.starts_with("display_font = \"") && new.ends_with("\"\n"));
            assert_eq!(new.lines().count(), 1);
            assert_eq!(file::table(&new).unwrap()["display_font"], text.into());
        }
        let new = edited("", &[("display_font", "a\"b\\c".into())]).unwrap();
        assert_eq!(new, "display_font = \"a\\\"b\\\\c\"\n");
    }

    /// Where a setting cannot be changed alone, the file stays as it is.
    #[test]
    fn nothing_is_written_that_changes_something_else() {
        for text in [
            "clock.a = 1\n",
            "clock.a = 1\nclock.b = 2\n",
            "[clock]\na = 1\n",
            "[clock.a]\nb = 1\n",
            "[[clock]]\na = 1\n",
        ] {
            let (folder, file) = Folder::with("stuck", text);
            let clock = unsaved(&[("layout", "blend".into()), ("clock", false.into())]);
            let error = save(&file, &|_| None, &clock).unwrap_err();
            assert!(matches!(error, SaveError::Stuck("clock")), "{error:?}");
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
            assert_eq!(folder.names(), ["config.toml"]);
        }
        // What the file has otherwise is no obstacle, not even a number that is none.
        let text = "colour = [nan, 1979-05-27]\n\n[mpd]\nhost = \"a@b\"\n[mpd.c]\nd = -0.0\n";
        let set = "layout = \"blend\"\nclock = false\n";
        assert_eq!(
            both(text),
            text.replace("[mpd]\n", &format!("{set}[mpd]\n"))
        );
    }

    /// The next start gives the settings saved, and everything else as before.
    #[test]
    fn a_start_after_saving_has_the_settings_saved() {
        let text = "\
            layout = \"blend\" # mine\n\
            lyrics = false\n\
            colour = 1\n\
            up_next_size = 0.8\n\
            display_font = \"/nonexistent/A.ttf\"\n\
            display_fonts = [\"Figtree\", { display_font = \"/nonexistent/A.ttf\", title_size = 2 }]\n\
            \n\
            [mpd]\n\
            host = \"hunter2@box\"\n";
        let (_folder, file) = Folder::with("start", text);
        let start = || {
            let text = fs::read_to_string(&file).unwrap();
            let config = Config::from_sources(|_| None, &file::parse(&text), |_| None, None);
            let index = config.display_font_index();
            let fonts = DisplayFonts::new(&config.display_fonts, index, None, || {});
            let settings = Settings::new(&config, fonts, TextLook::default());
            (config, settings, file::parse(&text))
        };
        let (old, mut settings, mut values) = start();
        assert!(settings.unsaved().is_empty());
        let classic = Layout::from_id("encore-classic").unwrap();
        for change in [
            Change::Layout(classic),
            Change::Lyrics,
            Change::AlignLyrics(LyricsAlign::Left),
            Change::ArtistBackground,
            Change::WindowTheme(WindowTheme::Cover),
        ] {
            settings.apply(change);
        }
        let artist = settings.artist_bg();
        settings
            .save(|unsaved| save(&file, &|_| None, unsaved))
            .unwrap();
        let (new, again, saved) = start();
        assert!(again.unsaved().is_empty());
        assert_eq!(again.layout, classic);
        assert!(again.lyrics_enabled);
        assert_eq!(again.lyrics_align(), LyricsAlign::Left);
        assert_eq!(again.artist_bg(), artist);
        assert_eq!(again.window_theme, WindowTheme::Cover);
        assert_eq!(new.mpd_password, old.mpd_password);
        assert_eq!(new.display_fonts, old.display_fonts);
        for (key, value) in [
            ("ENCORE_LAYOUT", "encore-classic"),
            ("ENCORE_LYRICS", "on"),
            ("ENCORE_LYRICS_ALIGN", "left"),
            ("ENCORE_ARTIST_BG", if artist { "on" } else { "off" }),
            ("ENCORE_WINDOW_THEME", "cover"),
        ] {
            values.values.insert(key, value.to_owned());
        }
        assert_eq!(saved.values, values.values);
    }

    #[test]
    fn a_missing_file_is_made_from_the_starter() {
        let folder = Folder::new("missing");
        let file = folder.0.join("encore").join("config.toml");
        assert!(save(&file, &|_| None, &blend()).unwrap().is_empty());
        let expected = edited(&file::starter(), &blend().values).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), expected);
        assert_ne!(expected, file::starter());
        // An empty one is a file.
        fs::write(&file, "").unwrap();
        save(&file, &|_| None, &blend()).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "layout = \"blend\"\n");
    }

    #[test]
    fn invalid_toml_is_left_alone_and_only_its_line_is_told() {
        let secret = "layout = \"classic\"\n\nhost = hunter2@box\nclock = true\n";
        let (folder, file) = Folder::with("invalid", secret);
        let error = save(&file, &|_| None, &blend()).unwrap_err();
        assert_eq!(fs::read_to_string(&file).unwrap(), secret);
        assert_eq!(folder.names(), ["config.toml"]);
        let said = error.to_string();
        assert_eq!(
            said,
            "The config file could not be read as TOML. Correct line 3 and save again"
        );
        for text in [said, format!("{error:?}")] {
            assert!(!text.contains("hunter2") && !text.contains("box"), "{text}");
        }
        // Neither is what is no text at all.
        fs::write(&file, b"a = \"\xff\"\n").unwrap();
        let error = save(&file, &|_| None, &blend()).unwrap_err();
        assert!(matches!(error, SaveError::Read(_)), "{error:?}");
        assert_eq!(fs::read(&file).unwrap(), b"a = \"\xff\"\n");
    }

    #[test]
    fn a_link_stays_and_the_file_behind_it_keeps_its_mode() {
        for bits in [0o600, 0o640, 0o644, 0o664] {
            let folder = Folder::new("link");
            let [home, dotfiles] = ["home", "dotfiles"].map(|name| folder.0.join(name));
            fs::create_dir(&home).unwrap();
            fs::create_dir(&dotfiles).unwrap();
            let target = dotfiles.join("encore.toml");
            fs::write(&target, "lyrics = true\n").unwrap();
            set_mode(&target, bits);
            let link = home.join("config.toml");
            std::os::unix::fs::symlink("../dotfiles/encore.toml", &link).unwrap();
            save(&link, &|_| None, &blend()).unwrap();
            assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
            let text = fs::read_to_string(&target).unwrap();
            assert_eq!(text, "lyrics = true\nlayout = \"blend\"\n");
            assert_eq!(mode(&target), bits);
            for folder in [home, dotfiles] {
                assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
            }
        }
    }

    #[test]
    fn a_link_to_nowhere_is_an_error() {
        let folder = Folder::new("nowhere");
        let link = folder.0.join("config.toml");
        std::os::unix::fs::symlink("gone.toml", &link).unwrap();
        let error = save(&link, &|_| None, &blend()).unwrap_err();
        assert!(matches!(error, SaveError::Read(_)), "{error:?}");
        assert_eq!(folder.names(), ["config.toml"]);
    }

    #[test]
    fn a_read_only_file_is_left_alone() {
        let text = "lyrics = true\n";
        let (folder, file) = Folder::with("read-only", text);
        set_mode(&file, 0o444);
        let error = save(&file, &|_| None, &blend()).unwrap_err();
        assert!(matches!(error, SaveError::ReadOnly), "{error:?}");
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
        assert_eq!(mode(&file), 0o444);
        assert_eq!(folder.names(), ["config.toml"]);
        // With nothing to change in it, there is nothing to write.
        let same = unsaved(&[("lyrics", true.into())]);
        assert!(save(&file, &|_| None, &same).is_ok());
    }

    #[test]
    fn a_read_only_folder_is_an_error() {
        let text = "lyrics = true\n";
        let (folder, file) = Folder::with("folder", text);
        set_mode(&folder.0, 0o500);
        if File::create(folder.0.join("probe")).is_ok() {
            // Nothing is read-only for root.
            return;
        }
        let error = save(&file, &|_| None, &blend()).unwrap_err();
        assert!(matches!(error, SaveError::Write(_)), "{error:?}");
        let missing = folder.0.join("encore").join("config.toml");
        let error = save(&missing, &|_| None, &blend()).unwrap_err();
        assert!(matches!(error, SaveError::Create(_)), "{error:?}");
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
        assert_eq!(folder.names(), ["config.toml"]);
    }

    #[test]
    fn fonts_are_listed_where_nothing_lists_any() {
        let fonts = Unsaved {
            values: vec![("display_font", "Figtree".into())],
            fonts: Some(vec!["Figtree".into(), "/f/In\"ter.ttf".into()]),
        };
        let listed =
            "display_font = \"Figtree\"\ndisplay_fonts = [\"Figtree\", \"/f/In\\\"ter.ttf\"]\n";
        let alone = "display_font = \"Figtree\"\n";
        let old = "display_font = \"/f/In\\\"ter.ttf\"\n";
        let list = "display_fonts = [\"A\"]\n";
        let broken = "display_fonts = 3\n";
        for (text, variable, expected) in [
            (old, None, listed.to_owned()),
            (old, Some(("ENCORE_DISPLAY_FONTS", " ")), listed.to_owned()),
            (old, Some(("ENCORE_DISPLAY_FONTS", "A")), alone.to_owned()),
            (
                old,
                Some(("MPD_DISPLAY_DISPLAY_FONTS", "A")),
                alone.to_owned(),
            ),
            (list, None, format!("{list}{alone}")),
            // One that cannot be used is still the user's.
            (broken, None, format!("{broken}{alone}")),
        ] {
            let (_folder, file) = Folder::with("fonts", text);
            let env = |key: &str| {
                let (name, value) = variable?;
                (key == name).then(|| value.to_owned())
            };
            assert!(save(&file, &env, &fonts).unwrap().is_empty());
            assert_eq!(fs::read_to_string(&file).unwrap(), expected);
        }
    }

    #[test]
    fn the_variables_that_override_what_is_saved_are_named() {
        let values = unsaved(&[("layout", "blend".into()), ("clock", false.into())]);
        for (set, named) in [
            (&[][..], &[][..]),
            (&[("ENCORE_LAYOUT", "classic")], &["ENCORE_LAYOUT"]),
            (&[("MPD_DISPLAY_LAYOUT", "a")], &["MPD_DISPLAY_LAYOUT"]),
            (
                &[("ENCORE_LAYOUT", "a"), ("MPD_DISPLAY_LAYOUT", "b")],
                &["ENCORE_LAYOUT"],
            ),
            // A blank one hides the other.
            (&[("ENCORE_LAYOUT", " "), ("MPD_DISPLAY_LAYOUT", "b")], &[]),
            (&[("ENCORE_TINT", "off"), ("ENCORE_LYRICS", "off")], &[]),
            (
                &[("MPD_DISPLAY_CLOCK", "on"), ("ENCORE_LAYOUT", "a")],
                &["ENCORE_LAYOUT", "MPD_DISPLAY_CLOCK"],
            ),
        ] {
            let (_folder, file) = Folder::with("variables", "");
            let env = |key: &str| {
                let (_, value) = set.iter().find(|(name, _)| *name == key)?;
                Some((*value).to_owned())
            };
            assert_eq!(save(&file, &env, &values).unwrap(), named, "{set:?}");
        }
    }
}
