//! The three font roles. The interface font, the bundled Lexend Deca, sets the app window, its menu
//! button, notifications and every other piece of egui chrome. The display font sets the now
//! playing display and exported clips; it defaults to the bundled Figtree and can be any installed
//! font family or font file, switched while running, each with its own text sizes. The Up next font
//! sets the Up next card: the display font unless a font of its own is configured. Beside them, the
//! bundled Caveat writes the Handwritten layout's lyrics and the bundled Crimson Pro prints its
//! notes.
//!
//! Each role has its own egui font families, so switching the display font only replaces the
//! font data of the display families and, while it has no font of its own, the Up next family.
//! egui's default fonts stay behind every family as glyph fallbacks (emoji, symbols and scripts
//! the chosen fonts lack).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{mpsc, Arc};

use egui::epaint::text::VariationCoords;
use egui::{FontData, FontDefinitions, FontFamily, FontTweak};
use log::{info, warn};

use crate::config::{FontEntry, TextSizes};

/// Font data and family of the interface's regular face; it heads the proportional family.
pub const INTERFACE_REGULAR: &str = "interface-regular";
/// Font data and family name of the interface's bold face.
pub const INTERFACE_BOLD: &str = "bold";
/// Font data of the bundled Figtree behind the interface font, for the glyphs it lacks.
const INTERFACE_FALLBACK: &str = "interface-fallback";
const INTERFACE_FALLBACK_BOLD: &str = "interface-fallback-bold";
/// Font data and family name of the display font's regular face.
pub const DISPLAY_REGULAR: &str = "display";
/// Font data and family name of the display font's bold face.
pub const DISPLAY_BOLD: &str = "display-bold";
/// Font data and family name of the Up next card's bold face.
pub const UP_NEXT_BOLD: &str = "up-next-bold";
/// Font data and family name of the bundled Caveat, the Handwritten layout's writing.
pub const HANDWRITING: &str = "handwriting";
/// Font data and family name of the bundled Crimson Pro, for the notes on the Handwritten layout.
pub const BOOK: &str = "book";
/// Font data and family name of its italics.
pub const BOOK_ITALIC: &str = "book-italic";

/// Name of the bundled display font, which needs no lookup.
pub const BUNDLED_NAME: &str = "Figtree";

/// Weights set on a variable font's `wght` axis for the regular and bold faces.
const REGULAR_WEIGHT: f32 = 400.0;
const BOLD_WEIGHT: f32 = 700.0;
/// Weight of the lines [`semibold`] sets.
const SEMIBOLD_WEIGHT: f32 = 600.0;

/// The faces of a display font, ready to install.
#[derive(Clone)]
pub struct DisplayFont {
    name: String,
    regular: Arc<FontData>,
    bold: Arc<FontData>,
}

impl DisplayFont {
    /// The bundled Figtree.
    pub fn bundled() -> Self {
        Self {
            name: BUNDLED_NAME.to_owned(),
            regular: Arc::new(FontData::from_static(include_bytes!(
                "../../assets/font/Figtree-Regular.ttf"
            ))),
            bold: Arc::new(FontData::from_static(include_bytes!(
                "../../assets/font/Figtree-Bold.ttf"
            ))),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

impl Default for DisplayFont {
    fn default() -> Self {
        Self::bundled()
    }
}

impl std::fmt::Debug for DisplayFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("DisplayFont").field(&self.name).finish()
    }
}

/// How the now playing display sets its text; exported clips take the same look.
#[derive(Clone, Debug)]
pub struct TextLook {
    /// The display font.
    pub font: DisplayFont,
    /// The text sizes that go with `font`.
    pub sizes: TextSizes,
    /// Font of the Up next card; it follows `font` when `None`.
    pub up_next_font: Option<DisplayFont>,
    /// Multiplier of the Up next card's text size.
    pub up_next_size: f32,
}

impl TextLook {
    /// Installs the fonts of this look; see [`install`].
    pub fn install(&self, ctx: &egui::Context) {
        install(ctx, &self.font, self.up_next_font.as_ref());
    }

    /// Takes on the font and sizes of a switch, together, and says whether `change` was one
    /// and so needs installing. Nothing changes while a font is still loading or after a
    /// failure.
    pub fn follow(&mut self, change: &Change) -> bool {
        match change {
            Change::Switched(font, sizes) => {
                self.font = font.clone();
                self.sizes = *sizes;
                true
            }
            _ => false,
        }
    }
}

impl Default for TextLook {
    fn default() -> Self {
        Self {
            font: DisplayFont::default(),
            sizes: TextSizes::default(),
            up_next_font: None,
            up_next_size: 1.0,
        }
    }
}

/// The font definitions of every role, with `display` as the display font and `up_next` as the
/// Up next card's, which is `display` when `None`.
pub fn definitions(display: &DisplayFont, up_next: Option<&DisplayFont>) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    // egui's own proportional fonts, kept behind every family as fallbacks.
    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let bundled = DisplayFont::bundled();
    let data = [
        (
            INTERFACE_REGULAR,
            Arc::new(FontData::from_static(include_bytes!(
                "../../assets/font/LexendDeca-Regular.ttf"
            ))),
        ),
        (
            INTERFACE_BOLD,
            Arc::new(FontData::from_static(include_bytes!(
                "../../assets/font/LexendDeca-Bold.ttf"
            ))),
        ),
        (INTERFACE_FALLBACK, bundled.regular),
        (INTERFACE_FALLBACK_BOLD, bundled.bold),
        (DISPLAY_REGULAR, Arc::clone(&display.regular)),
        (DISPLAY_BOLD, Arc::clone(&display.bold)),
        (UP_NEXT_BOLD, Arc::clone(&up_next.unwrap_or(display).bold)),
        (
            HANDWRITING,
            Arc::new(with_weight(
                FontData::from_static(include_bytes!("../../assets/font/Caveat.ttf")),
                BOLD_WEIGHT,
            )),
        ),
        (
            BOOK,
            Arc::new(with_weight(
                FontData::from_static(include_bytes!("../../assets/font/CrimsonPro.ttf")),
                REGULAR_WEIGHT,
            )),
        ),
        (
            BOOK_ITALIC,
            Arc::new(with_weight(
                FontData::from_static(include_bytes!("../../assets/font/CrimsonPro-Italic.ttf")),
                REGULAR_WEIGHT,
            )),
        ),
    ];
    for (name, data) in data {
        fonts.font_data.insert(name.to_owned(), data);
    }
    // Lexend Deca lacks arrows, which the interface's key caps show; Figtree has them and
    // matches it more closely than egui's fallbacks.
    let families = [
        (
            FontFamily::Proportional,
            &[INTERFACE_REGULAR, INTERFACE_FALLBACK][..],
        ),
        (
            FontFamily::Name(INTERFACE_BOLD.into()),
            &[INTERFACE_BOLD, INTERFACE_FALLBACK_BOLD],
        ),
        (FontFamily::Name(DISPLAY_REGULAR.into()), &[DISPLAY_REGULAR]),
        (FontFamily::Name(DISPLAY_BOLD.into()), &[DISPLAY_BOLD]),
        (FontFamily::Name(UP_NEXT_BOLD.into()), &[UP_NEXT_BOLD]),
        // Letters Caveat lacks come from the display font.
        (
            FontFamily::Name(HANDWRITING.into()),
            &[HANDWRITING, DISPLAY_BOLD],
        ),
        // The same for Crimson Pro.
        (FontFamily::Name(BOOK.into()), &[BOOK, DISPLAY_REGULAR]),
        (
            FontFamily::Name(BOOK_ITALIC.into()),
            &[BOOK_ITALIC, DISPLAY_REGULAR],
        ),
    ];
    for (family, faces) in families {
        let mut chain: Vec<String> = faces.iter().map(|f| (*f).to_owned()).collect();
        chain.extend(fallbacks.iter().cloned());
        fonts.families.insert(family, chain);
    }
    fonts
}

/// Installs every role's fonts, as in [`definitions`]. Text laid out after this call uses them;
/// otherwise they take over from the next frame.
pub fn install(ctx: &egui::Context, display: &DisplayFont, up_next: Option<&DisplayFont>) {
    ctx.set_fonts(definitions(display, up_next));
}

/// What an entry of the display font list names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontSpec {
    /// The bundled Figtree.
    Bundled,
    /// The family name of an installed font, looked up with fontconfig.
    Family(String),
    /// A font file: its regular face, with a bold sibling when there is one.
    File(PathBuf),
}

impl FontSpec {
    /// Reads a list entry: "Figtree" (any case) is the bundled font, a path to a font file
    /// (ending in `.ttf`, `.otf`, `.ttc` or `.otc`, or starting with `/`, `~/` or `./`) a
    /// file with `~` expanded against `home`, and anything else a family name.
    pub fn parse(entry: &str, home: Option<&Path>) -> Self {
        let entry = entry.trim();
        let lower = entry.to_lowercase();
        let font_file = [".ttf", ".otf", ".ttc", ".otc"]
            .iter()
            .any(|ext| lower.ends_with(ext));
        let path_like = ["/", "~/", "./"].iter().any(|p| entry.starts_with(p));
        if entry.eq_ignore_ascii_case(BUNDLED_NAME) {
            Self::Bundled
        } else if font_file || path_like {
            let path = match (entry.strip_prefix("~/"), home) {
                (Some(rest), Some(home)) => home.join(rest),
                _ => PathBuf::from(entry),
            };
            Self::File(path)
        } else {
            Self::Family(entry.to_owned())
        }
    }

    /// The name shown when switching to the font: the family, or a file's name without its
    /// extension and a trailing "Regular".
    pub fn display_name(&self) -> String {
        match self {
            Self::Bundled => BUNDLED_NAME.to_owned(),
            Self::Family(name) => name.clone(),
            Self::File(path) => {
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let trimmed = stem
                    .strip_suffix("Regular")
                    .or_else(|| stem.strip_suffix("regular"))
                    .map(|s| s.trim_end_matches(['-', '_', ' ']))
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&stem);
                trimmed.to_owned()
            }
        }
    }
}

/// Where the bold face of a regular font file would be: the same name with its last "Regular"
/// (or "regular") replaced by "Bold" (or "bold"). `None` when the name has neither.
pub fn bold_sibling(regular: &Path) -> Option<PathBuf> {
    let name = regular.file_name()?.to_str()?;
    let (at, bold) = [("Regular", "Bold"), ("regular", "bold")]
        .iter()
        .filter_map(|(from, to)| name.rfind(from).map(|at| ((at, from.len()), *to)))
        .max_by_key(|((at, _), _)| *at)?;
    let (start, len) = at;
    let renamed = format!("{}{bold}{}", &name[..start], &name[start + len..]);
    Some(regular.with_file_name(renamed))
}

/// The `fc-match` output format: file, face index and family names, one per line.
const FC_FORMAT: &str = r"%{file}\n%{index}\n%{family}\n";

/// A font fontconfig picked for a pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FcMatch {
    pub file: PathBuf,
    /// Face index within the file; for a variable font the named instance sits in the upper
    /// 16 bits.
    pub index: u32,
    /// Every family name of the font, localised names included.
    pub families: Vec<String>,
}

impl FcMatch {
    /// Whether one of the font's family names is `wanted`, ignoring case. fontconfig always
    /// returns some font, so this tells a real match from a substitute.
    pub fn is_family(&self, wanted: &str) -> bool {
        let wanted = wanted.trim().to_lowercase();
        self.families
            .iter()
            .any(|f| f.trim().to_lowercase() == wanted)
    }

    /// The face within the file, without a variable font's named instance.
    fn face_index(&self) -> u32 {
        self.index & 0xFFFF
    }
}

/// Reads `fc-match -f` output in [`FC_FORMAT`]. `None` when it names no file.
pub fn parse_fc_match(output: &str) -> Option<FcMatch> {
    let mut lines = output.lines();
    let file = lines.next()?.trim();
    if file.is_empty() {
        return None;
    }
    let index = lines
        .next()
        .and_then(|l| l.trim().parse().ok())
        .unwrap_or(0);
    let families = lines.next().map(split_families).unwrap_or_default();
    Some(FcMatch {
        file: PathBuf::from(file),
        index,
        families,
    })
}

/// Splits fontconfig's comma-separated family list, undoing its backslash escapes.
fn split_families(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => current.extend(chars.next()),
            ',' => out.push(std::mem::take(&mut current)),
            c => current.push(c),
        }
    }
    out.push(current);
    out.retain(|f| !f.trim().is_empty());
    out
}

/// A fontconfig pattern for `family` with `property` (such as `style=Bold`), escaping the
/// characters fontconfig gives a meaning in family names.
pub fn fc_pattern(family: &str, property: &str) -> String {
    let mut out = String::new();
    for c in family.trim().chars() {
        if matches!(c, '\\' | '-' | ':' | ',') {
            out.push('\\');
        }
        out.push(c);
    }
    format!("{out}:{property}")
}

/// Why a family could not be looked up.
#[derive(Debug)]
enum LookupError {
    /// `fc-match` could not be run.
    NoFontconfig,
    /// Fontconfig has no such family; the font it substitutes, if any.
    NotInstalled(Option<String>),
}

/// Runs `fc-match` for `family` with `property`; only a font of that family counts.
fn fc_match(family: &str, property: &str) -> Result<FcMatch, LookupError> {
    let output = Command::new("fc-match")
        .arg("-f")
        .arg(FC_FORMAT)
        .arg(fc_pattern(family, property))
        .output()
        .map_err(|_| LookupError::NoFontconfig)?;
    let found = output
        .status
        .success()
        .then(|| parse_fc_match(&String::from_utf8_lossy(&output.stdout)))
        .flatten();
    match found {
        Some(m) if m.is_family(family) => Ok(m),
        Some(m) => Err(LookupError::NotInstalled(m.families.first().cloned())),
        None => Err(LookupError::NotInstalled(None)),
    }
}

/// Resolves and loads the font `spec` names; the error says why it cannot be used. Looks
/// installed families up with `fc-match` and reads font files, so it is best kept off the UI
/// thread.
pub fn resolve(spec: &FontSpec) -> Result<DisplayFont, String> {
    let name = spec.display_name();
    let (regular, bold) = match spec {
        FontSpec::Bundled => return Ok(DisplayFont::bundled()),
        FontSpec::Family(family) => {
            let regular = fc_match(family, "style=Regular").map_err(|e| match e {
                LookupError::NoFontconfig => {
                    "fc-match is not installed, so only Figtree and font files work".to_owned()
                }
                LookupError::NotInstalled(Some(other)) => {
                    format!("no installed font family is named {family:?} (fontconfig offers {other:?})")
                }
                LookupError::NotInstalled(None) => {
                    format!("no installed font family is named {family:?}")
                }
            })?;
            let bold = ["style=Bold", "weight=bold"]
                .iter()
                .find_map(|property| fc_match(family, property).ok());
            let bold = bold.map(|m| (m.file.clone(), m.face_index()));
            ((regular.file.clone(), regular.face_index()), bold)
        }
        FontSpec::File(path) => {
            let bold = bold_sibling(path).filter(|p| p.is_file()).map(|p| (p, 0));
            ((path.clone(), 0), bold)
        }
    };
    let regular_bytes = read_font(&regular.0, regular.1)?;
    let regular_data = with_weight(
        FontData::from_blob(Arc::clone(&regular_bytes), regular.1),
        REGULAR_WEIGHT,
    );
    let bold_data = match bold {
        // A missing or broken bold face falls back to the regular one.
        Some((path, index)) if path == regular.0 => Some((Arc::clone(&regular_bytes), index)),
        Some((path, index)) => match read_font(&path, index) {
            Ok(bytes) => Some((bytes, index)),
            Err(e) => {
                warn!("display font {name}: ignoring its bold face: {e}");
                None
            }
        },
        None => None,
    }
    .map_or_else(
        || FontData::from_blob(Arc::clone(&regular_bytes), regular.1),
        |(bytes, index)| FontData::from_blob(bytes, index),
    );
    Ok(DisplayFont {
        name,
        regular: Arc::new(regular_data),
        bold: Arc::new(with_weight(bold_data, BOLD_WEIGHT)),
    })
}

/// The Up next card's font from its `entry` in the display font list's forms, loaded like
/// [`resolve`]. `None` when unset, or unusable, which is logged; the card then follows the
/// display font.
pub fn load_up_next(entry: Option<&str>, home: Option<&Path>) -> Option<DisplayFont> {
    let spec = FontSpec::parse(entry?, home);
    resolve(&spec)
        .map_err(|e| {
            let name = spec.display_name();
            warn!("Up next font {name}: {e}; following the display font");
        })
        .ok()
}

/// The bytes of the font file at `path`, checked to hold an OpenType face at `index`.
fn read_font(path: &Path, index: u32) -> Result<egui::epaint::text::Blob, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    check_sfnt(&bytes, index).map_err(|e| format!("{} {e}", path.display()))?;
    Ok(Arc::new(bytes))
}

/// Font variation for a [`TextFormat`](egui::TextFormat) that sets the variable faces of its
/// family semibold, over the weight they are installed with.
pub fn semibold() -> VariationCoords {
    VariationCoords::new([(b"wght", SEMIBOLD_WEIGHT)])
}

/// Sets a variable font's weight axis to `weight`, within the axis's range, so the regular and
/// bold faces of one variable file differ. Static fonts are left as they are.
fn with_weight(data: FontData, weight: f32) -> FontData {
    let Some(axis) = data
        .variation_axes()
        .into_iter()
        .find(|a| a.tag.to_be_bytes() == *b"wght")
    else {
        return data;
    };
    let weight = weight.clamp(axis.range.min, axis.range.max);
    data.tweak(FontTweak {
        coords: VariationCoords::new([(b"wght", weight)]),
        ..Default::default()
    })
}

/// Checks that `bytes` is an OpenType or TrueType font, or a collection of them, whose face
/// `index` has the tables text layout needs. egui cannot draw with a face that fails this and
/// stops at one it cannot parse, so a font is checked before it is installed.
pub fn check_sfnt(bytes: &[u8], index: u32) -> Result<(), String> {
    let u32_at = |at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    let u16_at = |at: usize| -> Option<u16> {
        Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
    };
    let start = if bytes.starts_with(b"ttcf") {
        let count = u32_at(8).ok_or("is a truncated font collection")?;
        if index >= count {
            return Err(format!("has no face {index}"));
        }
        u32_at(12 + 4 * index as usize).ok_or("is a truncated font collection")? as usize
    } else if index == 0 {
        0
    } else {
        return Err(format!("has no face {index}"));
    };
    let version = bytes
        .get(start..start + 4)
        .ok_or("is not a font file (too short)")?;
    if ![&[0, 1, 0, 0][..], b"OTTO", b"true"].contains(&version) {
        return Err("is not a TrueType or OpenType font".to_owned());
    }
    let tables = u16_at(start + 4).ok_or("is a truncated font")?;
    let mut found = Vec::new();
    for i in 0..usize::from(tables) {
        let record = start + 12 + 16 * i;
        let tag = bytes.get(record..record + 4).ok_or("is a truncated font")?;
        let offset = u32_at(record + 8).ok_or("is a truncated font")? as usize;
        let length = u32_at(record + 12).ok_or("is a truncated font")? as usize;
        if offset
            .checked_add(length)
            .is_none_or(|end| end > bytes.len())
        {
            return Err("is a truncated font".to_owned());
        }
        found.push(tag);
    }
    for needed in [b"cmap", b"head", b"hhea", b"hmtx", b"maxp"] {
        if !found.contains(&&needed[..]) {
            let tag = String::from_utf8_lossy(needed);
            return Err(format!("is not a usable font (no {tag} table)"));
        }
    }
    Ok(())
}

/// The next entry of `len` list entries after `from`, going backwards unless `forward`,
/// wrapping around and passing over the entries that are not `usable`. `None` when no other
/// entry is usable.
pub fn step_index(
    len: usize,
    from: usize,
    forward: bool,
    usable: impl Fn(usize) -> bool,
) -> Option<usize> {
    (1..len)
        .map(|k| {
            if forward {
                (from + k) % len
            } else {
                (from + len - k) % len
            }
        })
        .find(|&i| usable(i))
}

/// A list entry's font: still being looked up, ready, or unusable.
enum Slot {
    Pending,
    Ready(DisplayFont),
    Failed,
}

/// What a step through the list or a finished lookup did.
#[derive(Debug)]
pub enum Change {
    /// Switched to this font and the sizes of its entry; install it.
    Switched(DisplayFont, TextSizes),
    /// Moved to a font whose lookup is still running; it is installed once it is ready.
    Loading(String),
    /// The list holds no other usable font.
    OnlyOne(String),
    /// The font moved to turned out unusable; the shown one stays.
    Failed(String),
}

/// How far an entry of the list is from being shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Loading,
    Ready,
    Failed,
}

/// An entry of the list of display fonts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    pub name: &'a str,
    pub status: Status,
    /// It is the entry chosen last, though its font may still be loading.
    pub selected: bool,
}

/// The display fonts to choose from, which `u` cycles through, looked up on a background thread.
pub struct DisplayFonts {
    names: Vec<String>,
    /// The family name or the path that each entry is configured with.
    configured: Vec<String>,
    slots: Vec<Slot>,
    /// The text sizes of each entry.
    sizes: Vec<TextSizes>,
    /// The entry chosen last.
    selected: usize,
    /// The entry whose font is installed.
    shown: usize,
    results: Option<mpsc::Receiver<(usize, Result<DisplayFont, String>)>>,
}

impl DisplayFonts {
    /// Loads `entries[start]` right away, falling back to the bundled Figtree when it cannot be
    /// used, with the sizes of Figtree's own entry if it has one, and looks the other entries up
    /// on a background thread, calling `wake` as each one is done.
    pub fn new(
        entries: &[FontEntry],
        start: usize,
        home: Option<&Path>,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let mut specs: Vec<FontSpec> = entries
            .iter()
            .map(|e| FontSpec::parse(&e.font, home))
            .collect();
        let mut sizes: Vec<TextSizes> = entries.iter().map(|e| e.sizes).collect();
        let mut configured: Vec<String> = entries.iter().map(|e| e.font.clone()).collect();
        if specs.is_empty() {
            specs.push(FontSpec::Bundled);
            configured.push(BUNDLED_NAME.to_owned());
            sizes.push(TextSizes::default());
        }
        let mut start = start.min(specs.len() - 1);
        let mut slots: Vec<Slot> = specs.iter().map(|_| Slot::Pending).collect();
        match resolve(&specs[start]) {
            Ok(font) => slots[start] = Slot::Ready(font),
            Err(e) => {
                warn!(
                    "display font {}: {e}; using {BUNDLED_NAME}",
                    specs[start].display_name()
                );
                slots[start] = Slot::Failed;
                start = match specs.iter().position(|s| *s == FontSpec::Bundled) {
                    Some(i) => i,
                    None => {
                        specs.insert(start, FontSpec::Bundled);
                        slots.insert(start, Slot::Pending);
                        sizes.insert(start, TextSizes::default());
                        configured.insert(start, BUNDLED_NAME.to_owned());
                        start
                    }
                };
                slots[start] = Slot::Ready(DisplayFont::bundled());
            }
        }
        let names = specs.iter().map(FontSpec::display_name).collect();
        let pending: Vec<(usize, FontSpec)> = specs
            .into_iter()
            .enumerate()
            .filter(|(i, _)| matches!(slots[*i], Slot::Pending))
            .collect();
        let results = (!pending.is_empty()).then(|| {
            let (tx, rx) = mpsc::channel();
            let spawned = std::thread::Builder::new()
                .name("display-fonts".into())
                .spawn(move || {
                    for (i, spec) in pending {
                        if tx.send((i, resolve(&spec))).is_err() {
                            return;
                        }
                        wake();
                    }
                });
            if let Err(e) = spawned {
                warn!("cannot look the display fonts up: {e}");
            }
            rx
        });
        Self {
            names,
            configured,
            slots,
            sizes,
            selected: start,
            shown: start,
            results,
        }
    }

    /// The installed display font.
    pub fn current(&self) -> DisplayFont {
        match &self.slots[self.shown] {
            Slot::Ready(font) => font.clone(),
            _ => DisplayFont::bundled(),
        }
    }

    /// What the installed display font is configured with: a family name or the path of a file.
    pub fn configured(&self) -> &str {
        &self.configured[self.shown]
    }

    /// The text sizes of the installed display font.
    pub fn sizes(&self) -> TextSizes {
        self.sizes[self.shown]
    }

    /// Takes in finished lookups; reports a switch when the selected font has become ready, or
    /// a failure when it turned out unusable.
    pub fn poll(&mut self) -> Option<Change> {
        let results: Vec<_> = self.results.as_ref()?.try_iter().collect();
        let mut change = None;
        for (i, result) in results {
            self.slots[i] = match result {
                Ok(font) => {
                    info!("display font {} is ready", self.names[i]);
                    Slot::Ready(font)
                }
                Err(e) => {
                    warn!("display font {}: {e}", self.names[i]);
                    Slot::Failed
                }
            };
            if i == self.selected && i != self.shown {
                change = Some(match &self.slots[i] {
                    Slot::Ready(font) => {
                        self.shown = i;
                        Change::Switched(font.clone(), self.sizes[i])
                    }
                    _ => {
                        self.selected = self.shown;
                        Change::Failed(self.names[i].clone())
                    }
                });
            }
        }
        change
    }

    /// The whole list, in its order.
    pub fn entries(&self) -> impl Iterator<Item = Entry<'_>> {
        let entries = self.names.iter().zip(&self.slots).enumerate();
        entries.map(|(i, (name, slot))| Entry {
            name,
            status: match slot {
                Slot::Pending => Status::Loading,
                Slot::Ready(_) => Status::Ready,
                Slot::Failed => Status::Failed,
            },
            selected: i == self.selected,
        })
    }

    /// Moves to the entry at `index`. `None` when it is unusable or the one chosen already.
    pub fn select(&mut self, index: usize) -> Option<Change> {
        let entry = self.entries().nth(index)?;
        let usable = entry.status != Status::Failed && !entry.selected;
        usable.then(|| self.go_to(index))
    }

    /// Moves to the next usable font in the list, or the previous one unless `forward`.
    pub fn step(&mut self, forward: bool) -> Change {
        let usable = |i: usize| !matches!(self.slots[i], Slot::Failed);
        let Some(i) = step_index(self.slots.len(), self.selected, forward, usable) else {
            return Change::OnlyOne(self.names[self.shown].clone());
        };
        self.go_to(i)
    }

    fn go_to(&mut self, i: usize) -> Change {
        self.selected = i;
        match &self.slots[i] {
            Slot::Ready(font) => {
                self.shown = i;
                Change::Switched(font.clone(), self.sizes[i])
            }
            _ => Change::Loading(self.names[i].clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font file that exists whatever is installed, as a list entry.
    fn font_file() -> String {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/font/LexendDeca-Regular.ttf"
        )
        .to_owned()
    }

    /// Waits for the lookup a step started to end.
    fn next_change(fonts: &mut DisplayFonts) -> Change {
        let start = std::time::Instant::now();
        loop {
            if let Some(change) = fonts.poll() {
                return change;
            }
            assert!(start.elapsed().as_secs() < 10, "no lookup has ended");
            std::thread::yield_now();
        }
    }

    fn sized(font: &str, lyrics: f32) -> FontEntry {
        FontEntry {
            font: font.to_owned(),
            sizes: TextSizes {
                lyrics,
                ..Default::default()
            },
        }
    }

    #[test]
    fn list_entries() {
        let home = Path::new("/home/u");
        let parse = |e| FontSpec::parse(e, Some(home));
        assert_eq!(parse("Figtree"), FontSpec::Bundled);
        assert_eq!(parse(" figtree "), FontSpec::Bundled);
        assert_eq!(parse("Inter"), FontSpec::Family("Inter".into()));
        assert_eq!(parse("DejaVu Sans"), FontSpec::Family("DejaVu Sans".into()));
        assert_eq!(
            parse("~/fonts/Poppins-Regular.ttf"),
            FontSpec::File("/home/u/fonts/Poppins-Regular.ttf".into())
        );
        assert_eq!(
            parse("/usr/share/fonts/X.OTF"),
            FontSpec::File("/usr/share/fonts/X.OTF".into())
        );
        assert_eq!(parse("Font.ttc"), FontSpec::File("Font.ttc".into()));
        assert_eq!(parse("./fonts/x"), FontSpec::File("./fonts/x".into()));
        assert_eq!(
            FontSpec::parse("~/a.ttf", None),
            FontSpec::File("~/a.ttf".into())
        );
    }

    #[test]
    fn display_names() {
        let name = |e| FontSpec::parse(e, None).display_name();
        assert_eq!(name("figtree"), "Figtree");
        assert_eq!(name("Inter"), "Inter");
        assert_eq!(name("/f/Poppins-Regular.ttf"), "Poppins");
        assert_eq!(name("/f/Lato_regular.otf"), "Lato");
        assert_eq!(name("/f/Regular.ttf"), "Regular");
        assert_eq!(name("/f/Mono.ttf"), "Mono");
    }

    #[test]
    fn bold_siblings() {
        let bold = |p: &str| bold_sibling(Path::new(p));
        assert_eq!(
            bold("/f/Poppins-Regular.ttf"),
            Some("/f/Poppins-Bold.ttf".into())
        );
        assert_eq!(bold("/f/lato_regular.otf"), Some("/f/lato_bold.otf".into()));
        // Only the file name changes, and only its last "Regular".
        assert_eq!(
            bold("/Regular/RegularSans-Regular.ttf"),
            Some("/Regular/RegularSans-Bold.ttf".into())
        );
        assert_eq!(bold("/f/Mono.ttf"), None);
    }

    #[test]
    fn fc_match_output() {
        let m = parse_fc_match("/usr/share/fonts/TTF/DejaVuSans-Bold.ttf\n0\nDejaVu Sans\n")
            .expect("match");
        assert_eq!(
            m.file,
            PathBuf::from("/usr/share/fonts/TTF/DejaVuSans-Bold.ttf")
        );
        assert_eq!(m.index, 0);
        assert!(m.is_family("dejavu sans"));
        assert!(!m.is_family("DejaVu"));

        // Several family names, escapes and a variable font's named instance.
        let m = parse_fc_match(
            "/f/Oktah.otf\n458752\nFONTSPRING DEMO \\- Oktah Neue,Oktah Neue,Big\\, Bold\n",
        )
        .expect("match");
        assert_eq!(
            m.families,
            ["FONTSPRING DEMO - Oktah Neue", "Oktah Neue", "Big, Bold"]
        );
        assert!(m.is_family("Oktah Neue"));
        assert!(m.is_family("big, bold"));
        assert_eq!(m.face_index(), 0);

        // fontconfig substitutes another family for one that is not installed.
        let m = parse_fc_match("/f/NotoSans-Regular.ttf\n0\nNoto Sans\n").expect("match");
        assert!(!m.is_family("Inter"));

        assert_eq!(parse_fc_match(""), None);
        assert_eq!(parse_fc_match("\n0\nX\n"), None);
        let bare = parse_fc_match("/f/x.ttf").expect("match");
        assert_eq!((bare.index, bare.families.len()), (0, 0));
    }

    #[test]
    fn fc_patterns() {
        assert_eq!(fc_pattern("Inter", "style=Bold"), "Inter:style=Bold");
        assert_eq!(
            fc_pattern(" Foo-Bar: Baz ", "weight=bold"),
            r"Foo\-Bar\: Baz:weight=bold"
        );
    }

    #[test]
    fn steps_wrap_both_ways_and_skip_unusable_entries() {
        let all = |_| true;
        assert_eq!(step_index(3, 0, true, all), Some(1));
        assert_eq!(step_index(3, 2, true, all), Some(0));
        assert_eq!(step_index(3, 0, false, all), Some(2));
        assert_eq!(step_index(3, 1, false, all), Some(0));
        assert_eq!(step_index(1, 0, true, all), None);
        assert_eq!(step_index(1, 0, false, all), None);
        let not_one = |i| i != 1;
        assert_eq!(step_index(3, 0, true, not_one), Some(2));
        assert_eq!(step_index(3, 2, false, not_one), Some(0));
        assert_eq!(step_index(2, 0, true, not_one), None);
    }

    #[test]
    fn cycling_through_bundled_and_unusable_fonts() {
        let entries = |names: &[&str]| {
            names
                .iter()
                .map(|s| FontEntry::plain(*s))
                .collect::<Vec<_>>()
        };
        let missing = "/nonexistent/Missing-Regular.ttf";
        let mut fonts = DisplayFonts::new(&entries(&["Figtree", missing]), 0, None, || {});
        assert_eq!(fonts.current().name(), "Figtree");
        // The missing file's lookup runs in the background; moving to it waits for it.
        assert!(matches!(fonts.step(true), Change::Loading(n) if n == "Missing"));
        let change = next_change(&mut fonts);
        assert!(matches!(change, Change::Failed(n) if n == "Missing"));
        assert_eq!(fonts.current().name(), "Figtree");
        assert!(matches!(fonts.step(false), Change::OnlyOne(n) if n == "Figtree"));

        // An unusable startup font falls back to Figtree, added to the list when missing.
        let fonts = DisplayFonts::new(&entries(&[missing]), 0, None, || {});
        assert_eq!(fonts.current().name(), "Figtree");
        assert_eq!(fonts.names, ["Figtree", "Missing"]);
    }

    /// The list as `name status`, with a star at the entry chosen last.
    fn listed(fonts: &DisplayFonts) -> Vec<String> {
        let line = |e: Entry<'_>| {
            let star = if e.selected { "*" } else { "" };
            format!("{} {:?}{star}", e.name, e.status)
        };
        fonts.entries().map(line).collect()
    }

    #[test]
    fn choosing_a_font_that_is_ready_loading_or_failed() {
        let (figtree, file) = (sized("Figtree", 0.8), sized(&font_file(), 0.6));
        let missing = sized("/nonexistent/Missing-Regular.ttf", 0.4);
        let list = [figtree.clone(), file.clone(), missing];
        let mut fonts = DisplayFonts::new(&list, 0, None, || {});
        // The lookups come in with `poll` alone.
        let loading = ["Figtree Ready*", "LexendDeca Loading", "Missing Loading"];
        assert_eq!(listed(&fonts), loading);
        assert!(matches!(fonts.select(1), Some(Change::Loading(n)) if n == "LexendDeca"));
        assert_eq!(fonts.current().name(), "Figtree");
        let chosen = ["Figtree Ready", "LexendDeca Loading*", "Missing Loading"];
        assert_eq!(listed(&fonts), chosen);
        // Again, it changes nothing.
        assert!(fonts.select(1).is_none());
        assert!(matches!(
            next_change(&mut fonts),
            Change::Switched(font, sizes) if font.name() == "LexendDeca" && sizes == file.sizes
        ));

        // One that is ready is there at once.
        assert!(matches!(
            fonts.select(0),
            Some(Change::Switched(font, sizes)) if font.name() == "Figtree" && sizes == figtree.sizes
        ));
        assert_eq!(fonts.current().name(), "Figtree");

        // The unusable one goes back to what is shown, and cannot be chosen from then on.
        if fonts.select(2).is_some() {
            assert!(matches!(next_change(&mut fonts), Change::Failed(n) if n == "Missing"));
        }
        let failed = ["Figtree Ready*", "LexendDeca Ready", "Missing Failed"];
        assert_eq!(listed(&fonts), failed);
        for index in [2, 3, 100] {
            assert!(fonts.select(index).is_none(), "{index}");
        }
        assert_eq!(listed(&fonts), failed);
        assert_eq!(fonts.current().name(), "Figtree");
    }

    #[test]
    fn sizes_follow_a_font_once_it_is_installed() {
        let figtree = sized("Figtree", 0.8);
        let file = sized(&font_file(), 0.6);
        let mut fonts = DisplayFonts::new(&[figtree.clone(), file.clone()], 0, None, || {});
        assert_eq!(fonts.sizes(), figtree.sizes);
        let mut look = TextLook {
            font: fonts.current(),
            sizes: fonts.sizes(),
            ..Default::default()
        };

        // While the font loads, the shown font keeps its sizes.
        let loading = fonts.step(true);
        assert!(matches!(loading, Change::Loading(_)));
        assert!(!look.follow(&loading));
        assert_eq!(look.sizes, figtree.sizes);
        assert_eq!(fonts.sizes(), figtree.sizes);

        // The sizes arrive with the font.
        let switched = next_change(&mut fonts);
        assert!(look.follow(&switched));
        assert_eq!(look.font.name(), "LexendDeca");
        assert_eq!(look.sizes, file.sizes);
        assert_eq!(fonts.sizes(), file.sizes);

        // A font that is ready switches at once, back and forth.
        let back = fonts.step(false);
        assert!(look.follow(&back));
        assert_eq!(look.font.name(), "Figtree");
        assert_eq!(look.sizes, figtree.sizes);
        let forward = fonts.step(true);
        assert!(look.follow(&forward));
        assert_eq!(look.sizes, file.sizes);
    }

    #[test]
    fn a_failed_switch_keeps_the_shown_font_and_sizes() {
        let figtree = sized("Figtree", 0.8);
        let missing = sized("/nonexistent/Missing-Regular.ttf", 0.4);
        let mut fonts = DisplayFonts::new(&[figtree.clone(), missing], 0, None, || {});
        let mut look = TextLook {
            font: fonts.current(),
            sizes: fonts.sizes(),
            ..Default::default()
        };
        assert!(!look.follow(&fonts.step(true)));
        let failed = next_change(&mut fonts);
        assert!(matches!(failed, Change::Failed(_)));
        assert!(!look.follow(&failed));
        assert_eq!(look.font.name(), "Figtree");
        assert_eq!(look.sizes, figtree.sizes);
        assert_eq!(fonts.sizes(), figtree.sizes);
    }

    #[test]
    fn a_step_with_no_other_font_changes_nothing() {
        let mut fonts = DisplayFonts::new(&[sized("Figtree", 0.8)], 0, None, || {});
        let mut look = TextLook {
            sizes: fonts.sizes(),
            ..Default::default()
        };
        let change = fonts.step(true);
        assert!(matches!(change, Change::OnlyOne(_)));
        assert!(!look.follow(&change));
        assert_eq!(look.sizes.lyrics, 0.8);
    }

    #[test]
    fn startup_picks_an_entrys_sizes() {
        let list = [sized("Figtree", 0.8), sized(&font_file(), 0.6)];
        let fonts = DisplayFonts::new(&list, 1, None, || {});
        assert_eq!(fonts.current().name(), "LexendDeca");
        assert_eq!(fonts.sizes().lyrics, 0.6);
    }

    #[test]
    fn a_startup_fallback_uses_figtrees_own_sizes() {
        let missing = sized("/nonexistent/Missing-Regular.ttf", 0.4);
        // With Figtree listed, its entry's sizes.
        let list = [sized("Figtree", 0.8), missing.clone()];
        let fonts = DisplayFonts::new(&list, 1, None, || {});
        assert_eq!(fonts.current().name(), "Figtree");
        assert_eq!(fonts.sizes().lyrics, 0.8);
        assert_eq!(fonts.names, ["Figtree", "Missing"]);

        // Added to the list, the default sizes, the failed entry keeping its own.
        let fonts = DisplayFonts::new(&[missing], 0, None, || {});
        assert_eq!(fonts.current().name(), "Figtree");
        assert_eq!(fonts.sizes(), TextSizes::default());
        assert_eq!(fonts.sizes[1].lyrics, 0.4);

        // An empty list stands for Figtree.
        let fonts = DisplayFonts::new(&[], 0, None, || {});
        assert_eq!(fonts.sizes(), TextSizes::default());
    }

    #[test]
    fn sfnt_check() {
        let figtree = include_bytes!("../../assets/font/Figtree-Regular.ttf");
        assert_eq!(check_sfnt(figtree, 0), Ok(()));
        assert!(check_sfnt(figtree, 1).is_err());
        assert!(check_sfnt(b"not a font at all", 0).is_err());
        assert!(check_sfnt(&figtree[..2000], 0).is_err());
        // A one-face collection wrapping the font at offset 16.
        let mut ttc = b"ttcf\0\x01\0\0\0\0\0\x01\0\0\0\x10".to_vec();
        let mut shifted = figtree.to_vec();
        // Table offsets are from the start of the collection.
        let tables = u16::from_be_bytes([shifted[4], shifted[5]]) as usize;
        for i in 0..tables {
            let at = 12 + 16 * i + 8;
            let offset = u32::from_be_bytes(shifted[at..at + 4].try_into().unwrap()) + 16;
            shifted[at..at + 4].copy_from_slice(&offset.to_be_bytes());
        }
        ttc.extend(shifted);
        assert_eq!(check_sfnt(&ttc, 0), Ok(()));
        assert!(check_sfnt(&ttc, 1).is_err());
    }

    #[test]
    fn every_role_installs_with_fallbacks() {
        let defs = definitions(&DisplayFont::bundled(), None);
        for (family, first) in [
            (FontFamily::Proportional, INTERFACE_REGULAR),
            (FontFamily::Name(INTERFACE_BOLD.into()), INTERFACE_BOLD),
            (FontFamily::Name(DISPLAY_REGULAR.into()), DISPLAY_REGULAR),
            (FontFamily::Name(DISPLAY_BOLD.into()), DISPLAY_BOLD),
            (FontFamily::Name(UP_NEXT_BOLD.into()), UP_NEXT_BOLD),
            (FontFamily::Name(BOOK.into()), BOOK),
            (FontFamily::Name(BOOK_ITALIC.into()), BOOK_ITALIC),
        ] {
            let chain = &defs.families[&family];
            assert_eq!(chain[0], first);
            let defaults = &FontDefinitions::default().families[&FontFamily::Proportional];
            assert!(
                chain.ends_with(defaults),
                "{family:?} keeps egui's fallbacks"
            );
        }
        let ctx = egui::Context::default();
        install(&ctx, &DisplayFont::bundled(), None);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let g = ui.painter().layout_no_wrap(
                "Aä😀".into(),
                super::super::display_bold(20.0),
                egui::Color32::WHITE,
            );
            assert!(g.size().x > 0.0);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn the_book_families_are_set_in_crimson_pro() {
        let ctx = egui::Context::default();
        install(&ctx, &DisplayFont::bundled(), None);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            // Every face has an ascent and a height of its own.
            let face = |c: char, family: &str| {
                let font = egui::FontId::new(200.0, FontFamily::Name(family.into()));
                let text = c.to_string();
                let galley = ui
                    .painter()
                    .layout_no_wrap(text, font, egui::Color32::WHITE);
                let glyph = galley.rows[0].glyphs[0];
                (glyph.font_face_ascent, glyph.font_face_height)
            };
            for family in [BOOK, BOOK_ITALIC] {
                let crimson = face('n', family);
                assert!((crimson.0 / 200.0 - 918.0 / 1024.0).abs() < 0.01);
                assert_ne!(crimson, face('n', DISPLAY_REGULAR));
                for c in ('!'..='~').chain("“”‘’–—…éßğŁÿ".chars()) {
                    assert_eq!(face(c, family), crimson, "{c:?} in {family}");
                }
                // An arrow is missing there, and comes from the display font.
                assert_eq!(face('→', family), face('→', DISPLAY_REGULAR));
            }
        });
        output.textures_delta.clear();
    }

    #[test]
    fn semibold_makes_the_book_italics_heavier() {
        let ctx = egui::Context::default();
        install(&ctx, &DisplayFont::bundled(), None);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let width = |text: &str, coords: VariationCoords| {
                let family = FontFamily::Name(BOOK_ITALIC.into());
                let format = egui::TextFormat {
                    coords,
                    ..egui::TextFormat::simple(
                        egui::FontId::new(40.0, family),
                        egui::Color32::WHITE,
                    )
                };
                let job = egui::text::LayoutJob::single_section(text.into(), format);
                ui.painter().layout_job(job).size().x
            };
            let weight = |weight: f32| VariationCoords::new([(b"wght", weight)]);
            let line = "Harbour bells are ringing";
            let regular = width(line, VariationCoords::default());
            // Letters get wider with the weight.
            assert_eq!(regular, width(line, weight(REGULAR_WEIGHT)));
            assert!(width(line, semibold()) > regular * 1.02);
            assert!(width(line, semibold()) < width(line, weight(BOLD_WEIGHT)));
            // Static faces, such as the display font behind it, have no weight to set.
            assert_eq!(
                width("→", semibold()),
                width("→", VariationCoords::default())
            );
        });
        output.textures_delta.clear();
    }

    #[test]
    fn the_up_next_family_follows_the_display_font_unless_it_has_its_own() {
        let display = resolve(&FontSpec::parse(&font_file(), None)).expect("font file");
        let own = DisplayFont::bundled();
        let data = |defs: &FontDefinitions, name: &str| Arc::clone(&defs.font_data[name]);

        let defs = definitions(&display, None);
        assert!(Arc::ptr_eq(&data(&defs, UP_NEXT_BOLD), &display.bold));

        let defs = definitions(&display, Some(&own));
        assert!(Arc::ptr_eq(&data(&defs, UP_NEXT_BOLD), &own.bold));
        assert!(Arc::ptr_eq(&data(&defs, DISPLAY_BOLD), &display.bold));
        assert!(Arc::ptr_eq(&data(&defs, DISPLAY_REGULAR), &display.regular));
        let chain = &defs.families[&FontFamily::Name(UP_NEXT_BOLD.into())];
        assert_eq!(chain[0], UP_NEXT_BOLD);
    }

    #[test]
    fn up_next_font_loading() {
        assert!(load_up_next(None, None).is_none());
        let font = load_up_next(Some("figtree"), None).expect("bundled");
        assert_eq!(font.name(), "Figtree");
        let font = load_up_next(Some(&font_file()), None).expect("font file");
        assert_eq!(font.name(), "LexendDeca");
        assert!(load_up_next(Some("/nonexistent/Missing-Regular.ttf"), None).is_none());
    }

    /// Resolves a family installed on this machine through fontconfig.
    #[test]
    #[ignore = "needs fontconfig and the DejaVu Sans font"]
    fn resolves_an_installed_family() {
        let font = resolve(&FontSpec::Family("DejaVu Sans".into())).expect("DejaVu Sans");
        assert_eq!(font.name(), "DejaVu Sans");
        assert!(!Arc::ptr_eq(&font.regular.font, &font.bold.font));
        let err = resolve(&FontSpec::Family("No Such Font Family 123".into())).unwrap_err();
        assert!(err.contains("no installed font family"), "{err}");
    }
}
