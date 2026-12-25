//! The About page: the version, and the facts that explain what Encore shows and where it gets it
//! from.

use egui::{Label, RichText, Sense, Ui, Vec2};
use encore::lyrics::{Lyrics, LyricsState};

use super::Env;
use crate::config::{Config, Source};
use crate::player::PlayState;
use crate::ui::kit::{
    card, colour_logo_size, fact, heading, lead_font, lead_line_font, paint_colour_logo, GAP_L,
    GAP_M, GAP_S, GAP_XL,
};
use crate::ui::panel_theme::PanelTheme;

/// Height of the logo, about that of the name and the version beside it.
const LOGO: f32 = 64.0;

/// A heading and the facts below it, each a label and its value.
struct Group {
    title: &'static str,
    facts: Vec<(&'static str, String)>,
}

/// The host of `host`, which can have a password in front of it, as in `password@host`.
fn host_part(host: &str) -> &str {
    host.rsplit('@').next().unwrap_or(host)
}

fn on_off(on: bool) -> String {
    if on { "On" } else { "Off" }.to_owned()
}

fn lyrics_fact(lyrics: &LyricsState) -> String {
    let lines = |kind: &str, n: usize| {
        let s = if n == 1 { "" } else { "s" };
        format!("{n} {kind} line{s}")
    };
    match lyrics {
        LyricsState::Loading => "Searching".to_owned(),
        LyricsState::NotFound => "Not found".to_owned(),
        LyricsState::Found(found) => match found.as_ref() {
            Lyrics::Synced(all) => lines("synced", all.len()),
            Lyrics::Plain(all) => lines("plain", all.len()),
        },
    }
}

fn source_fact(config: &Config) -> String {
    let source = match config.source {
        Source::Auto => "Automatic",
        Source::Mpd => "MPD",
        Source::Mpris => "MPRIS",
    };
    match &config.mpris_player {
        Some(player) if config.source != Source::Mpd => format!("{source}, player \"{player}\""),
        _ => source.to_owned(),
    }
}

/// Everything on the page, for a window of the size `window` that is drawn `fps` times a second.
fn groups(env: &Env<'_>, window: Vec2, fps: f32) -> [Group; 3] {
    let shown = vec![
        ("Size", format!("{:.0} × {:.0}", window.x, window.y)),
        ("Fullscreen", on_off(env.fullscreen)),
        ("Frame rate", format!("{fps:.0} fps")),
        ("Layout", env.layout.name.to_owned()),
        ("Display font", env.font.to_owned()),
    ];

    let player = env.player;
    let state = match player.state {
        PlayState::Playing => "Playing",
        PlayState::Paused => "Paused",
        PlayState::Stopped => "Stopped",
    };
    let songs = match player.queue_len {
        1 => "1 song".to_owned(),
        n => format!("{n} songs"),
    };
    let following = player.source.as_deref().unwrap_or("No player");
    let mut playing = vec![
        ("Following", following.to_owned()),
        ("State", state.to_owned()),
        ("Queue", songs),
    ];
    if let Some(song) = &player.current {
        let lyrics = env.lyrics.map_or_else(|| on_off(false), lyrics_fact);
        playing.push(("Lyrics", lyrics));
        if !song.album.is_empty() {
            playing.push(("Album", song.album.clone()));
        }
        playing.push(("Song file", song.file.clone()));
    }
    // A cover inside the song's own file needs no path of its own.
    let song_file = player.current.as_ref().map(|song| song.file.as_str());
    if let Some(file) = env.art_file.filter(|file| Some(*file) != song_file) {
        playing.push(("Art file", file.to_owned()));
    }

    let config = env.config;
    let mut setup = vec![("Source", source_fact(config))];
    if config.source != Source::Mpris {
        let host = host_part(&config.mpd_host);
        setup.push(("MPD", format!("{host}:{}", config.mpd_port)));
    }
    if let Some(dir) = &config.music_dir {
        setup.push(("Music folder", dir.display().to_string()));
    }
    setup.push(("Online lyrics", on_off(config.lyrics_online)));

    [
        ("Window", shown),
        ("Now playing", playing),
        ("Setup", setup),
    ]
    .map(|(title, facts)| Group { title, facts })
}

/// The logo, with the name and the version beside it.
fn name(ui: &mut Ui, t: &PanelTheme) {
    let size = colour_logo_size(t.px(LOGO));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = t.px(GAP_L);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        paint_colour_logo(ui.painter(), t, rect);
        ui.vertical(|ui| {
            let version = concat!("Version ", env!("CARGO_PKG_VERSION"));
            let name = RichText::new("Encore").font(lead_font(t)).color(t.heading);
            ui.add(Label::new(name).selectable(false));
            ui.add_space(t.px(GAP_S));
            let version = RichText::new(version).font(lead_line_font(t));
            ui.label(version.color(t.body));
        });
    });
    ui.add_space(t.px(GAP_XL));
}

/// Draws the page in the width that `ui` has, in `columns` one or two.
pub fn show(ui: &mut Ui, t: &PanelTheme, env: &Env<'_>, columns: usize) {
    let window = ui.ctx().content_rect().size();
    // Counts the frames that something else asks for; the page asks for none.
    let fps = ui.input(|i| {
        if i.stable_dt > 0.0 {
            1.0 / i.stable_dt
        } else {
            0.0
        }
    });
    let [shown, playing, setup] = groups(env, window, fps);
    ui.spacing_mut().item_spacing.y = 0.0;
    name(ui, t);
    ui.spacing_mut().item_spacing.y = t.px(GAP_M);
    let draw = |ui: &mut Ui, group: &Group, bottom| {
        card(ui, t, bottom, |ui| {
            heading(ui, t, group.title);
            for (label, value) in &group.facts {
                fact(ui, t, label, value);
            }
        });
    };
    if columns == 1 {
        for group in [&shown, &playing, &setup] {
            draw(ui, group, None);
        }
        return;
    }
    ui.spacing_mut().item_spacing.x = t.px(GAP_L);
    ui.columns_const(|[left, right]| {
        draw(left, &shown, None);
        draw(left, &setup, None);
        draw(right, &playing, Some(left.min_rect().bottom()));
    });
}
