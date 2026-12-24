//! The button in the corner of the display that opens the app window, and the mouse cursor, which
//! comes and goes with it while it is turned off.

use egui::{
    Area, Context, CursorIcon, Id, Order, Pos2, Rect, Sense, UiBuilder, Vec2, ViewportCommand,
};

use crate::ui::kit::{floating_button, Icon, GAP_S};
use crate::ui::panel_theme::PanelTheme;
use crate::ui::widgets::ease;

const SIDE: f32 = 32.0;
/// Seconds that the button stays after the last movement of the pointer, and that it takes to
/// fade in or out.
const STAY: f64 = 2.0;
const FADE: f32 = 0.15;

/// When the button shows: for a while after the pointer has moved, and as long as it rests on the
/// button.
#[derive(Debug)]
pub struct MenuButton {
    /// Where the pointer was last. Events that leave it there are no movement: a compositor sends
    /// them when the cursor or what is below it changes.
    at: Option<Pos2>,
    moved_at: Option<f64>,
    shown: bool,
    /// Whether the cursor is visible, as far as Encore's window has been told.
    cursor: bool,
}

impl Default for MenuButton {
    fn default() -> Self {
        Self {
            at: None,
            moved_at: None,
            shown: false,
            cursor: true,
        }
    }
}

impl MenuButton {
    /// Follows the pointer, which is at `pointer` at the time `now`, and there `over` the button.
    /// While the display is `covered` by the window or a dialog there is no button, and nothing
    /// that the pointer does then brings it up later.
    fn follow(&mut self, now: f64, pointer: Option<Pos2>, over: bool, covered: bool) {
        let from = self.at;
        self.at = pointer.or(from);
        if covered {
            self.dismiss();
            return;
        }
        if from.is_some() && self.at != from {
            self.moved_at = Some(now);
        }
        self.shown = self.left(now).is_some() || (self.shown && over);
    }

    /// How long the button still stays for the last movement, if at all.
    fn left(&self, now: f64) -> Option<f64> {
        let left = self.moved_at? + STAY - now;
        (left > 0.0).then_some(left)
    }

    /// Lets the button go until the pointer moves again.
    pub fn dismiss(&mut self) {
        self.moved_at = None;
        self.shown = false;
    }

    /// Draws the button above the layout, unless that is `covered` by the window or a dialog, and
    /// returns whether it is clicked. The layout gets no click on it.
    pub fn show(&mut self, ctx: &Context, t: &PanelTheme, covered: bool) -> bool {
        let corner = ctx.content_rect().min + Vec2::splat(t.px(GAP_S));
        let place = Rect::from_min_size(corner, Vec2::splat(t.px(SIDE)));
        let (now, pointer) = ctx.input(|i| (i.time, i.pointer.latest_pos()));
        let over = pointer.is_some_and(|at| place.contains(at));
        self.follow(now, pointer, over, covered);
        if let Some(left) = self.left(now) {
            ctx.request_repaint_after_secs(left as f32);
        }

        let id = Id::unique("menu-button");
        let shown = ease(ctx.animate_bool_with_time(id, self.shown, FADE));
        if covered || shown <= 0.0 {
            return false;
        }
        let area = Area::new(id)
            .order(Order::Middle)
            .sense(Sense::hover())
            .fixed_pos(place.min)
            .default_size(place.size())
            .constrain(false)
            .fade_in(false);
        t.scope(ctx, || {
            let button = |ui: &mut egui::Ui| {
                ui.allocate_rect(place, Sense::hover());
                // The shadow goes beyond the button.
                let mut ui = ui.new_child(UiBuilder::new().max_rect(place));
                ui.set_clip_rect(ctx.content_rect());
                ui.multiply_opacity(shown);
                let button = floating_button(&ui, t, place, id.with("button"), Icon::Menu);
                button.on_hover_text("Open menu (Tab)").clicked()
            };
            area.show(ctx, button).inner
        })
    }

    /// Shows or hides the mouse cursor, which is turned `on` or off. Turned off, it is there while
    /// the display is `covered` and as long as the button.
    pub fn show_cursor(&mut self, ctx: &Context, on: bool, covered: bool) {
        let visible = on || covered || self.shown;
        if visible != self.cursor {
            self.cursor = visible;
            ctx.send_viewport_cmd(ViewportCommand::CursorVisible(visible));
        }
        if !visible {
            // Any other icon that comes up, such as that of a button, would bring the cursor back.
            ctx.set_cursor_icon(CursorIcon::None);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use egui::{Event, Key, Modifiers, PointerButton, RawInput, Shape, ViewportId};

    use super::*;

    const SCREENS: [[f32; 2]; 3] = [[640.0, 480.0], [1920.0, 1080.0], [3840.0, 2160.0]];
    const FAR: Pos2 = Pos2::new(400.0, 300.0);
    /// Encore's window was told nothing about the cursor.
    const NOTHING: [bool; 0] = [];

    #[test]
    fn it_shows_for_two_seconds_after_a_movement() {
        let mut b = MenuButton::default();
        let mut shown = |now, at| {
            b.follow(now, at, false, false);
            b.shown
        };
        assert!(!shown(0.0, None));
        // Where the pointer is when Encore first hears of it is no movement, nor are events that
        // leave it there, nor that it goes and comes back at the same place.
        for (now, at) in [
            (1.0, Some(FAR)),
            (2.0, Some(FAR)),
            (3.0, None),
            (4.0, Some(FAR)),
        ] {
            assert!(!shown(now, at), "{now}");
        }
        let there = FAR + Vec2::new(1.0, 0.0);
        assert!(shown(5.0, Some(there)));
        assert!(shown(6.0, Some(FAR)));
        // Neither of those keeps it.
        assert!(shown(7.0, Some(FAR)));
        assert!(shown(7.9, None));
        assert!(!shown(8.0, Some(FAR)));
        assert!(!shown(60.0, Some(FAR)));
        assert!(shown(61.0, Some(there)));
    }

    #[test]
    fn it_stays_while_the_pointer_rests_on_it() {
        let mut b = MenuButton::default();
        b.follow(0.0, Some(FAR), false, false);
        let on = Pos2::new(20.0, 20.0);
        b.follow(1.0, Some(on), true, false);
        for now in [2.0, 3.5, 60.0] {
            b.follow(now, Some(on), true, false);
            assert!(b.shown, "{now}");
        }
        // Moving off it is a movement.
        b.follow(61.0, Some(FAR), false, false);
        assert!(b.shown);
        b.follow(63.0, Some(FAR), false, false);
        assert!(!b.shown);
        // Without a movement, resting there does not bring it up.
        let mut b = MenuButton::default();
        for now in [0.0, 1.0, 2.0] {
            b.follow(now, Some(on), true, false);
            assert!(!b.shown, "{now}");
        }
    }

    #[test]
    fn it_never_shows_over_the_window_or_a_dialog() {
        let mut b = MenuButton::default();
        b.follow(0.0, Some(FAR), false, false);
        b.follow(1.0, Some(Pos2::new(20.0, 20.0)), true, false);
        assert!(b.shown);
        for i in 0..5 {
            let at = FAR + Vec2::splat(i as f32);
            b.follow(1.1 + 0.1 * f64::from(i), Some(at), i % 2 == 0, true);
            assert!(!b.shown);
        }
        // What moved then does not count when the display is free again.
        let last = Some(FAR + Vec2::splat(4.0));
        b.follow(1.6, last, true, false);
        assert!(!b.shown);
        b.follow(1.7, Some(FAR), false, false);
        assert!(b.shown);
    }

    /// The button in an egui context without a screen, over a layout that takes every click.
    struct Bench {
        ctx: Context,
        t: PanelTheme,
        screen: Vec2,
        time: f64,
        button: MenuButton,
        covered: bool,
        cursor_on: bool,
        /// Clicks on the button, and those that reached the layout.
        clicked: usize,
        through: usize,
    }

    struct Drawn {
        texts: Vec<String>,
        /// Whether the button is there.
        button: bool,
        repaint: Duration,
        /// What Encore's window was told about the cursor.
        cursor: Vec<bool>,
        icon: CursorIcon,
    }

    impl Bench {
        fn new(screen: impl Into<Vec2>) -> Self {
            let ctx = Context::default();
            crate::ui::install_fonts(&ctx);
            let screen = screen.into();
            let mut bench = Self {
                ctx,
                t: PanelTheme::new(None, false, screen),
                screen,
                time: 0.0,
                button: MenuButton::default(),
                covered: false,
                cursor_on: true,
                clicked: 0,
                through: 0,
            };
            bench.frame(vec![]);
            bench.moved(FAR);
            for _ in 0..3 {
                bench.wait(1.0);
            }
            bench
        }

        fn middle(&self) -> Pos2 {
            Pos2::ZERO + Vec2::splat(self.t.px(GAP_S) + self.t.px(SIDE) / 2.0)
        }

        fn frame(&mut self, events: Vec<Event>) -> Drawn {
            let whole = Rect::from_min_size(Pos2::ZERO, self.screen);
            let input = RawInput {
                screen_rect: Some(whole),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let mut output = self.ctx.run_ui(input, |ui| {
                let layout = ui.interact(whole, Id::unique("layout"), Sense::click());
                let layout = layout.on_hover_cursor(CursorIcon::PointingHand);
                self.through += usize::from(layout.clicked());
                let ctx = ui.ctx().clone();
                let clicked = self.button.show(&ctx, &self.t, self.covered);
                self.clicked += usize::from(clicked);
                self.button.show_cursor(&ctx, self.cursor_on, self.covered);
            });
            output.textures_delta.clear();
            let root = &output.viewport_output[&ViewportId::ROOT];
            let texts = output.shapes.iter().filter_map(|s| match &s.shape {
                Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            });
            Drawn {
                texts: texts.collect(),
                button: output.shapes.iter().any(|s| match &s.shape {
                    Shape::Rect(r) => (r.rect.center() - self.middle()).length() < 2.0,
                    _ => false,
                }),
                repaint: root.repaint_delay,
                cursor: root
                    .commands
                    .iter()
                    .filter_map(|command| match command {
                        ViewportCommand::CursorVisible(visible) => Some(*visible),
                        _ => None,
                    })
                    .collect(),
                icon: output.platform_output.cursor_icon,
            }
        }

        /// A frame `secs` later.
        fn wait(&mut self, secs: f64) -> Drawn {
            self.time += secs;
            self.frame(vec![])
        }

        fn moved(&mut self, to: Pos2) -> Drawn {
            self.time += 0.05;
            self.frame(vec![Event::PointerMoved(to)])
        }

        fn click(&mut self, pos: Pos2) {
            for pressed in [true, false] {
                self.time += 0.05;
                self.frame(vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }]);
            }
        }
    }

    #[test]
    fn a_click_on_it_never_reaches_the_layout() {
        for screen in SCREENS {
            let mut b = Bench::new(screen);
            let middle = b.middle();
            let half = b.t.px(SIDE) / 2.0 - 1.0;
            for off in [Vec2::ZERO, Vec2::splat(half), Vec2::splat(-half)] {
                b.moved(middle + off + Vec2::X);
                b.moved(middle + off);
                b.click(middle + off);
            }
            assert_eq!((b.clicked, b.through), (3, 0), "{screen:?}");
            // Nor does it get the keyboard.
            assert_eq!(b.ctx.memory(|m| m.focused()), None);
            for pressed in [true, false] {
                b.frame(vec![Event::Key {
                    key: Key::Space,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }]);
            }
            assert_eq!(b.clicked, 3);

            // Beside it, and where it is not shown, the layout has them.
            b.moved(FAR);
            b.click(FAR);
            assert_eq!((b.clicked, b.through), (3, 1), "{screen:?}");
            b.covered = true;
            b.wait(0.05);
            b.click(middle);
            assert_eq!((b.clicked, b.through), (3, 2), "{screen:?}");
        }
    }

    #[test]
    fn it_fades_and_then_asks_for_no_frames() {
        let mut b = Bench::new([1920.0, 1080.0]);
        let long = Duration::from_secs(60);
        let rest = b.wait(1.0);
        assert!(!rest.button && rest.repaint > long);

        assert!(!b.moved(FAR + Vec2::X).button);
        for _ in 0..5 {
            b.wait(0.05);
        }
        // One frame, when it begins to fade.
        let shown = b.wait(0.05);
        assert!(shown.button);
        let left = shown.repaint.as_secs_f64();
        assert!((left - (STAY - 0.3)).abs() < 0.01, "{left}");
        let begun = b.wait(left);
        assert!(begun.button && begun.repaint < Duration::from_millis(50));
        for _ in 0..4 {
            b.wait(0.05);
        }
        for _ in 0..3 {
            let hidden = b.wait(0.05);
            assert!(
                !hidden.button && hidden.repaint > long,
                "{:?}",
                hidden.repaint
            );
        }
        // An event that leaves the pointer where it is does not bring it back.
        b.moved(FAR + Vec2::X);
        for _ in 0..3 {
            assert!(!b.wait(0.05).button);
        }
    }

    #[test]
    fn its_tooltip_names_tab() {
        let mut b = Bench::new([1920.0, 1080.0]);
        b.moved(b.middle());
        let texts: Vec<_> = (0..30).flat_map(|_| b.wait(0.05).texts).collect();
        assert!(texts.iter().any(|t| t.contains("Tab")), "{texts:?}");
    }

    #[test]
    fn a_cursor_turned_off_comes_and_goes_with_the_button() {
        let mut b = Bench::new([1920.0, 1080.0]);
        // Turned on, it needs nothing.
        b.moved(FAR + Vec2::X);
        assert_eq!(b.wait(3.0).cursor, NOTHING);

        b.cursor_on = false;
        let off = b.wait(0.05);
        assert_eq!((off.cursor, off.icon), (vec![false], CursorIcon::None));
        // A control under it would show another cursor.
        let off = b.wait(1.0);
        assert_eq!((off.cursor, off.icon), (vec![], CursorIcon::None));
        // The compositor's answer to the hidden cursor.
        let same = b.moved(FAR + Vec2::X);
        assert_eq!((same.cursor, same.icon), (vec![], CursorIcon::None));

        let moved = b.moved(FAR);
        assert_eq!(moved.cursor, [true]);
        assert_ne!(moved.icon, CursorIcon::None);
        assert_eq!(b.moved(FAR + Vec2::X).cursor, NOTHING);
        assert_eq!(b.wait(1.9).cursor, NOTHING);
        assert_eq!(b.wait(0.1).cursor, [false]);

        // As long as the pointer rests on the button.
        assert_eq!(b.moved(b.middle()).cursor, [true]);
        for _ in 0..3 {
            assert_eq!(b.wait(5.0).cursor, NOTHING);
        }
        b.moved(FAR);
        assert_eq!(b.wait(2.0).cursor, [false]);

        // As long as the window or a dialog is open, wherever the pointer is.
        b.covered = true;
        assert_eq!(b.wait(0.05).cursor, [true]);
        assert_eq!(b.moved(FAR + Vec2::X).cursor, NOTHING);
        assert_eq!(b.wait(9.0).cursor, NOTHING);
        b.covered = false;
        assert_eq!(b.wait(0.05).cursor, [false]);

        // Dismissed with the button.
        assert_eq!(b.moved(FAR).cursor, [true]);
        b.button.dismiss();
        assert_eq!(b.wait(0.05).cursor, [false]);
        b.cursor_on = true;
        assert_eq!(b.wait(0.05).cursor, [true]);
    }
}
