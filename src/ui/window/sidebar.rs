//! The navigation of the app window: the logo at the top, which folds it to its icons and unfolds it,
//! the pages below, and what concerns Encore's own window at the bottom.

use egui::{Rect, Ui, UiBuilder, Vec2};

use super::Choice;
use crate::ui::kit::{
    logo_button, nav_item, Icon, NavItem, GAP_M, GAP_S, NAV_HEIGHT, NAV_LOW, NAV_MIDDLE,
};
use crate::ui::pages::{Env, Page};
use crate::ui::panel_theme::PanelTheme;

/// Width with labels, and with icons alone.
pub const WIDTH: f32 = 200.0;
pub const ICONS_WIDTH: f32 = 64.0;
/// Below the pages: fullscreen and quitting.
const ACTIONS: usize = 2;
/// Height of the logo's row, and the gap to the first page.
const LOGO: f32 = 48.0;
const LOGO_GAP: f32 = GAP_M;

/// The heights of the navigation's rows and the gaps below them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rows {
    pub logo: f32,
    pub logo_gap: f32,
    pub entry: f32,
    pub gap: f32,
}

impl Rows {
    /// Those of a panel that has a room `height` high for them. They are lower where they would not
    /// fit.
    pub fn of(t: &PanelTheme, height: f32) -> Self {
        let full = Self {
            logo: t.px(LOGO),
            logo_gap: t.px(LOGO_GAP),
            entry: t.px(NAV_HEIGHT),
            gap: t.px(GAP_S),
        };
        let count = (Page::ALL.len() + ACTIONS) as f32;
        if full.logo + full.logo_gap + count * (full.entry + full.gap) - full.gap <= height {
            return full;
        }
        let (entry, gap) = (t.px(NAV_LOW), t.px(GAP_S / 2.0));
        Self {
            logo: entry,
            logo_gap: gap,
            entry,
            gap,
        }
    }
}

/// How the navigation is drawn.
#[derive(Clone, Copy, Debug)]
pub struct Fold {
    /// Opacity of the names, 0 with icons alone.
    pub names: f32,
    /// What a click on the logo does, or `None` where the navigation has no room to unfold.
    pub does: Option<&'static str>,
}

/// What is clicked in the navigation.
pub enum Click {
    Choice(Choice),
    /// The logo, which folds or unfolds it.
    Fold,
}

/// Draws the navigation over the whole of `ui`, with `page` marked as the one showing, and returns
/// what is clicked.
pub fn show(ui: &mut Ui, t: &PanelTheme, page: Page, fold: Fold, env: &Env<'_>) -> Option<Click> {
    let mut click = None;
    let mut place = ui.max_rect().shrink(t.px(GAP_M));
    let rows = Rows::of(t, place.height());

    let row = Vec2::new(2.0 * t.px(NAV_MIDDLE), rows.logo);
    let logo = Rect::from_min_size(place.min, row);
    let id = ui.scope_id().with("logo");
    if logo_button(ui, t, logo, id, fold.does).clicked() {
        click = Some(Click::Fold);
    }

    place.min.y = logo.bottom() + rows.logo_gap;
    let song = env.player.current.is_some();
    ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(rows.gap);
        let mut entry = |ui: &mut Ui, icon, label, choice| {
            let (on, blocked) = match choice {
                Choice::Page(entry) => (entry == page, entry.blocked(song)),
                _ => (false, None),
            };
            let item = NavItem {
                icon,
                label,
                on,
                blocked,
                names: fold.names,
                height: rows.entry,
            };
            if nav_item(ui, t, &item).clicked() {
                click = Some(Click::Choice(choice));
            }
        };
        for page in Page::ALL {
            entry(ui, page.icon(), page.title(), Choice::Page(page));
        }

        let used = ACTIONS as f32 * (rows.entry + rows.gap) - rows.gap;
        ui.add_space((ui.available_height() - used).max(0.0));
        let (icon, label) = if env.fullscreen {
            (Icon::LeaveFullscreen, "Leave fullscreen")
        } else {
            (Icon::Fullscreen, "Fullscreen")
        };
        entry(ui, icon, label, Choice::Fullscreen);
        entry(ui, Icon::Quit, "Quit Encore", Choice::Quit);
    });
    click
}
