//! The Shortcuts page: a keyboard whose keys show what they do, the groups that light them up, and
//! where that has no room every key in a list.

mod keyboard;

use egui::{Align2, Color32, Context, Id, Key, Pos2, Rect, Sense, Ui, Vec2};

use crate::ui::kit::{
    body_font, heading, key_cap_width, key_join_width, key_word_width, paint_key, paint_key_cap,
    paint_key_join, pill, pill_width, DrawnKey, Icon, KeyLook, EASE, GAP_L, GAP_M, GAP_S, GAP_XL,
    PILL_HEIGHT,
};
use crate::ui::panel_theme::PanelTheme;
use keyboard::{Keyboard, PlacedKey};

/// The least and the most height of a shortcut's row in the list, and the height where it scrolls.
const ROWS: [f32; 2] = [23.0, 30.0];
const SCROLLED_ROW: f32 = 28.0;
/// Height of a group's heading.
const HEADING: f32 = 28.0;
/// Room between two columns of the list.
const COLUMN_GAP: f32 = 2.0 * GAP_XL;
/// Height of the line below the groups.
const LINE: f32 = 18.0;
/// Opacity of a row that is faded behind others.
const FADED: f32 = 0.4;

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
    pub const ALL: [Self; 5] = [
        Self::Playback,
        Self::Display,
        Self::Lyrics,
        Self::Export,
        Self::App,
    ];
    /// How many groups are in the first of two columns, which makes the two about as tall.
    const FIRST_COLUMN: usize = 2;

    pub fn title(self) -> &'static str {
        match self {
            Self::Playback => "Playback",
            Self::Display => "Display",
            Self::Lyrics => "Lyrics",
            Self::Export => "Export",
            Self::App => "App",
        }
    }

    /// What there is to know about a group without a use of Shift.
    fn note(self) -> &'static str {
        match self {
            Self::Playback => "A click on the display plays or pauses the song as well",
            Self::Export => "Mark the start and the end while the song plays, then export the clip",
            Self::App => "The numbers switch pages while this window is open",
            Self::Display | Self::Lyrics => "",
        }
    }
}

/// What a key does.
#[derive(Clone, Copy, Debug)]
pub struct Use {
    /// The icon and the word on the key, or `None` for what a key does with Shift besides that.
    cap: Option<(Icon, &'static str)>,
    /// The end of a sentence that starts with the key's name.
    does: &'static str,
}

const fn on(icon: Icon, word: &'static str, does: &'static str) -> Use {
    Use {
        cap: Some((icon, word)),
        does,
    }
}

const fn second(does: &'static str) -> Use {
    Use { cap: None, does }
}

pub struct Shortcut {
    /// Keys that do the same or opposite things. More than two are a run of keys, of which the
    /// first and the last are shown in the list.
    pub inputs: &'static [Input],
    /// What each of these keys does.
    uses: &'static [Use],
    pub description: &'static str,
    pub group: Group,
}

impl Shortcut {
    /// The keys of the shortcut, each with what it does.
    fn keys(&self) -> impl Iterator<Item = (Input, &'static Use)> + Clone {
        let keys = self.inputs.iter().filter(|input| **input != Click);
        keys.copied().zip(self.uses)
    }
}

const fn shortcut(
    inputs: &'static [Input],
    uses: &'static [Use],
    description: &'static str,
    group: Group,
) -> Shortcut {
    Shortcut {
        inputs,
        uses,
        description,
        group,
    }
}

use Group::*;
use Input::{Click, Key as K, Shift};

/// Every shortcut, in the order the page lists them within each group.
pub const SHORTCUTS: &[Shortcut] = &[
    shortcut(
        &[K(Key::Space), Click],
        &[on(Icon::Play, "Play or pause", "plays or pauses the song")],
        "Play / pause",
        Playback,
    ),
    shortcut(
        &[K(Key::ArrowLeft), K(Key::ArrowRight)],
        &[
            on(
                Icon::SeekBack,
                "−5 s",
                "goes back 5 seconds, or 3 while lyrics are synced",
            ),
            on(
                Icon::SeekForward,
                "+5 s",
                "goes forward 5 seconds, or 3 while lyrics are synced",
            ),
        ],
        "Seek back / forward 5 s",
        Playback,
    ),
    shortcut(
        &[Shift(Key::Comma), Shift(Key::Period)],
        &[
            on(Icon::Previous, "Previous", "goes to the previous song"),
            on(Icon::Next, "Next", "goes to the next song"),
        ],
        "Previous / next song",
        Playback,
    ),
    shortcut(
        &[K(Key::L), K(Key::H)],
        &[
            on(Icon::NextLayout, "Layout", "shows the next layout"),
            on(Icon::PreviousLayout, "Layout", "shows the previous layout"),
        ],
        "Next / previous layout",
        Display,
    ),
    shortcut(
        &[K(Key::F), K(Key::F11)],
        &[
            on(Icon::Fullscreen, "Full", "turns fullscreen on or off"),
            on(Icon::Fullscreen, "Full", "turns fullscreen on or off"),
        ],
        "Fullscreen",
        Display,
    ),
    shortcut(
        &[K(Key::T)],
        &[on(
            Icon::Clock,
            "Clock",
            "shows or hides the date and clock",
        )],
        "Date and clock",
        Display,
    ),
    shortcut(
        &[K(Key::B)],
        &[on(
            Icon::Motion,
            "Motion",
            "turns the moving backdrop on or off",
        )],
        "Moving backdrop",
        Display,
    ),
    shortcut(
        &[K(Key::A)],
        &[on(
            Icon::ArtistBackground,
            "Artist",
            "turns the artist background on or off",
        )],
        "Artist background",
        Display,
    ),
    shortcut(
        &[K(Key::K)],
        &[on(
            Icon::AlbumColours,
            "Colours",
            "turns the album colours on or off",
        )],
        "Album colours",
        Display,
    ),
    shortcut(
        &[K(Key::U), Shift(Key::U)],
        &[
            on(Icon::Font, "Font", "shows the next display font"),
            second("goes back one font"),
        ],
        "Display font",
        Display,
    ),
    shortcut(
        &[K(Key::S)],
        &[on(
            Icon::SkipButtons,
            "Skip",
            "shows or hides the skip buttons of Encore Classic",
        )],
        "Skip buttons (Encore Classic)",
        Display,
    ),
    shortcut(
        &[K(Key::C)],
        &[on(
            Icon::Cursor,
            "Cursor",
            "shows or hides the mouse cursor",
        )],
        "Mouse cursor",
        Display,
    ),
    shortcut(
        &[K(Key::Y)],
        &[on(Icon::Singing, "Lyrics", "turns the lyrics on or off")],
        "Lyrics on / off",
        Lyrics,
    ),
    shortcut(
        &[Shift(Key::Y)],
        &[second("opens the Lyrics page")],
        "Lyrics page",
        Lyrics,
    ),
    shortcut(
        &[K(Key::P)],
        &[on(
            Icon::Play,
            "Pause",
            "plays or pauses the song on the Lyrics page",
        )],
        "Play / pause on the Lyrics page",
        Lyrics,
    ),
    shortcut(
        &[K(Key::J)],
        &[on(
            Icon::Alignment,
            "Align",
            "changes the alignment of the lyrics",
        )],
        "Lyrics alignment",
        Lyrics,
    ),
    shortcut(
        &[K(Key::O)],
        &[on(
            Icon::Flow,
            "Flow",
            "changes the flow of the lyrics, or how they are written",
        )],
        "Lyrics flow / writing",
        Lyrics,
    ),
    shortcut(
        &[K(Key::E)],
        &[on(Icon::Export, "Export", "opens the Export page")],
        "Export a clip",
        Export,
    ),
    shortcut(
        &[K(Key::OpenBracket)],
        &[on(Icon::MarkStart, "Start", "marks the start of a clip")],
        "Mark clip in-point",
        Export,
    ),
    shortcut(
        &[K(Key::CloseBracket)],
        &[on(Icon::MarkEnd, "End", "marks the end of a clip")],
        "Mark clip out-point",
        Export,
    ),
    shortcut(
        &[K(Key::Tab)],
        &[on(Icon::Window, "Window", "opens or closes this window")],
        "Open / close this window",
        App,
    ),
    shortcut(
        &[
            K(Key::Num1),
            K(Key::Num2),
            K(Key::Num3),
            K(Key::Num4),
            K(Key::Num5),
            K(Key::Num6),
        ],
        &[
            on(Icon::Home, "Home", "switches to the Home page"),
            on(Icon::Display, "Display", "switches to the Display page"),
            on(Icon::Lyrics, "Lyrics", "switches to the Lyrics page"),
            on(Icon::Export, "Export", "switches to the Export page"),
            on(Icon::Shortcuts, "Keys", "switches to the Shortcuts page"),
            on(Icon::About, "About", "switches to the About page"),
        ],
        "Switch pages",
        App,
    ),
    shortcut(
        &[K(Key::Questionmark)],
        &[on(Icon::Shortcuts, "Keys", "opens or closes this page")],
        "Keyboard shortcuts",
        App,
    ),
    shortcut(
        &[K(Key::D)],
        &[on(Icon::About, "About", "opens or closes the About page")],
        "About",
        App,
    ),
    shortcut(
        &[K(Key::Escape)],
        &[on(
            Icon::Cross,
            "Close",
            "closes this window, or quits Encore while it is closed",
        )],
        "Close this window, or quit",
        App,
    ),
    shortcut(
        &[K(Key::Q)],
        &[on(Icon::Quit, "Quit", "quits Encore")],
        "Quit",
        App,
    ),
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

/// Text on a key's cap.
fn label(key: Key) -> &'static str {
    match key {
        Key::Escape => "Esc",
        Key::ArrowLeft => "←",
        Key::ArrowRight => "→",
        key => key.symbol_or_name(),
    }
}

/// What `key` does, with Shift too.
fn sentence(key: &PlacedKey) -> Option<String> {
    let does = key.does?;
    let name = key.name;
    let first = does.shortcut.uses[does.index].does;
    Some(match does.second {
        Some(second) => format!("{name} {first}, with Shift it {second}"),
        None => format!("{name} {first}"),
    })
}

/// What the line says while no key is under the pointer: what keys do with Shift, of `group` alone
/// or of all.
fn note(group: Option<Group>) -> String {
    let ours = SHORTCUTS
        .iter()
        .filter(|shortcut| group.is_none_or(|group| shortcut.group == group));
    let keys = ours.flat_map(Shortcut::keys);
    let seconds = keys.filter_map(|(input, does)| match input {
        Shift(key) if does.cap.is_none() => Some(format!("{} {}", label(key), does.does)),
        _ => None,
    });
    let seconds: Vec<String> = seconds.collect();
    match (&seconds[..], group) {
        ([], Some(group)) => group.note().to_owned(),
        _ => format!("With Shift: {}", seconds.join(", ")),
    }
}

/// What the page has room for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Plan {
    /// Keys with words, and what one of them does in a line.
    Keys(Keyboard),
    /// Keys with icons alone, and the list in two columns with rows of this height.
    Both(Keyboard, f32),
    /// The list in so many columns.
    List(usize),
}

/// Room above the groups, and between them and what is below them.
fn gaps(t: &PanelTheme) -> [f32; 2] {
    [t.px(GAP_XL), t.px(GAP_L)]
}

impl Plan {
    /// The plan for a page with this `room`, where the widest word on a key takes `word` and the
    /// widest row of the list `row`.
    fn new(t: &PanelTheme, room: Vec2, word: f32, row: f32) -> Self {
        let groups = gaps(t).iter().sum::<f32>() + t.px(PILL_HEIGHT);
        let above = |below: f32| Vec2::new(room.x, room.y - groups - below);
        if let Some(keys) = Keyboard::new(t, above(t.px(LINE)), Some(word)) {
            return Self::Keys(keys);
        }
        let columns = if 2.0 * row + t.px(COLUMN_GAP) <= room.x {
            2
        } else {
            1
        };
        let [least, most] = ROWS.map(|row| t.px(row));
        let rows = SHORTCUTS.len().div_ceil(2) as f32;
        let keys = Keyboard::new(t, above(rows * least), None).filter(|_| columns == 2);
        match keys {
            Some(keys) => {
                let rest = above(keys.size().y).y / rows;
                Self::Both(keys, rest.floor().clamp(least, most))
            }
            None => Self::List(columns),
        }
    }
}

/// The names of the keys that `group` lights up.
#[cfg(test)]
pub fn names(group: Group) -> Vec<&'static str> {
    let ours = SHORTCUTS.iter().filter(|shortcut| shortcut.group == group);
    let keys = ours.flat_map(Shortcut::keys);
    let keys = keys.filter(|(_, does)| does.cap.is_some());
    let mut names: Vec<_> = keys
        .map(|(input, _)| match caps(input)[..] {
            [Part::Cap(name)] => name,
            _ => panic!("{input:?} is more than one key"),
        })
        .collect();
    names.sort_unstable();
    names
}

fn id() -> Id {
    Id::unique("shortcuts-group")
}

/// Lets go of the group that is chosen.
pub fn forget(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<Group>(id()));
}

/// Draws the page in the middle of the width that `ui` has and of `height`.
pub fn show(ui: &mut Ui, t: &PanelTheme, height: f32) {
    let room = Vec2::new(ui.available_width(), height);
    let painter = ui.painter();
    let uses = SHORTCUTS.iter().flat_map(|shortcut| shortcut.uses);
    // The space bar has room for more.
    let words = uses.filter_map(|does| does.cap.filter(|(icon, _)| *icon != Icon::Play));
    let word = words.map(|(_, word)| key_word_width(painter, t, word));
    let word = word.fold(0.0, f32::max);
    let row = SHORTCUTS.iter().map(|shortcut| row_width(ui, t, shortcut));
    let row = row.fold(0.0, f32::max);
    match Plan::new(t, room, word, row) {
        Plan::Keys(keys) => keyboard(ui, t, room, keys, None),
        Plan::Both(keys, row) => keyboard(ui, t, room, keys, Some(row)),
        Plan::List(columns) => list(ui, t, room, columns),
    }
}

/// Draws the keyboard, the groups below it, and below those the list with rows `row` high, or
/// without one a line.
fn keyboard(ui: &mut Ui, t: &PanelTheme, room: Vec2, keyboard: Keyboard, row: Option<f32>) {
    let [above, below] = gaps(t);
    let size = keyboard.size();
    let rows = SHORTCUTS.len().div_ceil(2);
    let end = row.map_or(t.px(LINE), |row| row * rows as f32);
    let height = size.y + above + t.px(PILL_HEIGHT) + below + end;
    let (rect, _) = ui.allocate_exact_size(room.max(Vec2::new(0.0, height)), Sense::hover());
    let corner = Pos2::new(
        (rect.center().x - size.x / 2.0).round(),
        (rect.center().y - height / 2.0).round(),
    );
    let whole = Rect::from_min_size(corner, Vec2::new(size.x, height));

    let top = corner.y + size.y + above;
    let groups = pills(ui, t, Pos2::new(whole.center().x, top));
    let id = ui.scope_id().with("keys");
    let keys = keyboard.keys(corner);
    let ctx = ui.ctx().clone();
    let mut under = None;
    for (i, key) in keys.iter().enumerate() {
        // Up to the next key, so that nothing goes out between two.
        let place = key.rect.expand(keyboard.gap() / 2.0);
        if ui.interact(place, id.with(i), Sense::hover()).hovered() {
            under = Some(key);
        }
    }
    let under = under.filter(|key| key.does.is_some());
    let ease = |id: Id, what: &str, on| ctx.animate_bool_with_time(id.with(what), on, EASE);
    for (i, key) in keys.iter().enumerate() {
        let does = key
            .does
            .map(|does| (does.shortcut, does.shortcut.uses[does.index].cap));
        let down = does.is_some() && key.key.is_some_and(|key| ui.input(|i| i.key_down(key)));
        let grouped = does.is_some_and(|(shortcut, _)| groups == Some(shortcut.group));
        let hovered = does.is_some() && under.is_some_and(|under| under.rect == key.rect);
        let lit = grouped || hovered || down;
        let id = id.with(i);
        let look = KeyLook {
            lit: ease(id, "lit", lit),
            faded: ease(id, "faded", groups.is_some() && !lit),
            pressed: ease(id, "down", down),
        };
        let drawn = DrawnKey {
            name: key.name,
            does: does.and_then(|(_, cap)| cap),
            form: key.form,
        };
        paint_key(ui.painter(), t, key.rect, &drawn, look);
    }

    let foot = whole.with_min_y(whole.bottom() - end);
    let Some(height) = row else {
        let text = under.and_then(sentence).unwrap_or_else(|| note(groups));
        let middle = foot.center();
        let font = body_font(t);
        ui.painter()
            .text(middle, Align2::CENTER_CENTER, text, font, t.body);
        return;
    };
    let width = ((foot.width() - t.px(COLUMN_GAP)) / 2.0).floor();
    for (i, shortcut) in SHORTCUTS.iter().enumerate() {
        let left = if i < rows {
            foot.left()
        } else {
            foot.right() - width
        };
        let at = Pos2::new(left, foot.top() + (i % rows) as f32 * height);
        let place = Rect::from_min_size(at, Vec2::new(width, height));
        let hovered = under.and_then(|key| key.does);
        let hovered = hovered.is_some_and(|does| std::ptr::eq(does.shortcut, shortcut));
        let lit = groups == Some(shortcut.group) || hovered;
        let id = id.with(("row", i));
        let faded = ease(id, "faded", groups.is_some() && !lit);
        paint_row(ui, t, place, shortcut, ease(id, "lit", lit), faded);
    }
}

/// Draws the groups side by side, with the middle of their top at `top`, and returns the one whose
/// keys are to light up: that under the pointer, or else the one that a click has chosen.
fn pills(ui: &Ui, t: &PanelTheme, top: Pos2) -> Option<Group> {
    let chosen = ui.data(|d| d.get_temp::<Group>(id()));
    let widths = Group::ALL.map(|group| pill_width(ui.painter(), t, group.title()));
    let gap = t.px(GAP_S);
    let all = widths.iter().sum::<f32>() + gap * (widths.len() - 1) as f32;
    let mut left = (top.x - all / 2.0).round();
    let mut hovered = None;
    for (group, width) in Group::ALL.into_iter().zip(widths) {
        let size = Vec2::new(width, t.px(PILL_HEIGHT));
        let place = Rect::from_min_size(Pos2::new(left, top.y), size);
        left += width + gap;
        let on = chosen == Some(group);
        let response = pill(ui, t, place, id().with(group.title()), group.title(), on);
        if response.hovered() {
            hovered = Some(group);
        }
        if response.clicked() {
            if on {
                forget(ui.ctx());
            } else {
                ui.data_mut(|d| d.insert_temp(id(), group));
            }
            ui.ctx().request_repaint();
        }
    }
    hovered.or(chosen)
}

/// Draws every shortcut below the heading of its group, in one column or in two.
fn list(ui: &mut Ui, t: &PanelTheme, room: Vec2, columns: usize) {
    let (first, second) = Group::ALL.split_at(Group::FIRST_COLUMN);
    let parts = match columns {
        1 => vec![&Group::ALL[..]],
        _ => vec![first, second],
    };
    let of = |group: Group| SHORTCUTS.iter().filter(move |s| s.group == group);
    // Of the headings with the gaps between the groups, and the number of rows.
    let tall = |groups: &&[Group]| {
        let rows: usize = groups.iter().map(|group| of(*group).count()).sum();
        let between = t.px(GAP_L) * (groups.len() - 1) as f32;
        (groups.len() as f32 * t.px(HEADING) + between, rows as f32)
    };
    let [least, most] = ROWS.map(|row| t.px(row));
    let fits = parts
        .iter()
        .map(tall)
        .map(|(rest, rows)| (room.y - rest) / rows);
    let row = fits.fold(most, f32::min).floor();
    // A list that has to scroll need not be tight.
    let row = if row < least { t.px(SCROLLED_ROW) } else { row };
    let height = parts.iter().map(tall).map(|(rest, rows)| rest + rows * row);
    let height = height.fold(0.0, f32::max);
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    ui.add_space(((room.y - height) / 2.0).max(0.0).round());
    ui.spacing_mut().item_spacing.x = t.px(COLUMN_GAP);
    ui.columns(parts.len(), |columns| {
        for (ui, groups) in columns.iter_mut().zip(parts) {
            for (i, &group) in groups.iter().enumerate() {
                if i > 0 {
                    ui.add_space(t.px(GAP_L));
                }
                let size = Vec2::new(ui.available_width(), t.px(HEADING));
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let mut top = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                heading(&mut top, t, group.title());
                for shortcut in of(group) {
                    let size = Vec2::new(ui.available_width(), row);
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    paint_row(ui, t, rect, shortcut, 0.0, 0.0);
                }
            }
        }
    });
}

/// Width of the keys of `shortcut` in the list.
fn keys_width(ui: &Ui, t: &PanelTheme, shortcut: &Shortcut) -> f32 {
    let widths = parts(shortcut.inputs).into_iter().map(|part| match part {
        Part::Cap(text) => key_cap_width(ui.painter(), t, text),
        Part::Join(text) => key_join_width(ui.painter(), t, text),
    });
    widths.sum()
}

/// The least width of the row of `shortcut`.
fn row_width(ui: &Ui, t: &PanelTheme, shortcut: &Shortcut) -> f32 {
    let text = shortcut.description.to_owned();
    let text = ui
        .painter()
        .layout_no_wrap(text, body_font(t), Color32::PLACEHOLDER);
    text.size().x + t.px(GAP_M) + keys_width(ui, t, shortcut)
}

/// Paints what `shortcut` does at the left of `rect` and its keys at the right.
fn paint_row(ui: &Ui, t: &PanelTheme, rect: Rect, shortcut: &Shortcut, lit: f32, faded: f32) {
    let mut painter = ui.painter().clone();
    painter.multiply_opacity(1.0 - (1.0 - FADED) * faded);
    let color = t.text.lerp_to_gamma(t.accent, lit);
    let at = rect.left_center();
    let font = body_font(t);
    painter.text(at, Align2::LEFT_CENTER, shortcut.description, font, color);
    let mut at = rect.right_center() - Vec2::new(keys_width(ui, t, shortcut), 0.0);
    for part in parts(shortcut.inputs) {
        at.x += match part {
            Part::Cap(text) => paint_key_cap(&painter, t, text, at),
            Part::Join(text) => paint_key_join(&painter, t, text, at),
        };
    }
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
        assert_eq!(label(Key::L), "L");
        assert_eq!(label(Key::F11), "F11");
        assert_eq!(label(Key::Questionmark), "?");
        assert_eq!(label(Key::Escape), "Esc");
        assert_eq!(caps(Click), [Part::Cap("Click")]);
        assert_eq!(caps(K(Key::Y)), [Part::Cap("Y")]);
        assert_eq!(caps(Shift(Key::Comma)), [Part::Cap("<")]);
    }

    #[test]
    fn keys_are_joined_by_what_they_have_to_do_with_each_other() {
        use Part::{Cap, Join};
        assert_eq!(parts(&[K(Key::Y)]), [Cap("Y")]);
        assert_eq!(
            parts(&[K(Key::U), Shift(Key::U)]),
            [Cap("U"), Join("/"), Cap("Shift"), Join("+"), Cap("U")]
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

    #[test]
    fn every_key_of_a_shortcut_has_its_own_use() {
        for shortcut in SHORTCUTS {
            let keys = shortcut.inputs.iter().filter(|input| **input != Click);
            assert_eq!(
                keys.count(),
                shortcut.uses.len(),
                "{}",
                shortcut.description
            );
        }
    }

    #[test]
    fn the_line_says_what_a_key_does_with_shift_and_without() {
        let keys = Keyboard::new(&PanelTheme::default(), Vec2::splat(1000.0), None);
        let keys = keys.expect("a keyboard").keys(Pos2::ZERO);
        let line = |name: &str| sentence(keys.iter().find(|key| key.name == name).expect(name));
        let is = |name: &str, text: &str| assert_eq!(line(name).as_deref(), Some(text));
        is(
            "U",
            "U shows the next display font, with Shift it goes back one font",
        );
        is(
            "Y",
            "Y turns the lyrics on or off, with Shift it opens the Lyrics page",
        );
        is("T", "T shows or hides the date and clock");
        is("<", "< goes to the previous song");
        is("←", "← goes back 5 seconds, or 3 while lyrics are synced");
        is("P", "P plays or pauses the song on the Lyrics page");
        is("4", "4 switches to the Export page");
        assert_eq!(line("W"), None);
        assert_eq!(line("Ctrl"), None);
    }

    #[test]
    fn at_rest_the_line_has_the_uses_with_shift() {
        let font = "U goes back one font";
        let page = "Y opens the Lyrics page";
        assert_eq!(note(None), format!("With Shift: {font}, {page}"));
        assert_eq!(note(Some(Display)), format!("With Shift: {font}"));
        assert_eq!(note(Some(Lyrics)), format!("With Shift: {page}"));
        for group in Group::ALL {
            assert!(note(Some(group)).len() > 20, "{group:?}");
        }
    }

    #[test]
    fn the_page_shows_what_it_has_room_for() {
        let t = PanelTheme::default();
        let plan = |x, y| Plan::new(&t, Vec2::new(x, y), 56.0, 280.0);
        assert!(matches!(plan(980.0, 676.0), Plan::Keys(_)));
        assert!(matches!(plan(900.0, 676.0), Plan::Both(..)));
        assert!(matches!(plan(608.0, 826.0), Plan::Both(..)));
        // Two columns, one, and not high enough for the keys above them.
        assert_eq!(plan(607.0, 826.0), Plan::List(1));
        assert_eq!(plan(900.0, 500.0), Plan::List(2));
        assert_eq!(plan(980.0, 380.0), Plan::List(2));
        assert_eq!(plan(468.0, 308.0), Plan::List(1));
    }
}
