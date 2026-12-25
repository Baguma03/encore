//! The test sheet: every component of the kit in every state on one picture, over the base made
//! from a cover. The look of the panels is judged on it.

use std::sync::{Arc, Mutex};

use egui::{Area, Context, Event, Frame, Modifiers, PointerButton, RawInput};
use image::RgbaImage;

use super::*;
use crate::art;
use crate::export::render::Renderer;
use crate::ui::panel_theme::{is_light, theme_named};
use crate::ui::ArtView;

const SIZE: [u32; 2] = [1480, 3400];
/// Width of the names in front of the rows of controls, and of a cell with one of them.
const NAME: f32 = 132.0;
const CELL: f32 = 250.0;
const CELL_HEIGHT: f32 = 48.0;
const KEY_CELL: f32 = 84.0;
/// Width of an icon's column, and the icons side by side.
const ICON_CELL: f32 = 69.0;
const ICON_COLUMNS: usize = 20;
/// Height of an empty state.
const EMPTY: f32 = 240.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Rest,
    Hovered,
    Pressed,
    Focused,
    Disabled,
}

const STATES: [State; 5] = [
    State::Rest,
    State::Hovered,
    State::Pressed,
    State::Focused,
    State::Disabled,
];

/// A control that is to be shown in `state`, and the part of the picture that belongs to it.
struct Cell {
    place: Rect,
    control: Rect,
    id: egui::Id,
    state: State,
}

/// Draws a control, enabled or not, with an id for those that take one.
type Draw = fn(&mut Ui, &PanelTheme, egui::Id, bool) -> Response;

/// An entry of a sidebar, `showing` or not.
fn nav(ui: &mut Ui, t: &PanelTheme, showing: bool) -> Response {
    let item = NavItem {
        icon: Icon::Shortcuts,
        label: "Shortcuts",
        on: showing,
        names: 1.0,
        height: t.px(NAV_HEIGHT),
    };
    nav_item(ui, t, &item)
}

/// A button of a floating bar, which has turned something `lit` on.
fn bar(ui: &mut Ui, t: &PanelTheme, id: egui::Id, lit: bool, on: bool) -> Response {
    let button = BarButton {
        icon: Icon::Repeat,
        side: 24.0,
        on: lit,
        enabled: on,
    };
    let place = square(ui, t);
    bar_button(ui, t, place, id, &button)
}

/// A choice of a page.
fn group(ui: &mut Ui, t: &PanelTheme, id: egui::Id, on: bool) -> Response {
    let width = pill_width(ui.painter(), t, "Playback");
    let place = ui.allocate_space(Vec2::new(width, t.px(PILL_HEIGHT))).1;
    pill(ui, t, place, id, "Playback", on)
}

/// A button that is easy to hit.
fn large(
    ui: &mut Ui,
    t: &PanelTheme,
    id: egui::Id,
    text: &str,
    tinted: bool,
    on: bool,
) -> Response {
    let size = Vec2::new(120.0, MAIN_HEIGHT) * t.scale;
    let place = ui.allocate_space(size).1;
    large_button(ui, t, place, id, text, tinted, on)
}

/// A side action that is a word alone.
fn word(ui: &mut Ui, t: &PanelTheme, id: egui::Id, strong: bool, on: bool) -> Response {
    let size = text_button_size(ui.painter(), t, "Insert time", strong);
    let place = ui.allocate_space(size).1;
    text_button(ui, t, place, id, "Insert time", strong, on)
}

/// A key of a drawn keyboard, which has no use when it is off.
fn key(ui: &mut Ui, t: &PanelTheme, id: egui::Id, form: KeyForm, size: Vec2, on: bool) -> Response {
    let place = ui.allocate_space(size * t.scale).1;
    let response = hit_at(ui, place, id, on);
    let key = DrawnKey {
        name: "K",
        does: on.then_some((Icon::AlbumColours, "Colours")),
        form,
    };
    let share = |on| if on { 1.0 } else { 0.0 };
    let look = KeyLook {
        lit: share(response.hovered()),
        faded: 0.0,
        pressed: share(response.is_pointer_button_down_on()),
    };
    paint_key(ui.painter(), t, place, &key, look);
    response
}

const CONTROLS: [(&str, Draw); 29] = [
    ("Segments", |ui, t, _, on| {
        segmented(ui, t, &OPTIONS, 0, on).swap_remove(1)
    }),
    ("Segment, selected", |ui, t, _, on| {
        segmented(ui, t, &OPTIONS, 1, on).swap_remove(1)
    }),
    ("Large button", |ui, t, id, on| {
        large(ui, t, id, "Back", false, on)
    }),
    ("Large button, tinted", |ui, t, id, on| {
        large(ui, t, id, "Stamp", true, on)
    }),
    ("Icon button", |ui, t, id, on| {
        let place = square(ui, t);
        icon_button(ui, t, place, id, Icon::Cross, false, on)
    }),
    ("Icon button, open", |ui, t, id, on| {
        let place = square(ui, t);
        icon_button(ui, t, place, id, Icon::Timer, true, on)
    }),
    ("Nudge", |ui, t, id, on| {
        let place = square(ui, t);
        nudge(ui, t, place, id, Icon::Plus, on)
    }),
    ("Bar button", |ui, t, id, on| bar(ui, t, id, false, on)),
    ("Bar button, on", |ui, t, id, on| bar(ui, t, id, true, on)),
    ("Tile", |ui, t, id, on| {
        let size = Vec2::new(200.0, ACTION_HEIGHT) * t.scale;
        let place = ui.allocate_space(size).1;
        let response = hit_at(ui, place, id, on);
        paint_tile(ui.painter(), t, place);
        let hover = if response.hovered() { 1.0 } else { 0.0 };
        paint_tile_line(ui.painter(), t, place, if on { 0.4 } else { 0.0 }, hover);
        response
    }),
    ("Upright slider", |ui, t, id, _| {
        let size = Vec2::new(CONTROL_HEIGHT, FULL_ROW) * t.scale;
        let place = ui.allocate_space(size).1;
        level_slider(ui, t, place, id, 0.4);
        ui.ctx().read_response(id).expect("slider")
    }),
    ("Floating button", |ui, t, id, _| {
        let place = square(ui, t);
        floating_button(ui, t, place, id, Icon::Menu)
    }),
    ("Field, empty", |ui, t, id, _| {
        let hint = "Artist and title";
        search_field(ui, t, id, &mut String::new(), hint, 200.0, true)
    }),
    ("Field", |ui, t, id, _| {
        let text = &mut "Lanterns".to_owned();
        search_field(ui, t, id, text, "", 200.0, true)
    }),
    ("Pill", |ui, t, id, _| group(ui, t, id, false)),
    ("Pill, on", |ui, t, id, _| group(ui, t, id, true)),
    ("Key", |ui, t, id, on| {
        key(ui, t, id, KeyForm::Word, Vec2::new(58.0, 74.0), on)
    }),
    ("Key, small", |ui, t, id, on| {
        key(ui, t, id, KeyForm::Icon, Vec2::new(42.0, 46.0), on)
    }),
    ("Page", |ui, t, _, _| nav(ui, t, false)),
    ("Page, showing", |ui, t, _, _| nav(ui, t, true)),
    ("Main button", |ui, t, _, on| {
        main_button(ui, t, "Export 2 clips", Some("about 7.2 MB"), on)
    }),
    ("Small button", |ui, t, id, on| {
        let size = small_button_size(ui.painter(), t, "Set to now");
        let place = ui.allocate_space(size).1;
        small_button(ui, t, place, id, "Set to now", on)
    }),
    ("Tinted button", |ui, t, id, on| {
        let width = pill_width(ui.painter(), t, "Search");
        let place = ui.allocate_space(Vec2::new(width, t.px(ACTION_HEIGHT))).1;
        tinted_button(ui, t, place, id, "Search", on)
    }),
    ("Text button", |ui, t, id, on| word(ui, t, id, false, on)),
    ("Text button, strong", |ui, t, id, on| {
        word(ui, t, id, true, on)
    }),
    ("Row, off", |ui, t, _, on| {
        let setting = Setting::on_page(Icon::Motion, "Motion", "It moves");
        switch_row(ui, t, &setting.blocked((!on).then_some("Why")), false)
    }),
    ("Row, on", |ui, t, _, on| {
        let setting = Setting::on_page(Icon::AlbumColours, "Album colours", "From the cover");
        switch_row(ui, t, &setting.blocked((!on).then_some("Why")), true)
    }),
    ("Full row, off", |ui, t, _, on| {
        let setting = Setting::full(Icon::Audio, "Audio", "The clip has its sound");
        switch_row(ui, t, &setting.blocked((!on).then_some(BLOCKED)), false)
    }),
    ("Full row, on", |ui, t, _, on| {
        let setting = Setting::full(Icon::Audio, "Audio", "The clip has its sound");
        switch_row(ui, t, &setting.blocked((!on).then_some(BLOCKED)), true)
    }),
];

const OPTIONS: [&str; 3] = ["Classic", "Stacked", "Live"];
const BLOCKED: &str = "No audio file found";

fn square(ui: &mut Ui, t: &PanelTheme) -> Rect {
    ui.allocate_space(Vec2::splat(t.px(CONTROL_HEIGHT))).1
}

/// Every control in every state, one kind to a row.
fn controls(ui: &mut Ui, t: &PanelTheme, cells: &mut Vec<Cell>) {
    let name = |ui: &mut Ui, text: &str, width: f32, height: f32| {
        let size = Vec2::new(t.px(width), t.px(height));
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let at = rect.left_center();
        let font = small_font(t);
        ui.painter()
            .text(at, Align2::LEFT_CENTER, text, font, t.muted);
    };
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    ui.horizontal(|ui| {
        name(ui, "", NAME, GAP_L);
        for state in STATES {
            name(ui, &format!("{state:?}"), CELL, GAP_L);
        }
    });
    for (i, (kind, draw)) in CONTROLS.into_iter().enumerate() {
        let height = if ["Full", "Upright", "Main", "Large"]
            .iter()
            .any(|k| kind.starts_with(k))
        {
            FULL_ROW + GAP_S
        } else if kind.starts_with("Key") {
            KEY_CELL
        } else {
            CELL_HEIGHT
        };
        ui.horizontal(|ui| {
            name(ui, kind, NAME, height);
            for state in STATES {
                let size = Vec2::new(t.px(CELL), t.px(height));
                let (place, _) = ui.allocate_exact_size(size, Sense::hover());
                let missing = match state {
                    State::Disabled => ["Field", "Floating", "Upright", "Pill", "Page"]
                        .iter()
                        .any(|k| kind.starts_with(k)),
                    State::Focused => {
                        let kinds = ["Floating", "Upright", "Seek", "Tile", "Key"];
                        kinds.iter().any(|k| kind.starts_with(k))
                    }
                    _ => false,
                };
                if missing {
                    continue;
                }
                // Room for the ring and the shadow at both sides.
                let inner = place.shrink2(Vec2::new(t.px(GAP_M), 0.0));
                let layout = Layout::left_to_right(Align::Center);
                let mut ui = ui.new_child(UiBuilder::new().max_rect(inner).layout(layout));
                let id = egui::Id::unique(("sheet", i, state as u8));
                let shown = draw(&mut ui, t, id, state != State::Disabled);
                cells.push(Cell {
                    place,
                    control: shown.rect,
                    id: shown.id,
                    state,
                });
            }
        });
    }
}

/// Every icon in the sizes it is used in and larger.
fn icons(ui: &mut Ui, t: &PanelTheme) {
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    for icons in Icon::ALL.chunks(ICON_COLUMNS) {
        for (side, height) in [(16.0, 28.0), (ICON, 30.0), (24.0, 36.0), (48.0, 60.0)] {
            ui.horizontal(|ui| {
                for icon in icons {
                    let size = Vec2::new(t.px(ICON_CELL), t.px(height));
                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                    let side = Vec2::splat(t.px(side));
                    let place = Align2::LEFT_CENTER.align_size_within_rect(side, rect);
                    icon.paint(ui.painter(), place, t.text);
                }
            });
        }
    }
}

/// The logo as a button and larger, in one colour and in two.
fn logos(ui: &mut Ui, t: &PanelTheme) {
    ui.horizontal(|ui| {
        for side in [26.0, 48.0] {
            let place = Vec2::splat(t.px(side));
            let (rect, _) = ui.allocate_exact_size(place, Sense::hover());
            paint_logo(ui.painter(), rect, t.text);
        }
        for height in [26.0, 64.0] {
            let size = colour_logo_size(t.px(height));
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            paint_colour_logo(ui.painter(), t, rect);
        }
    });
}

/// Settings of a section: options in rows, with marks where several can be chosen, controls at the
/// right and below the label, and some that cannot be used.
fn sample(ui: &mut Ui, t: &PanelTheme, density: Density) {
    let styles = ["Encore Classic", "Classic", "Vibrant", "Blend"];
    let more = [
        "Encore Classic",
        "Classic",
        "Vibrant",
        "Blend",
        "Handwritten",
        "Right, left-aligned",
    ];
    let row = |icon, label, hint| Setting {
        density,
        ..Setting::full(icon, label, hint)
    };
    section(ui, t, Icon::Style, "Look");
    beside_icons(ui, t, |ui| {
        ui.spacing_mut().item_spacing.y = t.px(GAP_S);
        let mut options = more.map(|text| Word::new(text, text == "Blend"));
        options[4].enabled = false;
        words(ui, t, &options, false);
        let sizes = [("16:9", true), ("9:16", true), ("1:1", false)];
        words(ui, t, &sizes.map(|(text, on)| Word::new(text, on)), true);
    });
    settings(ui, |ui| {
        let mut choice = |setting: Setting<'_>, options: &[&str], selected| {
            let width = segmented_width(ui, t, options);
            let enabled = setting.blocked.is_none();
            setting_row(ui, t, &setting, width, |ui| {
                segmented(ui, t, options, selected, enabled);
            });
        };
        let style = row(Icon::Style, "Style", "The layout of the picture");
        choice(style, &styles, 2);
        let flow = row(Icon::Flow, "Flow", "How the lines come");
        choice(flow, &OPTIONS, 1);
        let why = "The Vibrant style has no lyrics flow";
        choice(flow.blocked(Some(why)), &OPTIONS, 1);
        let motion = row(Icon::Motion, "Motion", "A moving backdrop");
        switch_row(ui, t, &motion, true);
        let notes = row(Icon::GeniusNotes, "Genius notes", "From the song's page");
        switch_row(ui, t, &notes.blocked(Some("16:9 only")), false);
    });
}

/// The text sizes and colours, the levels, and `cover` beside the place of a missing one.
fn surfaces(ui: &mut Ui, t: &PanelTheme, cover: Option<&art::ArtTextures>) {
    let line = |ui: &mut Ui, text: &str, font, color| {
        ui.label(RichText::new(text).font(font).color(color));
    };
    line(ui, "Lanterns over water", title_font(t), t.heading);
    line(ui, "A heading or a control", control_font(t), t.heading);
    line(ui, "Text", body_font(t), t.text);
    line(ui, "Body text", body_font(t), t.body);
    line(ui, "Quiet text", body_font(t), t.muted);
    line(ui, "A hint, small", small_font(t), t.muted);
    // The two are equally wide.
    ui.horizontal(|ui| {
        for time in ["0:41", "1:11"] {
            let time = TimeText::new(ui.painter(), t, time, t.text);
            let size = Vec2::new(time.width(), t.px(GAP_L));
            let place = ui.allocate_exact_size(size, Sense::hover()).0;
            time.paint(ui.painter(), place);
        }
    });
    line(ui, "A warning", small_font(t), t.warning);
    fact(
        ui,
        t,
        "A fact",
        "Its value, which goes on below when it is long",
    );
    ui.horizontal(|ui| {
        for cover in [cover, None] {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(t.px(PAGE_ROW)), Sense::hover());
            paint_cover(ui.painter(), t, rect, cover);
        }
    });
    let (keys, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), t.px(CONTROL_HEIGHT)),
        Sense::hover(),
    );
    let mut at = keys.left_center();
    for keys in [["Space", "/", "←"], ["Shift", "+", "y"], ["3", "–", "6"]] {
        at.x += paint_key_cap(ui.painter(), t, keys[0], at);
        at.x += paint_key_join(ui.painter(), t, keys[1], at);
        at.x += paint_key_cap(ui.painter(), t, keys[2], at) + t.px(GAP_M);
    }
    let size = Vec2::new(ui.available_width(), t.px(PAGE_ROW));
    for (text, fill) in [("In a list", None), ("Selected", Some(t.selected))] {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect, t.px(CONTROL_RADIUS), fill);
        }
        let at = rect.left_center() + Vec2::new(t.px(GAP_M), 0.0);
        let font = body_font(t);
        ui.painter()
            .text(at, Align2::LEFT_CENTER, text, font, t.heading);
    }
}

/// The area for lyrics with more lines than it shows, scrolled a little, and a progress bar below
/// it.
fn lyrics(ui: &mut Ui, t: &PanelTheme, material: &Material<'_>) {
    let size = Vec2::new(ui.available_width(), t.px(EMPTY));
    let (area, _) = ui.allocate_exact_size(size, Sense::hover());
    lyrics_well(ui, t, material, area, |ui| {
        let (step, offset) = (t.px(CONTROL_HEIGHT), t.px(GAP_XL));
        let count = 12;
        let fade = Fade::new(t, area, offset, count as f32 * step);
        let left = area.left() + t.px(WELL_REACH);
        for i in 0..count {
            let y = area.top() + (i as f32 + 0.5) * step - offset;
            let color = t.heading.gamma_multiply(fade.at(y));
            let at = Pos2::new(left + t.px(GAP_L), y);
            let (text, font) = ("A line of the lyrics", line_font(t, i == 3));
            let painter = ui.painter().with_clip_rect(area);
            painter.text(at, Align2::LEFT_CENTER, text, font, color);
        }
        fade.line(ui.painter(), left, area.y_range(), t.px(2.0), t.accent);
    });
    let size = Vec2::new(ui.available_width(), t.px(PROGRESS));
    let (bar, _) = ui.allocate_exact_size(size, Sense::hover());
    paint_progress(ui.painter(), t, bar, 0.4);
}

/// A page without anything to show, with what to do about it and without.
fn nothing(ui: &mut Ui, t: &PanelTheme) {
    let hint = "Play a song in an app that has media controls, such as a browser.";
    ui.columns_const(|[left, right]| {
        let height = t.px(EMPTY);
        empty_state(
            left,
            t,
            height,
            Icon::Song,
            "Nothing is playing",
            hint,
            None,
        );
        let title = "Waiting for a player";
        empty_state(
            right,
            t,
            height,
            Icon::Song,
            title,
            hint,
            Some("Open About"),
        );
    });
}

/// Things that belong together, away from the others.
fn group_of(ui: &mut Ui, t: &PanelTheme, contents: impl FnOnce(&mut Ui)) {
    let margin = margin(t, GAP_L, GAP_L);
    Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = t.px(GAP_M);
        contents(ui)
    });
}

fn sheet(
    ui: &mut Ui,
    t: &PanelTheme,
    material: &Material<'_>,
    cover: Option<&art::ArtTextures>,
    cells: &mut Vec<Cell>,
) {
    ui.spacing_mut().item_spacing = Vec2::splat(t.px(GAP_M));
    group_of(ui, t, |ui| controls(ui, t, cells));
    group_of(ui, t, |ui| icons(ui, t));
    ui.horizontal_top(|ui| {
        let width = ((ui.available_width() - 2.0 * t.px(GAP_M)) / 3.0).floor();
        for column in 0..3 {
            ui.vertical(|ui| {
                ui.set_width(width);
                group_of(ui, t, |ui| match column {
                    0 => sample(ui, t, Density::Page),
                    1 => sample(ui, t, Density::Full),
                    _ => surfaces(ui, t, cover),
                });
            });
        }
    });
    lyrics(ui, t, material);
    nothing(ui, t);
    group_of(ui, t, |ui| logos(ui, t));
}

/// Hands the queued events to egui, which the renderer has no way to.
pub struct Script(pub Arc<Mutex<Vec<Event>>>);

impl egui::Plugin for Script {
    fn debug_name(&self) -> &'static str {
        "sheet-script"
    }

    fn input_hook(&mut self, _: &Context, input: &mut RawInput) {
        input.events.append(&mut self.0.lock().expect("events"));
    }
}

/// Renders the sheet to the PNG named by `ENCORE_KIT_SHEET`, or `kit-sheet.png` in the temp
/// folder. `ENCORE_KIT_SHEET_COVER=<image file>` gives the cover, without which it is neutral, and
/// `ENCORE_KIT_SHEET_THEME=dark|light|cover` picks the theme.
///
/// A pointer or the keyboard can only be on one control at a time, so each state that needs one
/// is rendered by itself and only its cell is taken into the picture.
#[test]
#[ignore = "needs a GPU"]
fn kit_sheet() {
    let env = |name: &str| std::env::var_os(name);
    let out = env("ENCORE_KIT_SHEET")
        .map_or_else(|| std::env::temp_dir().join("kit-sheet.png"), Into::into);
    let [w, h] = SIZE;
    let mut renderer = Renderer::new(SIZE).expect("renderer");
    let events = Arc::new(Mutex::new(vec![]));
    renderer.ctx().add_plugin(Script(Arc::clone(&events)));
    let cover = env("ENCORE_KIT_SHEET_COVER").map(|path| {
        let cover = image::open(path).expect("cover");
        art::upload(renderer.ctx(), "cover", art::cover_images(cover, None))
    });
    let art = ArtView {
        current: cover.as_ref(),
        fade: 1.0,
        ..Default::default()
    };
    let material = Material::new(art, true);
    let light = is_light(theme_named("ENCORE_KIT_SHEET_THEME"), &art);
    // The sizes are those of a 1920×1080 window, whatever the picture has.
    let window_size = Vec2::new(1920.0, 1080.0);
    let t = material.theme(light, window_size);

    let mut time = 0.0;
    let mut cells = vec![];
    // The frame that the sheet has come to rest on, before a tooltip opens.
    let mut settle = |given: Vec<Event>, focus: Option<egui::Id>, cells: &mut Vec<Cell>| {
        *events.lock().expect("events") = given;
        let mut pixels = vec![];
        for _ in 0..5 {
            time += 0.05;
            let frame = renderer.render_frame(time, 0.05, |ui| {
                let ctx = ui.ctx().clone();
                ctx.memory_mut(|m| match (focus, m.focused()) {
                    (Some(id), _) => m.request_focus(id),
                    (None, Some(id)) => m.surrender_focus(id),
                    (None, None) => {}
                });
                t.scope(&ctx, || {
                    let area = Area::new(egui::Id::unique("sheet")).fixed_pos(Pos2::ZERO);
                    area.show(&ctx, |ui| {
                        cells.clear();
                        let whole = Vec2::new(w as f32, h as f32);
                        let place = Rect::from_min_size(Pos2::ZERO, whole);
                        let base = material.base(&ctx, &t, place, WINDOW_RADIUS);
                        ui.painter().add(base);
                        let margin = margin(&t, GAP_XL, GAP_XL);
                        Frame::new().inner_margin(margin).show(ui, |ui| {
                            let size = whole - margin.sum();
                            ui.set_min_size(size);
                            ui.set_max_size(size);
                            sheet(ui, &t, &material, cover.as_ref(), cells);
                        });
                    });
                });
            });
            pixels = frame.expect("frame").to_vec();
        }
        RgbaImage::from_raw(w, h, pixels).expect("image")
    };

    let mut picture = settle(vec![], None, &mut cells);
    let shown: Vec<_> = cells
        .iter()
        .map(|c| (c.place, c.control.center(), c.id, c.state))
        .collect();
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for (place, center, id, state) in shown {
        // Lets go of the control before, beside it, which clicks nothing.
        let gone = [Event::PointerMoved(Pos2::ZERO), button(Pos2::ZERO, false)];
        let mut events = gone.to_vec();
        match state {
            State::Rest | State::Disabled => continue,
            State::Hovered => events.push(Event::PointerMoved(center)),
            State::Pressed => events.extend([Event::PointerMoved(center), button(center, true)]),
            State::Focused => events.push(Event::PointerGone),
        }
        let focus = (state == State::Focused).then_some(id);
        let frame = settle(events, focus, &mut cells);
        let [x, y] = [place.left(), place.top()].map(|v| v as u32);
        let [width, height] = [place.width(), place.height()].map(|v| v as u32);
        let cell = image::imageops::crop_imm(&frame, x, y, width, height).to_image();
        image::imageops::replace(&mut picture, &cell, x.into(), y.into());
    }
    picture.save(&out).expect("save");
}
