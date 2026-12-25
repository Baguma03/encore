//! The keyboard that the Shortcuts page draws: which keys are where, and what each one does, from
//! [`SHORTCUTS`].

use egui::{Key, Pos2, Rect, Vec2};

use super::{caps, Input, Part, Shortcut, SHORTCUTS};
use crate::ui::kit::KeyForm;
use crate::ui::panel_theme::PanelTheme;

/// Keys of the same width side by side, by their names and with a space between two, and that
/// width in units.
type Run = (&'static str, f32);

/// The rows of keys. Each is [`UNITS`] wide.
const ROWS: [&[Run]; 6] = [
    &[
        ("Esc", 1.5),
        ("F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 F11 F12", 1.0),
        ("Delete", 1.5),
    ],
    &[("` 1 2 3 4 5 6 7 8 9 0 - =", 1.0), ("Backspace", 2.0)],
    &[("Tab", 1.5), ("Q W E R T Y U I O P [ ]", 1.0), ("\\", 1.5)],
    &[
        ("Caps", 1.75),
        ("A S D F G H J K L ; '", 1.0),
        ("Enter", 2.25),
    ],
    &[
        ("Shift", 2.25),
        ("Z X C V B N M , . /", 1.0),
        ("Shift", 2.75),
    ],
    &[("Ctrl Alt", 1.5), ("Space", 9.0), ("Left Right", 1.5)],
];
/// Width of a row in units: that of a key with a letter.
const UNITS: f32 = 15.0;
/// Room between two keys.
const GAP: f32 = 7.0;
/// Height of the keys relative to a unit, the most of keys with words and of keys without, and the
/// height of the keys of the first row relative to that of the others.
const TALL: f32 = 1.16;
const FLAT: f32 = 1.1;
const LOW: f32 = 0.62;
/// The least height of keys with words and of keys without, and the least width of a unit.
const LEAST_TALL: f32 = 56.0;
const LEAST_FLAT: f32 = 34.0;
const LEAST_UNIT: f32 = 36.0;

/// What a key does.
#[derive(Clone, Copy)]
pub struct Does {
    pub shortcut: &'static Shortcut,
    /// Its place among the uses of `shortcut`.
    pub index: usize,
    /// What it does with Shift held, where that is something else.
    pub second: Option<&'static str>,
}

/// A key and where it is.
#[derive(Clone, Copy)]
pub struct PlacedKey {
    pub rect: Rect,
    /// What the key reports as, or `None` for one that takes part in no shortcut, such as Ctrl.
    pub key: Option<Key>,
    pub name: &'static str,
    pub does: Option<Does>,
    pub form: KeyForm,
}

/// Whether the key that reports as `key` is the one to press for `input`.
fn is_for(key: Key, input: Input) -> bool {
    match input {
        // It is typed with the slash's key.
        Input::Key(Key::Questionmark) => key == Key::Slash,
        Input::Key(wanted) | Input::Shift(wanted) => key == wanted,
        Input::Click => false,
    }
}

/// What the key that reports as `key` does, and what its cap reads for that.
fn does(key: Key) -> Option<(Does, &'static str)> {
    let mut uses = SHORTCUTS.iter().flat_map(|shortcut| {
        let uses = shortcut.keys().enumerate();
        uses.map(move |(index, (input, does))| (shortcut, index, input, does))
    });
    let here = |input: Input| is_for(key, input);
    let mut own = uses.clone();
    let (shortcut, index, input, _) =
        own.find(|(_, _, input, does)| does.cap.is_some() && here(*input))?;
    let second = uses.find(|(_, _, input, does)| does.cap.is_none() && here(*input));
    let name = match caps(input)[..] {
        [Part::Cap(name)] => name,
        _ => key.symbol_or_name(),
    };
    let does = Does {
        shortcut,
        index,
        second: second.map(|(_, _, _, does)| does.does),
    };
    Some((does, name))
}

/// How large the keys are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keyboard {
    unit: f32,
    /// Height of the keys, and of those of the first row.
    tall: f32,
    low: f32,
    gap: f32,
    words: bool,
}

impl Keyboard {
    /// The largest keyboard in `room`, whose keys have words, which take `word` of width, or not.
    /// `None` when they do not fit.
    pub fn new(t: &PanelTheme, room: Vec2, word: Option<f32>) -> Option<Self> {
        let gap = t.px(GAP).round();
        // Whole units, so that all keys are equally wide.
        let unit = ((room.x + gap) / UNITS).floor();
        let rows = ROWS.len() as f32;
        let (most, least) = match word {
            Some(_) => (TALL, LEAST_TALL),
            None => (FLAT, LEAST_FLAT),
        };
        let fits = (room.y - (rows - 1.0) * gap) / (rows - 1.0 + LOW);
        let tall = (most * unit).min(fits).floor();
        let narrowest = word.map_or(t.px(LEAST_UNIT), |word| word + gap);
        (unit >= narrowest && tall >= t.px(least)).then_some(Self {
            unit,
            tall,
            low: (LOW * tall).floor(),
            gap,
            words: word.is_some(),
        })
    }

    pub fn size(&self) -> Vec2 {
        let below = (ROWS.len() - 1) as f32;
        let height = self.low + below * (self.tall + self.gap);
        Vec2::new(UNITS * self.unit - self.gap, height)
    }

    /// Every key, with the keyboard's corner on `corner`.
    pub fn keys(&self, corner: Pos2) -> Vec<PlacedKey> {
        let mut keys = vec![];
        let mut top = corner.y;
        for (row, runs) in ROWS.iter().enumerate() {
            let height = if row == 0 { self.low } else { self.tall };
            let form = match (row, self.words) {
                (0, _) => KeyForm::Low,
                (_, true) => KeyForm::Word,
                (_, false) => KeyForm::Icon,
            };
            let mut at = 0.0;
            for (names, width) in *runs {
                for name in names.split(' ') {
                    let from = corner.x + (at * self.unit).round();
                    at += width;
                    let to = corner.x + (at * self.unit).round() - self.gap;
                    let key = Key::from_name(name);
                    let used = key.and_then(does);
                    keys.push(PlacedKey {
                        rect: Rect::from_x_y_ranges(from..=to, top..=top + height),
                        key,
                        name: used.map_or(name, |(_, name)| name),
                        does: used.map(|(does, _)| does),
                        form,
                    });
                }
            }
            top += height + self.gap;
        }
        keys
    }

    /// Room between two keys.
    pub fn gap(&self) -> f32 {
        self.gap
    }
}

#[cfg(test)]
mod tests {
    use super::super::Input::{Key as K, Shift};
    use super::*;

    const ROOM: Vec2 = Vec2::new(980.0, 600.0);

    fn keyboard() -> Vec<PlacedKey> {
        let keyboard = Keyboard::new(&PanelTheme::default(), ROOM, Some(50.0));
        keyboard.expect("a keyboard").keys(Pos2::new(10.0, 20.0))
    }

    #[test]
    fn every_shortcut_has_its_key_and_no_other_key_has_a_use() {
        let keys = keyboard();
        let used: Vec<&PlacedKey> = keys.iter().filter(|key| key.does.is_some()).collect();
        let mut caps = 0;
        for shortcut in SHORTCUTS {
            for (input, does) in shortcut.keys() {
                let here = |k: &&&PlacedKey| k.key.is_some_and(|key| is_for(key, input));
                let on: Vec<_> = used.iter().filter(here).collect();
                assert_eq!(on.len(), 1, "{input:?} is on the keyboard once");
                let on = on[0].does.expect("a use");
                if does.cap.is_some() {
                    caps += 1;
                    assert_eq!(on.shortcut.description, shortcut.description);
                } else {
                    assert_eq!(on.second, Some(does.does), "{input:?}");
                }
            }
        }
        assert_eq!(used.len(), caps);
    }

    #[test]
    fn keys_have_the_names_that_are_on_them() {
        let keys = keyboard();
        let name = |wanted| {
            let mut keys = keys.iter();
            keys.find(|k| k.key == Some(wanted)).expect("a key").name
        };
        assert_eq!(name(Key::Comma), "<");
        assert_eq!(name(Key::Slash), "?");
        assert_eq!(name(Key::OpenBracket), "[");
        assert_eq!(name(Key::ArrowLeft), "←");
        assert_eq!(name(Key::U), "U");
        assert_eq!(name(Key::Semicolon), ";");
        // Those that egui does not know take part in no shortcut.
        let others = keys.iter().filter(|k| k.key.is_none()).map(|k| k.name);
        let others: Vec<_> = others.collect();
        assert_eq!(others, ["Caps", "Shift", "Shift", "Ctrl", "Alt"]);
    }

    #[test]
    fn a_question_mark_is_on_the_key_of_the_slash() {
        assert!(is_for(Key::Slash, K(Key::Questionmark)));
        assert!(!is_for(Key::Questionmark, K(Key::Questionmark)));
        assert!(is_for(Key::U, Shift(Key::U)));
        assert!(!is_for(Key::Space, Input::Click));
    }

    #[test]
    fn rows_are_equally_wide_and_keys_as_far_apart() {
        for width in 590..1200 {
            let room = Vec2::new(width as f32, 600.0);
            let keyboard = Keyboard::new(&PanelTheme::default(), room, None).expect("a keyboard");
            let size = keyboard.size();
            assert!(size.x <= room.x && size.y <= room.y, "{width} {size}");
            // It takes what there is, short of a point for each unit.
            assert!(size.x > room.x - UNITS, "{width} {size}");
            let corner = Pos2::new(3.0, 5.0);
            let whole = Rect::from_min_size(corner, size);
            let keys = keyboard.keys(corner);
            let mut rows: Vec<Vec<Rect>> = vec![];
            for key in &keys {
                match rows.last_mut().filter(|row| row[0].top() == key.rect.top()) {
                    Some(row) => row.push(key.rect),
                    None => rows.push(vec![key.rect]),
                }
            }
            assert_eq!(rows.len(), ROWS.len());
            for row in &rows {
                let ends = (row[0].left(), row[row.len() - 1].right());
                assert_eq!(ends, (whole.left(), whole.right()), "{width}");
                for pair in row.windows(2) {
                    assert_eq!(pair[1].left() - pair[0].right(), GAP, "{width}");
                }
            }
            for pair in rows.windows(2) {
                assert_eq!(pair[1][0].top() - pair[0][0].bottom(), GAP, "{width}");
            }
            assert_eq!(rows[5][0].bottom(), whole.bottom());
            // The space bar is in the middle.
            let space = keys.iter().find(|key| key.key == Some(Key::Space));
            let middle = space.expect("Space").rect.center().x;
            assert!((middle - whole.center().x).abs() <= 1.0, "{width}");
        }
    }

    #[test]
    fn there_is_no_keyboard_where_its_keys_are_too_small() {
        let t = PanelTheme::default();
        let fits = |x, y, word| Keyboard::new(&t, Vec2::new(x, y), word).is_some();
        assert!(fits(15.0 * 57.0 - 7.0, 600.0, Some(50.0)));
        assert!(!fits(15.0 * 57.0 - 8.0, 600.0, Some(50.0)));
        assert!(fits(980.0, 35.0 + 5.62 * 56.0 + 1.0, Some(50.0)));
        assert!(!fits(980.0, 35.0 + 5.62 * 56.0 - 1.0, Some(50.0)));
        assert!(fits(15.0 * 36.0 - 7.0, 300.0, None));
        assert!(!fits(15.0 * 36.0 - 8.0, 300.0, None));
        assert!(!fits(980.0, 200.0, None));
    }
}
