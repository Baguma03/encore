//! The navigation of the app window: its pages at the top, and what concerns Encore's own window at
//! the bottom.

use egui::{Ui, Vec2};

use super::Choice;
use crate::ui::kit::{nav_item, Icon, NavItem, GAP_M, GAP_S, NAV_HEIGHT, NAV_LOW};
use crate::ui::pages::{Env, Page};
use crate::ui::panel_theme::PanelTheme;

/// Width with labels, and with icons alone.
pub const WIDTH: f32 = 200.0;
pub const ICONS_WIDTH: f32 = 64.0;
/// Below the pages: fullscreen and quitting.
const ACTIONS: usize = 2;
/// Gap between two low entries.
const LOW_GAP: f32 = GAP_S / 2.0;

/// Height of an entry and the gap to the next in a panel that has a room `height` high for them.
/// They are lower where they would not fit.
pub(super) fn entries(t: &PanelTheme, height: f32) -> [f32; 2] {
    let count = (Page::ALL.len() + ACTIONS) as f32;
    let [entry, gap] = [NAV_HEIGHT, GAP_S].map(|v| t.px(v));
    if count * (entry + gap) - gap <= height {
        [NAV_HEIGHT, GAP_S]
    } else {
        [NAV_LOW, LOW_GAP]
    }
}

/// Draws the navigation over the whole of `ui`, with `page` marked as the one showing, and returns
/// what is clicked.
pub fn show(ui: &mut Ui, t: &PanelTheme, page: Page, icons: bool, env: &Env<'_>) -> Option<Choice> {
    let mut choice = None;
    let place = ui.max_rect().shrink(t.px(GAP_M));
    let [height, gap] = entries(t, place.height());
    let gap = t.px(gap);
    let song = env.player.current.is_some();
    ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(gap);
        for entry in Page::ALL {
            let item = NavItem {
                icon: entry.icon(),
                label: entry.title(),
                on: entry == page,
                blocked: entry.blocked(song),
                icon_only: icons,
                height,
            };
            if nav_item(ui, t, &item).clicked() {
                choice = Some(Choice::Page(entry));
            }
        }

        let fullscreen = if env.fullscreen {
            (Icon::LeaveFullscreen, "Leave fullscreen")
        } else {
            (Icon::Fullscreen, "Fullscreen")
        };
        let actions: [_; ACTIONS] = [
            (fullscreen, Choice::Fullscreen),
            ((Icon::Quit, "Quit Encore"), Choice::Quit),
        ];
        let used = actions.len() as f32 * (t.px(height) + gap) - gap;
        ui.add_space((ui.available_height() - used).max(0.0));
        for ((icon, label), action) in actions {
            let item = NavItem {
                icon,
                label,
                on: false,
                blocked: None,
                icon_only: icons,
                height,
            };
            if nav_item(ui, t, &item).clicked() {
                choice = Some(action);
            }
        }
    });
    choice
}
