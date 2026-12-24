//! The sidebar of the app window: its pages at the top, and what concerns Encore's own window at
//! the bottom.

use egui::{Ui, Vec2};

use super::Choice;
use crate::ui::kit::{nav_item, Emphasis, Icon, NavItem, GAP_M, GAP_S, NAV_HEIGHT};
use crate::ui::pages::{Env, Page};
use crate::ui::panel_theme::PanelTheme;

/// Width with labels, and with icons alone.
pub const WIDTH: f32 = 200.0;
pub const ICONS_WIDTH: f32 = 64.0;

/// Draws the sidebar over the whole of `ui`, with `page` marked as the one showing, and returns
/// what is clicked.
pub fn show(ui: &mut Ui, t: &PanelTheme, page: Page, icons: bool, env: &Env<'_>) -> Option<Choice> {
    let mut choice = None;
    let place = ui.max_rect().shrink(t.px(GAP_M));
    let gap = t.px(GAP_S);
    let song = env.player.current.is_some();
    ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(gap);
        for entry in Page::ALL {
            let item = NavItem {
                icon: entry.icon(),
                label: entry.title(),
                emphasis: if entry == page {
                    Emphasis::Primary
                } else {
                    Emphasis::Secondary
                },
                blocked: entry.blocked(song),
                icon_only: icons,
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
        let actions = [
            (fullscreen, Choice::Fullscreen),
            ((Icon::Quit, "Quit Encore"), Choice::Quit),
        ];
        let height = actions.len() as f32 * (t.px(NAV_HEIGHT) + gap) - gap;
        ui.add_space((ui.available_height() - height).max(0.0));
        for ((icon, label), action) in actions {
            let item = NavItem {
                icon,
                label,
                emphasis: Emphasis::Quiet,
                blocked: None,
                icon_only: icons,
            };
            if nav_item(ui, t, &item).clicked() {
                choice = Some(action);
            }
        }
    });
    choice
}
