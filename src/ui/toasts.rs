//! Small notification cards, stacked in the bottom-right corner, or at the top while the app window
//! is open.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use egui::emath::GuiRounding;
use egui::layers::ShapeIdx;
use egui::text::LayoutJob;
use egui::{
    Area, Color32, Context, CursorIcon, FontId, Galley, Id, Label, Order, Pos2, Rect, Sense, Shape,
    Ui, UiBuilder, Vec2,
};

use super::kit::{
    self, control_font, raised, shadow, small_font, Icon, CARD_RADIUS, CONTROL_HEIGHT, GAP_L,
    GAP_M, GAP_S, GAP_XL,
};
use super::panel_theme::PanelTheme;
use super::widgets::{ease, lerp};

/// Width of a notification.
const WIDTH: f32 = 320.0;
const FADE: f64 = 0.25;
/// Seconds that the notifications take to fade out in one place and in at the other when the app
/// window opens or closes.
const MOVE: f32 = 0.3;
/// Most lines of each text of a notification.
const LINES: usize = 6;
/// Opacity of 255 of a card's shadow, in dark and in light panels. It sets the card off from those
/// of a window below it, which have the same fill.
const SHADOW: [f32; 2] = [170.0, 90.0];
/// Room above the app window from which on a notification fits there.
const ROOM_ABOVE: f32 = 90.0;
/// Thickness of the progress bar.
const BAR: f32 = 3.0;
/// Id of the export's cancel button.
const CANCEL: &str = "export-cancel";

pub struct Toast {
    title: String,
    detail: Option<String>,
    warning: Option<String>,
    /// Folder opened when the toast is clicked.
    open: Option<PathBuf>,
    ttl: Duration,
    /// egui input time when shown; set on first draw.
    shown_at: Option<f64>,
}

impl Toast {
    pub fn new(title: impl Into<String>, ttl: Duration) -> Self {
        Self {
            title: title.into(),
            detail: None,
            warning: None,
            open: None,
            ttl,
            shown_at: None,
        }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn warning(mut self, warning: Option<String>) -> Self {
        self.warning = warning;
        self
    }

    pub fn opens(mut self, dir: PathBuf) -> Self {
        self.open = Some(dir);
        self
    }
}

/// The running export, shown as a toast with a progress bar and a cancel button.
pub struct Progress {
    pub title: String,
    /// 0 to 1.
    pub fraction: f32,
    pub queued: usize,
}

/// What was clicked in the notifications.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clicked {
    /// The export's cancel button.
    Cancel,
    /// A notification that opens this folder.
    Open(PathBuf),
}

#[derive(Default)]
pub struct Toasts {
    items: Vec<Toast>,
    /// The page of the app window that the toasts were last above, which they fade out over as the
    /// window closes.
    page: Option<Rect>,
}

impl Toasts {
    pub fn push(&mut self, toast: Toast) {
        self.items.push(toast);
    }

    /// Pushes `toast` after removing those whose title starts with `prefix`, so repeated
    /// notices don't pile up.
    pub fn replace(&mut self, prefix: &str, toast: Toast) {
        self.items.retain(|t| !t.title.starts_with(prefix));
        self.items.push(toast);
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Draws the toasts and `progress` in the colours and at the scale of `theme`, above the app
    /// window while that is open, with its page over `page`, and returns what was clicked.
    pub fn show(
        &mut self,
        ctx: &Context,
        theme: &PanelTheme,
        page: Option<Rect>,
        progress: Option<&Progress>,
    ) -> Option<Clicked> {
        theme.scope(ctx, || self.show_themed(ctx, theme, page, progress))
    }

    fn show_themed(
        &mut self,
        ctx: &Context,
        t: &PanelTheme,
        page: Option<Rect>,
        progress: Option<&Progress>,
    ) -> Option<Clicked> {
        let now = ctx.input(|i| i.time);
        self.items.retain(|item| {
            item.shown_at
                .is_none_or(|at| now - at < item.ttl.as_secs_f64())
        });
        self.page = page.or(self.page);
        // Followed without toasts too, so that the first one starts in its place.
        let moved = ctx.animate_bool_with_time(Id::unique("toasts-moved"), page.is_some(), MOVE);
        let above = self.page.filter(|_| moved > 0.5);

        // The nearest to the edge first: the progress, then the newest.
        let progress = progress.map(|p| Card::progress(ctx, t, p));
        let toasts = self.items.iter().enumerate().rev();
        let cards = toasts.map(|(i, toast)| Card::toast(ctx, t, i, toast));
        let cards: Vec<Card> = progress.into_iter().chain(cards).collect();
        let heights: Vec<f32> = cards.iter().map(|card| card.height(t)).collect();
        let places = stack(&heights, ctx.content_rect(), above, t);
        let all = places.iter().copied().reduce(Rect::union)?;

        let mut clicked = None;
        Area::new(Id::unique("toasts"))
            .order(Order::Tooltip)
            .fixed_pos(all.min)
            .default_size(all.size())
            .constrain(false)
            .show(ctx, |ui| {
                ui.allocate_rect(all, Sense::hover());
                ui.multiply_opacity(ease((2.0 * moved - 1.0).abs()));
                // The shadows are below all cards, so that none lies on the next card.
                let shadows: Vec<_> = places
                    .iter()
                    .map(|_| ui.painter().add(Shape::Noop))
                    .collect();
                for ((card, &place), shadow) in cards.iter().zip(&places).zip(shadows) {
                    let hit = match card.shows {
                        Shows::Progress(fraction) => {
                            card.paint(ui, t, place, shadow, 1.0);
                            progress_bar(ui, t, card, place, fraction)
                        }
                        Shows::Toast(i) => {
                            let toast = &mut self.items[i];
                            let age = now - *toast.shown_at.get_or_insert(now);
                            let left = toast.ttl.as_secs_f64() - age;
                            let alpha = (age / FADE).min(left / FADE).clamp(0.0, 1.0);
                            card.paint(ui, t, place, shadow, alpha as f32);
                            folder_clicked(ui, place, i, toast)
                        }
                    };
                    clicked = clicked.take().or(hit);
                }
            });
        clicked
    }
}

/// Where notifications of these `heights` are on `screen`, the one nearest to the edge first: up
/// from the bottom-right corner, or down from the top centre while the app window is open, with its
/// page over `page`. Where the window leaves them no room above it they lie over the top of the
/// page, and never on the controls below it. Those that find no room are left out, but never the
/// first.
fn stack(heights: &[f32], screen: Rect, page: Option<Rect>, t: &PanelTheme) -> Vec<Rect> {
    let gap = t.px(GAP_M);
    let width = t.px(WIDTH);
    let far = t.px(GAP_XL);
    // Their left edge, the room between the edge and the first, and the height that all have.
    let (left, margin, room) = match page {
        None => {
            let left = screen.right() - far - width;
            (left, far, screen.height() - 2.0 * far)
        }
        Some(page) => {
            let above = page.top() - screen.top() >= t.px(ROOM_ABOVE);
            let margin = if above { far } else { t.px(GAP_S) };
            let end = page.bottom() - t.px(GAP_S);
            let left = screen.center().x - width / 2.0;
            (left, margin, end - screen.top() - margin)
        }
    };
    let mut used = 0.0;
    let mut places = vec![];
    for &height in heights {
        if !places.is_empty() && used + height > room {
            break;
        }
        let top = if page.is_some() {
            screen.top() + margin + used
        } else {
            screen.bottom() - margin - used - height
        };
        let corner = Pos2::new(left, top);
        places.push(Rect::from_min_size(corner, Vec2::new(width, height)).round_ui());
        used += height + gap;
    }
    places
}

/// What a card is for.
enum Shows {
    /// The toast with this index.
    Toast(usize),
    /// The running export, as far along as this.
    Progress(f32),
}

/// A notification with its texts laid out.
struct Card {
    shows: Shows,
    texts: Vec<Arc<Galley>>,
}

impl Card {
    fn toast(ctx: &Context, t: &PanelTheme, index: usize, toast: &Toast) -> Self {
        let width = t.px(WIDTH - 2.0 * GAP_L);
        let small = |text: &Option<String>, color| {
            let text = text.as_ref()?;
            Some(lay_out(ctx, text, small_font(t), color, width))
        };
        let title = lay_out(ctx, &toast.title, control_font(t), t.heading, width);
        let others = [
            small(&toast.detail, t.muted),
            small(&toast.warning, t.warning),
        ];
        Self {
            shows: Shows::Toast(index),
            texts: std::iter::once(title)
                .chain(others.into_iter().flatten())
                .collect(),
        }
    }

    fn progress(ctx: &Context, t: &PanelTheme, p: &Progress) -> Self {
        let width = t.px(WIDTH - 2.0 * GAP_L);
        // The title leaves room for the cancel button.
        let line = width - t.px(CONTROL_HEIGHT);
        let mut texts = vec![lay_out(ctx, &p.title, control_font(t), t.heading, line)];
        if p.queued > 0 {
            let queued = format!("Queued: {} more", p.queued);
            texts.push(lay_out(ctx, &queued, small_font(t), t.muted, width));
        }
        Self {
            shows: Shows::Progress(p.fraction),
            texts,
        }
    }

    fn height(&self, t: &PanelTheme) -> f32 {
        let gap = t.px(GAP_S);
        let texts = self.texts.iter().map(|text| text.size().y + gap);
        let bar = match self.shows {
            Shows::Toast(_) => 0.0,
            Shows::Progress(_) => t.px(BAR) + gap,
        };
        texts.sum::<f32>() + bar - gap + 2.0 * t.px(GAP_M)
    }

    /// Paints the card over `place`, opaque and with a shadow at `under` because it lies over the
    /// layout and dialogs, and its texts, which can be selected.
    fn paint(&self, ui: &mut Ui, t: &PanelTheme, place: Rect, under: ShapeIdx, alpha: f32) {
        let inner = inner(t, place);
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.multiply_opacity(alpha);
            ui.spacing_mut().item_spacing.y = t.px(GAP_S);
            let radius = t.px(CARD_RADIUS);
            let [dark, light] = SHADOW;
            let shadow = shadow(t, 8.0, 32.0, lerp(dark, light, t.light) as u8);
            ui.painter().set(under, shadow.as_shape(place, radius));
            ui.painter().extend(raised(t, place, radius, t.card));
            for text in &self.texts {
                ui.add(Label::new(Arc::clone(text)));
            }
        });
    }
}

/// The part of a card over `place` that has its contents.
fn inner(t: &PanelTheme, place: Rect) -> Rect {
    place.shrink2(Vec2::new(t.px(GAP_L), t.px(GAP_M)))
}

fn lay_out(ctx: &Context, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple(text.to_owned(), font, color, width);
    job.wrap.max_rows = LINES;
    ctx.fonts_mut(|fonts| fonts.layout_job(job))
}

/// Takes the click on the toast with this `index` over `place`, if there is a folder to open.
fn folder_clicked(ui: &Ui, place: Rect, index: usize, toast: &Toast) -> Option<Clicked> {
    let folder = toast.open.as_ref()?;
    let id = Id::unique("toast").with(index);
    let click = ui
        .interact(place, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    click.clicked().then(|| Clicked::Open(folder.clone()))
}

/// Draws the bar of the export's `card` over `place`, and its cancel button.
fn progress_bar(
    ui: &Ui,
    t: &PanelTheme,
    card: &Card,
    place: Rect,
    fraction: f32,
) -> Option<Clicked> {
    let inner = inner(t, place);
    let bar = inner.with_min_y(inner.bottom() - t.px(BAR));
    let painter = ui.painter();
    painter.rect_filled(bar, bar.height() / 2.0, t.layer(30));
    let mut done = bar;
    done.set_width(bar.width() * fraction.clamp(0.0, 1.0));
    painter.rect_filled(done, bar.height() / 2.0, t.accent);

    // Level with the title's first line, its cross on the right edge of the text.
    let row = card.texts[0].rows[0].height();
    let center = inner.right_top() + Vec2::new(-row, row) / 2.0;
    let button = Rect::from_center_size(center, Vec2::splat(t.px(CONTROL_HEIGHT)));
    let id = Id::unique(CANCEL);
    let cancel = kit::icon_button(ui, t, button, id, Icon::Cross, false, true);
    let cancel = cancel.on_hover_text("Cancel export");
    cancel.clicked().then_some(Clicked::Cancel)
}

/// The command that opens a folder or an address in the program the desktop has for it.
fn opener(target: &OsStr) -> Command {
    let mut command = Command::new("xdg-open");
    command
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// Opens a folder in the file manager, or an address in the browser, without waiting for it.
pub fn open_on_desktop(target: impl AsRef<OsStr>) {
    let target = target.as_ref();
    match opener(target).spawn() {
        // Reap the child in the background so it doesn't linger as a zombie.
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => log::warn!("failed to open {}: {e}", target.to_string_lossy()),
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, PointerButton, RawInput};

    use super::super::window::{placement, Placement};
    use super::*;

    const SCREENS: [[f32; 2]; 6] = [
        [640.0, 480.0],
        [909.0, 998.0],
        [1280.0, 720.0],
        [1920.0, 1080.0],
        [1080.0, 1920.0],
        [3840.0, 2160.0],
    ];
    const LONG: Duration = Duration::from_secs(600);

    fn whole(screen: Vec2) -> Rect {
        Rect::from_min_size(Pos2::ZERO, screen)
    }

    /// The app window when Encore's own has the size `screen`.
    fn app_window(screen: Vec2) -> Placement {
        let t = PanelTheme::new(None, false, screen);
        placement(whole(screen), t.scale, None)
    }

    /// Toasts in an egui context without a screen.
    struct Bench {
        ctx: Context,
        t: PanelTheme,
        screen: Vec2,
        time: f64,
        toasts: Toasts,
        progress: Option<Progress>,
        page: Option<Rect>,
        clicked: Option<Clicked>,
    }

    impl Bench {
        fn new(screen: impl Into<Vec2>) -> Self {
            let ctx = Context::default();
            crate::ui::install_fonts(&ctx);
            let screen = screen.into();
            Self {
                ctx,
                t: PanelTheme::new(None, false, screen),
                screen,
                time: 0.0,
                toasts: Toasts::default(),
                progress: None,
                page: None,
                clicked: None,
            }
        }

        fn exporting(mut self) -> Self {
            self.progress = Some(Progress {
                title: "Exporting 9:16 (1/2)".into(),
                fraction: 0.4,
                queued: 1,
            });
            self
        }

        /// Runs a frame with `events` and returns the cards drawn, each with its opacity.
        fn frame(&mut self, events: Vec<Event>) -> Vec<(Rect, f32)> {
            self.time += 0.05;
            let input = RawInput {
                screen_rect: Some(whole(self.screen)),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let mut output = self.ctx.run_ui(input, |ui| {
                let ctx = ui.ctx().clone();
                let progress = self.progress.as_ref();
                self.clicked = self.toasts.show(&ctx, &self.t, self.page, progress);
            });
            output.textures_delta.clear();
            let mut cards = vec![];
            for shape in &output.shapes {
                let Shape::Rect(r) = &shape.shape else {
                    continue;
                };
                // The edge of a card, which is as large as the card.
                let edge = self.t.edge(self.t.card);
                let wide = (r.rect.width() - self.t.px(WIDTH)).abs() < 0.1;
                let shown = f32::from(r.fill.a()) / 255.0;
                let same = |i: usize| {
                    let expected = f32::from(edge[i]) * shown;
                    (f32::from(r.fill[i]) - expected).abs() < 1.5
                };
                if wide && r.blur_width == 0.0 && (0..3).all(same) {
                    // The face lies on it, 1 lower.
                    if cards.last().is_none_or(|(card, _): &(Rect, f32)| {
                        (card.bottom() - r.rect.bottom()).abs() > 0.1
                    }) {
                        cards.push((r.rect, shown));
                    }
                }
            }
            cards
        }

        /// The cards once all have faded in.
        fn settled(&mut self) -> Vec<Rect> {
            for _ in 0..12 {
                self.frame(vec![]);
            }
            let cards = self.frame(vec![]);
            assert!(cards.iter().all(|(_, shown)| *shown == 1.0), "{cards:?}");
            cards.into_iter().map(|(card, _)| card).collect()
        }

        fn push(&mut self, count: usize) {
            for i in 0..count {
                let toast = Toast::new(format!("Saved: clip {i}"), LONG);
                let toast = toast.detail("Click to open the folder");
                self.toasts
                    .push(toast.warning(Some("No audio: file not found".into())));
            }
        }
    }

    #[test]
    fn toasts_are_at_the_bottom_right_with_the_window_closed() {
        for screen in SCREENS {
            for count in 1..=3 {
                let mut b = Bench::new(screen).exporting();
                b.push(count - 1);
                let cards = b.settled();
                assert_eq!(cards.len(), count, "{screen:?}");
                let corner = b.screen.to_pos2() - Vec2::splat(b.t.px(GAP_XL));
                assert!((cards[0].max - corner).length() < 0.1, "{cards:?}");
                for pair in cards.windows(2) {
                    let gap = pair[0].top() - pair[1].bottom();
                    assert!((gap - b.t.px(GAP_M)).abs() < 0.2, "{pair:?}");
                    assert_eq!(pair[0].right(), pair[1].right());
                }
            }
        }
    }

    #[test]
    fn toasts_are_at_the_top_centre_and_clear_of_the_controls_with_the_window_open() {
        let sizes = SCREENS.into_iter().chain([[860.0, 998.0], [981.0, 998.0]]);
        for screen in sizes {
            for count in [1, 2, 3, 6, 12, 30] {
                let mut b = Bench::new(screen).exporting();
                let window = app_window(b.screen);
                b.page = Some(window.page);
                b.push(count - 1);
                let cards = b.settled();
                let end = window.page.bottom();
                for card in &cards {
                    let off = card.center().x - b.screen.x / 2.0;
                    assert!(off.abs() < 0.6, "{card:?}");
                    assert!(card.bottom() <= end, "{screen:?} {count} {card:?}");
                    assert!(card.bottom() < window.controls.top(), "{card:?}");
                    assert!(!card.intersects(window.sidebar), "{card:?}");
                    assert!(whole(b.screen).contains_rect(*card), "{card:?}");
                }
                for pair in cards.windows(2) {
                    let gap = pair[1].top() - pair[0].bottom();
                    assert!((gap - b.t.px(GAP_M)).abs() < 0.2, "{pair:?}");
                }
                // Only those that find no room are missing.
                let last = cards[cards.len() - 1];
                let next = last.bottom() + b.t.px(GAP_M) + last.height();
                assert!(cards.len() == count || next + b.t.px(GAP_S) > end - 1.0);
                assert!(cards.len() >= count.min(2), "{screen:?} {count}");
            }
        }
    }

    #[test]
    fn a_toast_is_above_the_window_where_there_is_room() {
        for screen in SCREENS {
            let mut b = Bench::new(screen);
            let window = app_window(b.screen);
            b.page = Some(window.page);
            b.toasts.push(Toast::new("Display font: Figtree", LONG));
            let card = b.settled()[0];
            if screen[1] >= 1080.0 {
                assert!(
                    card.bottom() + b.t.px(GAP_S) <= window.page.top(),
                    "{screen:?}"
                );
            } else {
                // Else it covers no more than the first line of the page.
                assert!(
                    card.bottom() < window.page.top() + b.t.px(56.0),
                    "{screen:?}"
                );
            }
        }
    }

    #[test]
    fn a_toast_without_room_waits_until_there_is_some() {
        let mut b = Bench::new([640.0, 480.0]);
        b.page = Some(app_window(b.screen).page);
        b.push(8);
        let fit = b.settled().len();
        assert!((2..8).contains(&fit), "{fit}");
        let waiting = |b: &Bench| {
            let toasts = b.toasts.items.iter();
            toasts.filter(|t| t.shown_at.is_none()).count()
        };
        // The oldest wait, and their time has not begun.
        assert_eq!(waiting(&b), 8 - fit);
        assert!(b.toasts.items[0].shown_at.is_none());
        b.toasts.items.truncate(8 - fit);
        assert_eq!(b.settled().len(), (8 - fit).min(fit));
    }

    #[test]
    fn long_texts_leave_the_controls_free() {
        let mut b = Bench::new([640.0, 480.0]).exporting();
        let window = app_window(b.screen);
        b.page = Some(window.page);
        let text = "The encoder stopped before the end of the clip. ".repeat(40);
        let toast = Toast::new(text.clone(), LONG).warning(Some(text));
        b.toasts.push(toast);
        let cards = b.settled();
        assert_eq!(cards.len(), 2);
        assert!(cards[1].bottom() < window.controls.top(), "{cards:?}");
    }

    #[test]
    fn toasts_fade_from_one_place_to_the_other() {
        let mut b = Bench::new([1920.0, 1080.0]);
        b.push(1);
        let corner = b.settled()[0];
        let page = Some(app_window(b.screen).page);
        b.page = page;
        let above = b.settled()[0];
        for (opens, from, to) in [(false, above, corner), (true, corner, above)] {
            b.page = page.filter(|_| opens);
            let frames: Vec<_> = (0..12).map(|_| b.frame(vec![])[0]).collect();
            let moved = frames.iter().position(|(card, _)| *card != from);
            let moved = moved.expect("it moves");
            // In one step, while it can hardly be seen.
            assert!(frames[moved..].iter().all(|(card, _)| *card == to));
            assert!(
                frames[moved - 1].1 < 0.35 && frames[moved].1 < 0.35,
                "{frames:?}"
            );
            assert_eq!(frames[11], (to, 1.0));
        }
    }

    #[test]
    fn the_first_toast_starts_in_its_place() {
        let mut b = Bench::new([1920.0, 1080.0]);
        assert!(b.settled().is_empty());
        b.page = Some(app_window(b.screen).page);
        assert!(b.settled().is_empty());
        b.push(1);
        for _ in 0..12 {
            for (card, _) in b.frame(vec![]) {
                assert_eq!(card.top(), b.t.px(GAP_XL));
            }
        }
    }

    /// Clicks at `offset` from the middle of the cancel button in a window of size `window`, and
    /// returns whether that cancelled the export.
    fn cancels(window: Vec2, offset: Vec2) -> bool {
        let mut b = Bench::new(window).exporting();
        b.toasts.push(Toast::new("Saved: a clip", LONG));
        for _ in 0..3 {
            b.frame(vec![]);
            assert_eq!(b.clicked, None, "cancelled without a click");
        }
        let button = b.ctx.read_response(Id::unique(CANCEL)).expect("button");
        assert!(whole(window).contains_rect(button.rect));
        let pos = button.rect.center() + offset;
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        for events in [vec![Event::PointerMoved(pos)], vec![press(true)]] {
            b.frame(events);
            assert_eq!(b.clicked, None);
        }
        b.frame(vec![press(false)]);
        let cancelled = b.clicked == Some(Clicked::Cancel);
        b.frame(vec![]);
        assert_eq!(b.clicked, None, "a click cancels once");
        cancelled
    }

    #[test]
    fn the_cancel_button_cancels_the_export() {
        for window in [Vec2::new(1920.0, 1080.0), Vec2::new(3840.0, 2160.0)] {
            assert!(cancels(window, Vec2::ZERO), "{window:?}");
            // The rest of the card does not.
            assert!(!cancels(window, Vec2::new(-window.x / 24.0, 0.0)));
        }
    }

    #[test]
    fn a_target_is_opened_as_one_argument() {
        for target in ["/videos/a b; c", "https://genius.com/a?b=$(c)&d"] {
            let command = opener(OsStr::new(target));
            assert_eq!(command.get_program(), "xdg-open");
            assert_eq!(command.get_args().collect::<Vec<_>>(), [target]);
        }
    }
}
