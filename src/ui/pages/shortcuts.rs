//! The Shortcuts page: every key and what it does, in groups.

use egui::{Align2, Key, Sense, Ui, Vec2};

use crate::ui::kit::{
    body_font, card, heading, paint_key_cap, paint_key_join, GAP_L, GAP_M, GAP_S, GAP_XL,
};
use crate::ui::panel_theme::PanelTheme;

/// Height of a shortcut's row.
const ROW: f32 = 30.0;
/// Width of the keys, and the room that the descriptions beside them need.
const KEYS: f32 = 124.0;
const DESCRIPTIONS: f32 = 198.0;
/// Room between two columns, that between the texts of two cards side by side.
const COLUMN_GAP: f32 = 3.0 * GAP_L;

/// What triggers a shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Key(Key),
    /// A key pressed with Shift held.
    Shift(Key),
    /// A click away from the controls.
    Click,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Playback,
    Display,
    Lyrics,
    Export,
    App,
}

impl Group {
    const ALL: [Self; 5] = [
        Self::Playback,
        Self::Display,
        Self::Lyrics,
        Self::Export,
        Self::App,
    ];
    /// How many groups are in the first of two columns, which makes the two about as tall.
    const FIRST_COLUMN: usize = 2;

    fn title(self) -> &'static str {
        match self {
            Self::Playback => "Playback",
            Self::Display => "Display",
            Self::Lyrics => "Lyrics",
            Self::Export => "Export",
            Self::App => "App",
        }
    }
}

pub struct Shortcut {
    /// Keys that do the same or opposite things. More than two are a run of keys, of which the
    /// first and the last are shown.
    pub inputs: &'static [Input],
    pub description: &'static str,
    pub group: Group,
}

const fn shortcut(inputs: &'static [Input], description: &'static str, group: Group) -> Shortcut {
    Shortcut {
        inputs,
        description,
        group,
    }
}

use Group::*;
use Input::{Click, Key as K, Shift};

/// Every shortcut, in the order the page lists them within each group.
pub const SHORTCUTS: &[Shortcut] = &[
    shortcut(&[K(Key::Space), Click], "Play / pause", Playback),
    shortcut(
        &[K(Key::ArrowLeft), K(Key::ArrowRight)],
        "Seek back / forward 5 s",
        Playback,
    ),
    shortcut(
        &[Shift(Key::Comma), Shift(Key::Period)],
        "Previous / next song",
        Playback,
    ),
    shortcut(&[K(Key::L), K(Key::H)], "Next / previous layout", Display),
    shortcut(&[K(Key::F), K(Key::F11)], "Fullscreen", Display),
    shortcut(&[K(Key::T)], "Date and clock", Display),
    shortcut(&[K(Key::B)], "Moving backdrop", Display),
    shortcut(&[K(Key::A)], "Artist background", Display),
    shortcut(&[K(Key::K)], "Album colours", Display),
    shortcut(
        &[K(Key::U), Shift(Key::U)],
        "Next / previous display font",
        Display,
    ),
    shortcut(&[K(Key::S)], "Skip buttons (Encore Classic)", Display),
    shortcut(&[K(Key::C)], "Mouse cursor", Display),
    shortcut(&[K(Key::Y)], "Lyrics on / off", Lyrics),
    shortcut(&[Shift(Key::Y)], "Lyrics manager", Lyrics),
    shortcut(&[K(Key::J)], "Lyrics alignment", Lyrics),
    shortcut(&[K(Key::O)], "Lyrics flow / writing", Lyrics),
    shortcut(&[K(Key::E)], "Export a clip", Export),
    shortcut(&[K(Key::OpenBracket)], "Mark clip in-point", Export),
    shortcut(&[K(Key::CloseBracket)], "Mark clip out-point", Export),
    shortcut(&[K(Key::Tab)], "Open / close this window", App),
    shortcut(
        &[
            K(Key::Num1),
            K(Key::Num2),
            K(Key::Num3),
            K(Key::Num4),
            K(Key::Num5),
            K(Key::Num6),
        ],
        "Switch pages in this window",
        App,
    ),
    shortcut(&[K(Key::Questionmark)], "Keyboard shortcuts", App),
    shortcut(&[K(Key::D)], "About", App),
    shortcut(&[K(Key::Escape)], "Close this window, or quit", App),
    shortcut(&[K(Key::Q)], "Quit", App),
];

/// What is drawn for the keys of a shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Cap(&'static str),
    /// What is between two key caps.
    Join(&'static str),
}

/// The key caps of an input: one, or one per key of a combination. Shift+, and Shift+. show as
/// the `<` and `>` they type.
fn caps(input: Input) -> Vec<Part> {
    match input {
        Shift(Key::Comma) => vec![Part::Cap("<")],
        Shift(Key::Period) => vec![Part::Cap(">")],
        Shift(key) => vec![Part::Cap("Shift"), Part::Join("+"), Part::Cap(label(key))],
        Click => vec![Part::Cap("Click")],
        K(key) => vec![Part::Cap(label(key))],
    }
}

/// The keys of a shortcut with these `inputs`: with a `/` between two, and a dash between the
/// ends of a run.
fn parts(inputs: &[Input]) -> Vec<Part> {
    let (ends, join) = match *inputs {
        [first, _, .., last] => (vec![first, last], "–"),
        _ => (inputs.to_vec(), "/"),
    };
    let caps: Vec<_> = ends.into_iter().map(caps).collect();
    caps.join(&Part::Join(join))
}

/// Text on a key's cap: letters in lower case, and egui's name for most other keys.
fn label(key: Key) -> &'static str {
    const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";
    match key {
        Key::Escape => "Esc",
        Key::ArrowLeft => "←",
        Key::ArrowRight => "→",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        Key::Questionmark => "?",
        key => match key.name().as_bytes() {
            [c @ b'A'..=b'Z'] => {
                let i = usize::from(c - b'A');
                &LETTERS[i..=i]
            }
            _ => key.name(),
        },
    }
}

/// Draws the page in the width that `ui` has, in two columns where they fit.
pub fn show(ui: &mut Ui, t: &PanelTheme) {
    card(ui, t, None, |ui| {
        let column = KEYS + GAP_M + DESCRIPTIONS;
        if ui.available_width() < t.px(2.0 * column + COLUMN_GAP) {
            groups(ui, t, &Group::ALL);
            return;
        }
        let (first, second) = Group::ALL.split_at(Group::FIRST_COLUMN);
        ui.spacing_mut().item_spacing.x = t.px(COLUMN_GAP);
        ui.columns_const(|[left, right]| {
            groups(left, t, first);
            groups(right, t, second);
        });
    });
}

/// Draws `groups` one below the other, each a heading and its shortcuts.
fn groups(ui: &mut Ui, t: &PanelTheme, groups: &[Group]) {
    ui.spacing_mut().item_spacing.y = 0.0;
    for (i, &group) in groups.iter().enumerate() {
        if i > 0 {
            ui.add_space(t.px(GAP_XL));
        }
        heading(ui, t, group.title());
        ui.add_space(t.px(GAP_S));
        for shortcut in SHORTCUTS.iter().filter(|s| s.group == group) {
            row(ui, t, shortcut);
        }
    }
}

fn row(ui: &mut Ui, t: &PanelTheme, shortcut: &Shortcut) {
    let size = Vec2::new(ui.available_width(), t.px(ROW));
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    let mut at = rect.left_center();
    for part in parts(shortcut.inputs) {
        at.x += match part {
            Part::Cap(text) => paint_key_cap(painter, t, text, at),
            Part::Join(text) => paint_key_join(painter, t, text, at),
        };
    }
    at.x = rect.left() + t.px(KEYS + GAP_M);
    let font = body_font(t);
    let text = shortcut.description;
    painter.text(at, Align2::LEFT_CENTER, text, font, t.text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_key_is_listed_once() {
        let mut keys: Vec<(Key, bool)> = SHORTCUTS
            .iter()
            .flat_map(|sc| sc.inputs)
            .filter_map(|&input| match input {
                K(key) => Some((key, false)),
                Shift(key) => Some((key, true)),
                Click => None,
            })
            .collect();
        let total = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), total);
    }

    #[test]
    fn every_group_has_shortcuts() {
        for group in Group::ALL {
            assert!(SHORTCUTS.iter().any(|sc| sc.group == group), "{group:?}");
        }
    }

    #[test]
    fn key_cap_labels() {
        assert_eq!(label(Key::L), "l");
        assert_eq!(label(Key::F11), "F11");
        assert_eq!(label(Key::Questionmark), "?");
        assert_eq!(label(Key::Escape), "Esc");
        assert_eq!(caps(Click), [Part::Cap("Click")]);
        assert_eq!(caps(K(Key::Y)), [Part::Cap("y")]);
        assert_eq!(caps(Shift(Key::Comma)), [Part::Cap("<")]);
    }

    #[test]
    fn keys_are_joined_by_what_they_have_to_do_with_each_other() {
        use Part::{Cap, Join};
        assert_eq!(parts(&[K(Key::Y)]), [Cap("y")]);
        assert_eq!(
            parts(&[K(Key::U), Shift(Key::U)]),
            [Cap("u"), Join("/"), Cap("Shift"), Join("+"), Cap("u")]
        );
        assert_eq!(
            parts(&[K(Key::Num3), K(Key::Num4), K(Key::Num5)]),
            [Cap("3"), Join("–"), Cap("5")]
        );
    }

    #[test]
    fn more_than_two_keys_are_a_run() {
        let place = |input: &Input| match input {
            K(key) => Key::ALL.iter().position(|k| k == key),
            _ => None,
        };
        for shortcut in SHORTCUTS.iter().filter(|s| s.inputs.len() > 2) {
            for pair in shortcut.inputs.windows(2) {
                let before = place(&pair[0]).expect("a key");
                assert_eq!(place(&pair[1]), Some(before + 1), "{pair:?}");
            }
        }
    }
}
