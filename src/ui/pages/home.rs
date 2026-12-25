//! The Home page: the covers of the current song and of those around it.

mod carousel;

use egui::{Ui, Vec2};

use super::{Choice, Env, Page};
use crate::config::Source;
use crate::ui::kit::{empty_state, Icon};
use crate::ui::panel_theme::PanelTheme;

pub use carousel::{forget, Under};

/// Name of the player followed, from its label such as `MPRIS: spotify`.
fn player_name(source: &str) -> String {
    let Some(bus) = source.strip_prefix("MPRIS: ") else {
        return source.to_owned();
    };
    // What comes after a dot tells several windows of the same app apart.
    let mut name = bus.split('.').next().unwrap_or(bus).chars();
    let first = name.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + name.as_str()
}

/// What Encore waits for while there is no song, and what to do about it.
fn waiting(env: &Env<'_>) -> (String, String) {
    let config = env.config;
    if env.player.connected {
        let player = env.player.source.as_deref().map(player_name);
        let player = player.unwrap_or_else(|| "the player".to_owned());
        return (
            "Nothing is playing".to_owned(),
            format!("Start a song in {player} and it shows up here."),
        );
    }
    let app = config.mpris_player.as_deref();
    let some_app = "an app that has media controls, such as a browser or Spotify";
    match (config.source, app) {
        (Source::Mpd, _) => (
            "Waiting for MPD".to_owned(),
            "Encore connects as soon as MPD answers. The address it tries is under About."
                .to_owned(),
        ),
        (Source::Mpris, Some(app)) => (
            format!("Waiting for {app}"),
            "Play a song there and it shows up here.".to_owned(),
        ),
        (Source::Mpris, None) => (
            "Waiting for a player".to_owned(),
            format!("Play a song in {some_app}."),
        ),
        (Source::Auto, app) => (
            "Waiting for a player".to_owned(),
            format!("Start MPD, or play a song in {}.", app.unwrap_or(some_app)),
        ),
    }
}

/// How many cards a page with this many `columns` has room for on each side of the current song.
fn beside(columns: usize) -> usize {
    columns.min(2)
}

/// The side of the largest cover beside the current one, in a page with this `room` and `columns`.
pub fn side_cover(t: &PanelTheme, room: Vec2, columns: usize) -> f32 {
    carousel::side_cover(t, room, beside(columns))
}

/// The places and rects of the cards in `room`, from the left to the right.
#[cfg(test)]
pub fn cards(t: &PanelTheme, room: egui::Rect, columns: usize) -> Vec<(i32, egui::Rect)> {
    carousel::cards(t, room, beside(columns))
}

/// Draws the page on the panel `under` it, in the width that `ui` has and a room `height` high, in
/// `columns` one or two, and returns what is chosen.
pub fn show(
    ui: &mut Ui,
    t: &PanelTheme,
    under: Under<'_>,
    env: &Env<'_>,
    height: f32,
    columns: usize,
) -> Option<Choice> {
    let Some(song) = &env.player.current else {
        forget(ui.ctx());
        let (title, hint) = waiting(env);
        let about = (!env.player.connected).then_some("Open About");
        let clicked = empty_state(ui, t, height, Icon::Song, &title, &hint, about);
        return clicked.then_some(Choice::Page(Page::About));
    };
    let clicked = carousel::show(ui, t, under, song, env, height, beside(columns));
    clicked.map(Choice::PlaySong)
}
