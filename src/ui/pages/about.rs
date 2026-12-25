//! The About page: the version, and the facts that explain what Encore shows and where it gets it
//! from.

use egui::{Label, RichText, Sense, Ui, Vec2};
use encore::lyrics::{Lyrics, LyricsState};

use super::Env;
use crate::config::{Config, Source};
use crate::player::PlayState;
use crate::ui::kit::{
    beside_icons, colour_logo_size, fact, fact_height, lead_font, lead_line_font,
    paint_colour_logo, section, section_gaps, section_height, text_width, Icon, COLUMN_GAP, GAP_L,
    GAP_S, PAGE_PAD,
};
use crate::ui::panel_theme::PanelTheme;

/// Height of the logo, about that of the name and the version beside it.
const LOGO: f32 = 64.0;

/// A heading and the facts below it, each a label and its value.
struct Group {
    icon: Icon,
    title: &'static str,
    facts: Vec<(&'static str, String)>,
}

impl Group {
    /// Height of the group in a column `width` wide.
    fn height(&self, ui: &Ui, t: &PanelTheme, width: f32) -> f32 {
        let width = text_width(t, width);
        let facts = self
            .facts
            .iter()
            .map(|(_, value)| fact_height(ui, t, value, width));
        section_height(t) + facts.sum::<f32>()
    }

    fn show(&self, ui: &mut Ui, t: &PanelTheme) {
        section(ui, t, self.icon, self.title);
        beside_icons(ui, t, |ui| {
            for (label, value) in &self.facts {
                fact(ui, t, label, value);
            }
        });
    }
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
        (Icon::Window, "Window", shown),
        (Icon::Song, "Now playing", playing),
        (Icon::Setup, "Setup", setup),
    ]
    .map(|(icon, title, facts)| Group { icon, title, facts })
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
    ui.add_space(t.px(PAGE_PAD));
}

/// Draws the page in the width that `ui` has and a room `height` high, in `columns` one or two.
pub fn show(ui: &mut Ui, t: &PanelTheme, env: &Env<'_>, height: f32, columns: usize) {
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
    let top = ui.cursor().top();
    name(ui, t);
    let room = height - (ui.cursor().top() - top);
    if columns == 1 {
        let groups = [shown, playing, setup];
        let width = ui.available_width();
        let heights = groups.each_ref().map(|group| group.height(ui, t, width));
        let [gap] = section_gaps(t, room, [&heights]);
        for (i, group) in groups.iter().enumerate() {
            if i > 0 {
                ui.add_space(gap);
            }
            group.show(ui, t);
        }
        return;
    }
    ui.spacing_mut().item_spacing.x = t.px(COLUMN_GAP);
    ui.columns_const(|[left, right]| {
        let width = left.available_width();
        let [first, second, other] =
            [&shown, &setup, &playing].map(|group| group.height(left, t, width));
        let [gap, _] = section_gaps(t, room, [&[first, second], &[other]]);
        shown.show(left, t);
        left.add_space(gap);
        setup.show(left, t);
        playing.show(right, t);
    });
}
