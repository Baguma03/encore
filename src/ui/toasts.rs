//! Small notification cards stacked in the bottom-right corner.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use egui::{Align2, CursorIcon, Frame, Id, Order, Rect, RichText, Sense, Ui, Vec2};

use super::kit::{
    self, control_font, muted, small_font, CARD_RADIUS, CONTROL_HEIGHT, GAP_L, GAP_M, GAP_S, GAP_XL,
};
use super::panel_theme::PanelTheme;
use super::scheme::mix;
use super::with_alpha;

/// Width of a notification without its outline.
const WIDTH: f32 = 320.0;
const FADE: f64 = 0.25;
/// Thickness of the progress bar.
const BAR: f32 = 3.0;
/// Id of the export's cancel button.
const CANCEL: &str = "export-cancel";
/// Weight of the heading colour in the outline, the rest being the card: enough to set a
/// notification off from a dialog under it.
const OUTLINE_WEIGHT: f32 = 0.16;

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

#[derive(Default)]
pub struct Toasts {
    items: Vec<Toast>,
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

    /// Draws the toasts and `progress` in the colours and at the scale of `theme`; returns true
    /// if the export's cancel button was clicked.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        theme: &PanelTheme,
        progress: Option<&Progress>,
    ) -> bool {
        theme.scope(ctx, || self.show_themed(ctx, theme, progress))
    }

    fn show_themed(
        &mut self,
        ctx: &egui::Context,
        t: &PanelTheme,
        progress: Option<&Progress>,
    ) -> bool {
        let now = ctx.input(|i| i.time);
        self.items.retain(|item| {
            item.shown_at
                .is_none_or(|at| now - at < item.ttl.as_secs_f64())
        });
        if self.items.is_empty() && progress.is_none() {
            return false;
        }

        let mut cancel = false;
        let mut open = None;
        egui::Area::new(Id::unique("toasts"))
            .order(Order::Tooltip)
            .anchor(Align2::RIGHT_BOTTOM, Vec2::splat(-t.px(GAP_XL)))
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_width(t.px(WIDTH));
                ui.spacing_mut().item_spacing = Vec2::splat(t.px(GAP_M));
                for (i, toast) in self.items.iter_mut().enumerate() {
                    let at = *toast.shown_at.get_or_insert(now);
                    let age = now - at;
                    let left = toast.ttl.as_secs_f64() - age;
                    let alpha = (age / FADE).min(left / FADE).clamp(0.0, 1.0) as f32;
                    let rect = ui
                        .scope(|ui| {
                            ui.multiply_opacity(alpha);
                            card(ui, t, |ui| {
                                ui.label(title(t, &toast.title));
                                if let Some(detail) = &toast.detail {
                                    ui.label(muted(t, detail, small_font(t)));
                                }
                                if let Some(warning) = &toast.warning {
                                    ui.label(
                                        RichText::new(warning).font(small_font(t)).color(t.warning),
                                    );
                                }
                            })
                        })
                        .inner;
                    if let Some(dir) = &toast.open {
                        let click = ui
                            .interact(rect, Id::unique("toast").with(i), Sense::click())
                            .on_hover_cursor(CursorIcon::PointingHand);
                        if click.clicked() {
                            open = Some(dir.clone());
                        }
                    }
                }
                if let Some(p) = progress {
                    cancel = progress_card(ui, t, p);
                }
            });

        if let Some(dir) = open {
            open_on_desktop(dir);
        }
        cancel
    }
}

/// Draws one notification, opaque because it lies over the layout and dialogs; returns its rect.
fn card(ui: &mut Ui, t: &PanelTheme, contents: impl FnOnce(&mut Ui)) -> Rect {
    let outline = mix(t.heading, t.card(), OUTLINE_WEIGHT);
    Frame::new()
        .fill(t.card())
        .stroke(kit::hairline(t, outline))
        .corner_radius(t.px(CARD_RADIUS))
        .inner_margin(kit::margin(t, GAP_L, GAP_M))
        .show(ui, |ui| {
            ui.set_width(t.px(WIDTH - 2.0 * GAP_L));
            ui.spacing_mut().item_spacing.y = t.px(GAP_S);
            contents(ui);
        })
        .response
        .rect
}

fn title(t: &PanelTheme, text: &str) -> RichText {
    RichText::new(text).font(control_font(t)).color(t.heading)
}

/// Progress card; returns true when its cancel button is clicked.
fn progress_card(ui: &mut Ui, t: &PanelTheme, p: &Progress) -> bool {
    let mut cancel = false;
    card(ui, t, |ui| {
        let line = ui
            .scope(|ui| {
                ui.set_max_width(ui.available_width() - t.px(CONTROL_HEIGHT));
                ui.label(title(t, &p.title))
            })
            .inner
            .rect;
        if p.queued > 0 {
            let queued = format!("Queued: {} more", p.queued);
            ui.label(muted(t, &queued, small_font(t)));
        }
        let size = Vec2::new(ui.available_width(), t.px(BAR));
        let (bar, _) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(bar, bar.height() / 2.0, t.layer(30));
        let mut done = bar;
        done.set_width(bar.width() * p.fraction.clamp(0.0, 1.0));
        painter.rect_filled(done, bar.height() / 2.0, with_alpha(t.accent, 0.9));

        // Level with the title's first line, its cross on the right edge of the text.
        let side = t.px(CONTROL_HEIGHT);
        let row = control_font(t).size;
        let center = Vec2::new(bar.right() - row / 2.0, line.top() + row * 0.6);
        let close = Rect::from_center_size(center.to_pos2(), Vec2::splat(side));
        let id = Id::unique(CANCEL);
        cancel = kit::icon_button(ui, t, close, id, &kit::paint_cross, false, true)
            .on_hover_text("Cancel export")
            .clicked();
    });
    cancel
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
pub(super) fn open_on_desktop(target: impl AsRef<OsStr>) {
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
    use egui::{Event, PointerButton, Pos2, RawInput};

    use super::*;

    /// Clicks at `offset` from the middle of the cancel button in a window of size `window`, and
    /// returns whether that cancelled the export.
    fn cancels(window: Vec2, offset: Vec2) -> bool {
        let ctx = egui::Context::default();
        crate::ui::install_fonts(&ctx);
        let theme = PanelTheme::new(&Default::default(), true, window);
        let mut toasts = Toasts::default();
        toasts.push(Toast::new("Saved: a clip", Duration::from_secs(60)));
        let progress = Progress {
            title: "Exporting 9:16 (1/2)".into(),
            fraction: 0.4,
            queued: 1,
        };
        let mut time = 0.0;
        let mut frame = |events| {
            time += 0.1;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, window)),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut cancelled = false;
            let mut output = ctx.run_ui(input, |ui| {
                let ctx = ui.ctx().clone();
                cancelled |= toasts.show(&ctx, &theme, Some(&progress));
            });
            output.textures_delta.clear();
            cancelled
        };
        for _ in 0..3 {
            assert!(!frame(vec![]), "cancelled without a click");
        }
        let button = ctx.read_response(Id::unique(CANCEL)).expect("button").rect;
        assert!(Rect::from_min_size(Pos2::ZERO, window).contains_rect(button));
        let pos = button.center() + offset;
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        assert!(!frame(vec![Event::PointerMoved(pos)]));
        assert!(!frame(vec![press(true)]));
        let cancelled = frame(vec![press(false)]);
        assert!(!frame(vec![]), "a click cancels once");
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
