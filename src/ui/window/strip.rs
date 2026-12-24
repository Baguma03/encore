//! The playback strip across the bottom of the app window: the song, the transport and a seek bar,
//! the same on every page.

use std::sync::Arc;
use std::time::Duration;

use egui::emath::GuiRounding;
use egui::text::{LayoutJob, TextWrapping};
use egui::{Align2, Color32, FontId, Galley, Pos2, Rect, Sense, Ui, Vec2};

use crate::art::ArtTextures;
use crate::player::{Command, PlayState, PlayerState};
use crate::ui::kit::{
    control_font, icon_button, paint_cover, play_button, seek_bar, small_font, text_button, Icon,
    TimeText, CONTROL_HEIGHT, GAP_L, GAP_M, GAP_S, GAP_XL, ICON,
};
use crate::ui::panel_theme::PanelTheme;
use crate::ui::{clamp_seek, fmt_time, seek_target, SEEK_STEP, SYNC_STEP};

pub const HEIGHT: f32 = 56.0;
/// Widths of the strip from which on it has the title and artist, the cover, and the buttons that
/// seek by a step.
const TITLE_FROM: f32 = 723.0;
const COVER_FROM: f32 = 567.0;
const STEPS_FROM: f32 = 515.0;
/// Side of the cover, and of the play button.
const COVER: f32 = 40.0;
const PLAY: f32 = 40.0;
/// The least and the most width of the title and artist, and the share that they take of what a
/// strip has beyond [`TITLE_FROM`]. The seek bar has the rest.
const TITLE: f32 = 140.0;
const WIDE_TITLE: f32 = 280.0;
const TITLE_SHARE: f32 = 0.4;
/// Width of a button that seeks by a step.
const STEP: f32 = 40.0;
/// Height of such a button.
const STEP_HEIGHT: f32 = 26.0;
/// Between the title and the artist.
const LINE_GAP: f32 = 1.0;
/// The seek bar goes, and the times with it, when it would be shorter than this.
const MIN_BAR: f32 = 40.0;
/// What the elapsed time has room for; longer songs take more.
const TIME: &str = "00:00";
const NO_TIME: &str = "-:--";
const NOTHING: &str = "Nothing is playing";

/// What the strip shows besides the player's state.
#[derive(Clone, Copy, Default)]
pub struct Playing<'a> {
    /// Where the song is.
    pub position: Duration,
    /// The art shown for the song.
    pub cover: Option<&'a ArtTextures>,
}

/// Where the parts of the strip are.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Places {
    cover: Option<Rect>,
    title: Option<Rect>,
    previous: Rect,
    play: Rect,
    next: Rect,
    /// Back and forward.
    steps: Option<[Rect; 2]>,
    /// The elapsed time, the seek bar and the length.
    seek: Option<[Rect; 3]>,
}

impl Places {
    /// The parts that fit a strip over `rect`, whose times are as wide as `times`. In the `sync`
    /// mode the buttons that seek by a step are always there.
    fn of(rect: Rect, t: &PanelTheme, sync: bool, times: [f32; 2]) -> Self {
        let from = |width: f32| rect.width() >= t.px(width);
        let mut left = rect.left() + t.px(GAP_XL);
        if !from(COVER_FROM) {
            // The icon of the first button, not its unseen edge, is level with the page.
            left -= t.px((CONTROL_HEIGHT - ICON) / 2.0);
        }
        let mut take = |width: f32, height: f32, gap: f32| {
            let corner = Pos2::new(left, rect.center().y - height / 2.0).round_ui();
            left += width + t.px(gap);
            Rect::from_min_size(corner, Vec2::new(width, height))
        };
        let (cover, play, side) = (t.px(COVER), t.px(PLAY), t.px(CONTROL_HEIGHT));
        let cover = from(COVER_FROM).then(|| take(cover, cover, GAP_M));
        let title = from(TITLE_FROM).then(|| {
            let more = TITLE_SHARE * (rect.width() - t.px(TITLE_FROM));
            let width = (t.px(TITLE) + more).min(t.px(WIDE_TITLE)).floor();
            take(width, t.px(COVER), GAP_L)
        });
        let previous = take(side, side, GAP_S);
        let play = take(play, play, GAP_S);
        let next = take(side, side, GAP_M);
        let steps = (sync || from(STEPS_FROM)).then(|| {
            let (width, height) = (t.px(STEP), t.px(STEP_HEIGHT));
            [take(width, height, GAP_S), take(width, height, GAP_M)]
        });
        let [elapsed, length] = times;
        let elapsed = take(elapsed, side, GAP_M);
        let end = rect.right() - t.px(GAP_XL);
        let bar = end - length - t.px(GAP_M) - (elapsed.right() + t.px(GAP_M));
        let seek = (bar >= t.px(MIN_BAR))
            .then(|| [elapsed, take(bar, side, GAP_M), take(length, side, 0.0)]);
        Self {
            cover,
            title,
            previous,
            play,
            next,
            steps,
            seek,
        }
    }
}

/// Draws the strip over the whole of `ui` and returns what it asks of the player. Its two buttons
/// for a step seek by [`SEEK_STEP`], or in the `sync` mode, where the lyrics take the keys for the
/// song, by [`SYNC_STEP`].
pub fn show(
    ui: &mut Ui,
    t: &PanelTheme,
    player: &PlayerState,
    playing: &Playing<'_>,
    sync: bool,
) -> Option<Command> {
    let song = player.current.as_ref();
    let live = song.is_some();
    let duration = song.and_then(|song| song.duration);
    let length = duration.filter(|d| !d.is_zero());
    let total = length.map_or_else(|| NO_TIME.to_owned(), fmt_time);

    let time = |ui: &Ui, text: &str, color| TimeText::new(ui.painter(), t, text, color);
    let total = time(ui, &total, t.muted);
    let now = fmt_time(playing.position);
    let widest = [TIME, &now].map(|text| time(ui, text, t.muted).width());
    let elapsed_width = widest[0].max(widest[1]).max(total.width());
    let places = Places::of(ui.max_rect(), t, sync, [elapsed_width, total.width()]);

    if let Some(place) = places.cover {
        paint_cover(ui.painter(), t, place, playing.cover.filter(|_| live));
    }
    if let Some(place) = places.title {
        match song {
            Some(song) => titles(ui, t, place, &song.title, &song.artist),
            None => {
                let text = line(ui, NOTHING, small_font(t), t.muted, place.width());
                let at = Align2::LEFT_CENTER.align_size_within_rect(text.size(), place);
                ui.painter().galley(at.min, text, t.muted);
            }
        }
    }

    let id = |name: &str| ui.scope_id().with(name);
    // The tooltip: what a button does and its key, if the lyrics leave it that.
    let tip = |what: &str, key: Option<&str>| match key {
        _ if !live => NOTHING.to_owned(),
        Some(key) => format!("{what} ({key})"),
        None => what.to_owned(),
    };
    let own_key = |key| Some(key).filter(|_| !sync);
    let mut command = None;

    let skips = [
        (
            places.previous,
            Icon::Previous,
            "Previous song",
            "<",
            Command::Previous,
        ),
        (places.next, Icon::Next, "Next song", ">", Command::Next),
    ];
    for (place, icon, what, key, does) in skips {
        let button = icon_button(ui, t, place, id(what), icon, false, live);
        if button.on_hover_text(tip(what, own_key(key))).clicked() {
            command = Some(does);
        }
    }
    let on = player.state == PlayState::Playing;
    let button = play_button(ui, t, places.play, id("play"), on, live);
    let what = if on { "Pause" } else { "Play" };
    let key = if sync { "P" } else { "Space" };
    if button.on_hover_text(tip(what, Some(key))).clicked() {
        command = Some(Command::TogglePause);
    }
    let step = if sync { SYNC_STEP } else { SEEK_STEP };
    let secs = step.as_secs();
    let ways = [(false, "−", "Back", "←"), (true, "+", "Forward", "→")];
    for (place, (forward, sign, what, key)) in places.steps.into_iter().flatten().zip(ways) {
        let button = text_button(ui, t, place, id(what), &format!("{sign}{secs} s"), live);
        let what = format!("{what} {secs} seconds");
        if button.on_hover_text(tip(&what, Some(key))).clicked() {
            let to = seek_target(playing.position, step, forward, duration);
            command = Some(Command::SeekTo(to));
        }
    }

    if let Some([elapsed, bar, end]) = places.seek {
        let progress = length.map_or(0.0, |d| {
            (playing.position.as_secs_f32() / d.as_secs_f32()).clamp(0.0, 1.0)
        });
        let bar = seek_bar(ui, t, bar, id("seek"), progress, length.is_some());
        let target = |fraction: f32| length.map(|d| clamp_seek(d.mul_f32(fraction), duration));
        if let Some(to) = bar.seek.and_then(target) {
            command = Some(Command::SeekTo(to));
        }
        let held = bar.scrubbing || bar.seek.is_some();
        let (text, color) = match target(bar.shown).filter(|_| held) {
            Some(to) => (fmt_time(to), t.accent),
            None if live => (now, t.text),
            None => (NO_TIME.to_owned(), t.muted),
        };
        time(ui, &text, color).paint(ui.painter(), elapsed);
        total.paint(ui.painter(), end);
    }
    command
}

/// `text` on one line, cut off with an ellipsis at `width`.
fn line(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}

/// The title over the artist, both in full in a tooltip when one is cut off.
fn titles(ui: &Ui, t: &PanelTheme, place: Rect, title: &str, artist: &str) {
    let width = place.width();
    let mut lines = vec![line(ui, title, control_font(t), t.heading, width)];
    if !artist.is_empty() {
        lines.push(line(ui, artist, small_font(t), t.body, width));
    }
    let gap = t.px(LINE_GAP);
    let height = lines.iter().map(|l| l.size().y + gap).sum::<f32>() - gap;
    let cut = lines.iter().any(|l| l.elided);
    let mut top = (place.center().y - height / 2.0).round_ui();
    for text in lines {
        let below = text.size().y + gap;
        let at = Pos2::new(place.left(), top);
        ui.painter().galley(at, text, Color32::PLACEHOLDER);
        top += below;
    }
    if cut {
        let id = ui.scope_id().with("titles");
        let whole = format!("{title}\n{artist}");
        ui.interact(place, id, Sense::hover())
            .on_hover_text(whole.trim_end());
    }
}

#[cfg(test)]
mod tests {
    use egui::epaint::ClippedShape;
    use egui::{
        Context, CursorIcon, Event, Key, Modifiers, PointerButton, RawInput, Shape, TextureId,
        UiBuilder,
    };
    use image::RgbImage;

    use super::*;
    use crate::art::{cover_images, upload};
    use crate::player::{Origin, SongInfo};

    fn s(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    fn scaled(scale: f32) -> PanelTheme {
        PanelTheme {
            scale,
            ..PanelTheme::default()
        }
    }

    fn strip(width: f32, t: &PanelTheme) -> Rect {
        let size = Vec2::new(t.px(width), t.px(HEIGHT));
        Rect::from_min_size(Pos2::new(100.0, 200.0), size)
    }

    #[test]
    fn parts_go_in_order_as_the_strip_gets_narrower() {
        for scale in [1.0, 4.0 / 3.0, 2.0] {
            let t = scaled(scale);
            let times = [42.0 * scale; 2];
            // Title, cover and steps.
            for (width, there) in [
                (1040.0, [true, true, true]),
                (723.0, [true, true, true]),
                (722.0, [false, true, true]),
                (567.0, [false, true, true]),
                (566.0, [false, false, true]),
                (515.0, [false, false, true]),
                (514.0, [false, false, false]),
                (320.0, [false, false, false]),
            ] {
                for sync in [false, true] {
                    let p = Places::of(strip(width, &t), &t, sync, times);
                    let shown = [p.title.is_some(), p.cover.is_some(), p.steps.is_some()];
                    let [title, cover, steps] = there;
                    let expected = [title, cover, steps || sync];
                    assert_eq!(shown, expected, "{scale} {width} {sync}");
                    // Where nothing else can go the seek bar has its least length.
                    let [_, bar, _] = p.seek.map_or([Rect::ZERO; 3], |s| s);
                    if width >= 515.0 {
                        assert!(bar.width() >= t.px(120.0), "{scale} {width} {bar:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn parts_stay_inside_and_apart_at_every_width() {
        for scale in [1.0, 4.0 / 3.0, 2.0] {
            let t = scaled(scale);
            for width in 270..1300 {
                let rect = strip(width as f32, &t);
                for sync in [false, true] {
                    for time in [42.0, 60.0] {
                        let p = Places::of(rect, &t, sync, [time * scale; 2]);
                        let parts = [p.cover, p.title, Some(p.previous), Some(p.play)];
                        let parts = parts.into_iter().chain([Some(p.next)]).flatten();
                        let parts: Vec<Rect> = parts
                            .chain(p.steps.into_iter().flatten())
                            .chain(p.seek.into_iter().flatten())
                            .collect();
                        for part in &parts {
                            assert!(rect.contains_rect(*part), "{scale} {width} {sync} {part:?}");
                        }
                        for pair in parts.windows(2) {
                            assert!(pair[0].right() < pair[1].left(), "{scale} {width}");
                        }
                    }
                }
            }
        }
    }

    /// The strip in an egui context without a screen.
    struct Bench {
        ctx: Context,
        t: PanelTheme,
        width: f32,
        time: f64,
        player: PlayerState,
        position: Duration,
        cover: Option<ArtTextures>,
        sync: bool,
    }

    #[derive(Default)]
    struct Drawn {
        command: Option<Command>,
        texts: Vec<(String, Rect)>,
        /// The middle of the last colon of each time.
        colons: Vec<(String, f32)>,
        pictures: Vec<TextureId>,
        cursor: CursorIcon,
    }

    impl Drawn {
        fn find(&self, text: &str) -> Option<Rect> {
            let found = self.texts.iter().find(|(t, _)| t == text);
            found.map(|(_, rect)| *rect)
        }

        fn colon(&self, time: &str) -> f32 {
            let found = self.colons.iter().find(|(t, _)| t == time);
            found.expect(time).1
        }
    }

    impl Bench {
        fn new(width: f32) -> Self {
            let ctx = Context::default();
            crate::ui::install_fonts(&ctx);
            let song = SongInfo {
                id: 1,
                file: "a.flac".into(),
                title: "Lanterns".into(),
                artist: "Marlow Fern".into(),
                album: String::new(),
                duration: Some(s(200)),
                origin: Origin::Mpd,
            };
            Self {
                ctx,
                t: PanelTheme::default(),
                width,
                time: 0.0,
                player: PlayerState::snapshot(song, s(50), PlayState::Playing),
                position: s(50),
                cover: None,
                sync: false,
            }
        }

        fn rect(&self) -> Rect {
            strip(self.width, &self.t)
        }

        fn places(&self) -> Places {
            let mut times = [0.0; 2];
            let mut output = self.ctx.run_ui(RawInput::default(), |ui| {
                let width =
                    |text: &str| TimeText::new(ui.painter(), &self.t, text, Color32::RED).width();
                times = [width(TIME), width("3:20")];
            });
            output.textures_delta.clear();
            Places::of(self.rect(), &self.t, self.sync, times)
        }

        fn frame(&mut self, events: Vec<Event>) -> Drawn {
            self.time += 0.1;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(4000.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let mut drawn = Drawn::default();
            let mut output = self.ctx.run_ui(input, |ui| {
                let place = UiBuilder::new().id_salt("strip").max_rect(self.rect());
                let mut ui = ui.new_child(place);
                let playing = Playing {
                    position: self.position,
                    cover: self.cover.as_ref(),
                };
                let command = show(&mut ui, &self.t, &self.player, &playing, self.sync);
                drawn.command = drawn.command.or(command);
            });
            output.textures_delta.clear();
            drawn.cursor = output.platform_output.cursor_icon;
            for ClippedShape { shape, .. } in &output.shapes {
                match shape {
                    Shape::Text(text) => {
                        let said = text.galley.text().to_owned();
                        let mut glyphs = text.galley.rows.iter().flat_map(|row| &row.glyphs);
                        if let Some(colon) = glyphs.rfind(|glyph| glyph.chr == ':') {
                            let middle = colon.pos.x + colon.advance_width / 2.0;
                            drawn.colons.push((said.clone(), text.pos.x + middle));
                        }
                        let rect = Rect::from_min_size(text.pos, text.galley.size());
                        drawn.texts.push((said, rect));
                    }
                    Shape::Rect(r) => drawn.pictures.push(r.fill_texture_id()),
                    _ => {}
                }
            }
            drawn
        }

        /// Clicks at `pos` and returns the commands of the frames.
        fn click(&mut self, pos: Pos2) -> Vec<Command> {
            let frames = [
                vec![Event::PointerMoved(pos)],
                vec![button(pos, true)],
                vec![button(pos, false)],
                vec![],
            ];
            let commands = frames.map(|events| self.frame(events).command);
            commands.into_iter().flatten().collect()
        }
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// The buttons of a strip with what each asks for at 50 seconds.
    fn buttons(p: Places, step: u64) -> [(Rect, Command); 5] {
        let [back, forward] = p.steps.expect("steps");
        [
            (p.previous, Command::Previous),
            (p.play, Command::TogglePause),
            (p.next, Command::Next),
            (back, Command::SeekTo(s(50 - step))),
            (forward, Command::SeekTo(s(50 + step))),
        ]
    }

    #[test]
    fn each_button_sends_its_command() {
        for (sync, step) in [(false, 5), (true, 3)] {
            for width in [1040.0, 723.0, 566.0, 515.0] {
                let mut b = Bench::new(width);
                b.sync = sync;
                for (place, command) in buttons(b.places(), step) {
                    assert_eq!(b.click(place.center()), [command], "{width}");
                }
            }
        }
        // A step goes on from the position shown, where a seek may be ahead of the player.
        let mut b = Bench::new(1040.0);
        b.position = s(90);
        let [back, forward] = b.places().steps.expect("steps");
        assert_eq!(b.click(back.center()), [Command::SeekTo(s(85))]);
        assert_eq!(b.click(forward.center()), [Command::SeekTo(s(95))]);
        // While the song is paused too.
        b.player.state = PlayState::Paused;
        let play = b.places().play.center();
        assert_eq!(b.click(play), [Command::TogglePause]);
    }

    #[test]
    fn a_clicked_button_does_not_take_the_keyboard() {
        let mut b = Bench::new(1040.0);
        let places = b.places();
        let [_, bar, _] = places.seek.expect("seek bar");
        let mut all: Vec<Pos2> = buttons(places, 5).map(|(p, _)| p.center()).to_vec();
        all.push(bar.center());
        for at in all {
            assert_eq!(b.click(at).len(), 1);
            assert_eq!(b.ctx.memory(|m| m.focused()), None);
            for key in [Key::Space, Key::Enter] {
                let press = |pressed| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                };
                for pressed in [true, false] {
                    assert_eq!(b.frame(vec![press(pressed)]).command, None, "{key:?}");
                }
            }
        }
    }

    #[test]
    fn dragging_the_bar_seeks_once_when_it_is_let_go() {
        let mut b = Bench::new(1040.0);
        let [elapsed, bar, _] = b.places().seek.expect("seek bar");
        let at = |fraction: f32| Pos2::new(bar.left() + fraction * bar.width(), bar.center().y);
        b.frame(vec![Event::PointerMoved(at(0.25))]);
        assert_eq!(b.frame(vec![button(at(0.25), true)]).command, None);
        for (fraction, target) in [(0.401, "1:20"), (0.501, "1:40"), (0.7501, "2:30")] {
            let drawn = b.frame(vec![Event::PointerMoved(at(fraction))]);
            assert_eq!(drawn.command, None);
            // The target takes the place of the elapsed time.
            let shown = drawn.find(target).expect(target);
            assert!(elapsed.expand(1.0).contains_rect(shown), "{shown:?}");
            assert_eq!(drawn.find("0:50"), None);
        }
        let end = b.frame(vec![button(at(0.7501), false)]);
        let Some(Command::SeekTo(to)) = end.command else {
            panic!("{:?}", end.command);
        };
        // Nor does the old time flash up before the seek is sent.
        assert!(end.find("2:30").is_some() && end.find("0:50").is_none());
        assert!(to.abs_diff(s(150)) < Duration::from_millis(100), "{to:?}");
        for _ in 0..5 {
            let after = b.frame(vec![]);
            assert_eq!(after.command, None);
            assert!(after.find("0:50").is_some());
        }
        // A click seeks as well, and the end stays short of the end of the song.
        let clicked = b.click(at(1.0));
        assert_eq!(clicked, [Command::SeekTo(s(199))]);
    }

    #[test]
    fn a_song_of_unknown_length_has_no_bar_to_drag() {
        for length in [None, Some(Duration::ZERO)] {
            let mut b = Bench::new(1040.0);
            b.player.current.as_mut().expect("song").duration = length;
            let [_, bar, _] = b.places().seek.expect("seek bar");
            assert_eq!(b.click(bar.center()), []);
            // Nor does it look like one.
            let drawn = b.frame(vec![]);
            assert_eq!(drawn.cursor, CursorIcon::Default);
            assert!(drawn.find("0:50").is_some() && drawn.find(NO_TIME).is_some());
        }
        let mut b = Bench::new(1040.0);
        let [_, bar, _] = b.places().seek.expect("seek bar");
        assert_ne!(b.click(bar.center()), []);
        assert_eq!(b.frame(vec![]).cursor, CursorIcon::PointingHand);
        // Steps work without it.
        b.player.current.as_mut().expect("song").duration = None;
        let [_, forward] = b.places().steps.expect("steps");
        assert_eq!(b.click(forward.center()), [Command::SeekTo(s(55))]);
    }

    #[test]
    fn nothing_playing_disables_it() {
        let mut b = Bench::new(1040.0);
        let places = b.places();
        b.player = PlayerState::default();
        b.position = Duration::ZERO;
        let drawn = b.frame(vec![]);
        assert!(drawn.find(NOTHING).is_some(), "{:?}", drawn.texts);
        assert_eq!(drawn.find("0:00"), None);
        for (place, command) in buttons(places, 5) {
            assert_eq!(b.click(place.center()), [], "{command:?}");
        }
        let [_, bar, _] = places.seek.expect("seek bar");
        assert_eq!(b.click(bar.center()), []);
        // Where the title has no room, a tooltip says why.
        b.width = 600.0;
        let play = b.places().play.center();
        assert_eq!(b.frame(vec![Event::PointerMoved(play)]).find(NOTHING), None);
        let why = (0..20).any(|_| b.frame(vec![]).find(NOTHING).is_some());
        assert!(why);
    }

    #[test]
    fn times_keep_their_place_as_they_change() {
        let mut b = Bench::new(1040.0);
        b.player.current.as_mut().expect("song").duration = Some(s(6_100));
        let [elapsed, _, length] = b.places().seek.expect("seek bar");
        assert!(length.right() <= b.rect().right() - GAP_XL + 0.1);
        let mut at = vec![];
        for secs in [0, 9, 11, 59, 60, 111, 599, 600, 3_599, 3_600, 6_005] {
            b.position = s(secs);
            let drawn = b.frame(vec![]);
            // The seconds are as far from the end whatever they are.
            at.push((drawn.colon(&fmt_time(s(secs))), drawn.colon("101:40")));
        }
        assert!(at[0].0 < elapsed.right() + 20.0, "{at:?}");
        for (elapsed, length) in &at {
            assert!((elapsed - at[0].0).abs() < 0.1, "{at:?}");
            assert!((length - at[0].1).abs() < 0.1, "{at:?}");
        }
    }

    #[test]
    fn the_title_gets_more_room_in_a_wider_strip() {
        for scale in [1.0, 4.0 / 3.0, 2.0] {
            let t = scaled(scale);
            for (width, expected) in [
                (723.0, 140.0),
                (797.0, 169.6),
                (1040.0, 266.8),
                (1073.0, 280.0),
                (1300.0, 280.0),
            ] {
                let title = Places::of(strip(width, &t), &t, false, [42.0; 2]).title;
                let title = title.expect("title").width();
                let off = expected * scale - title;
                assert!((-0.1..1.0).contains(&off), "{scale} {width} {title}");
            }
        }
        // A title of ordinary length fits there.
        for width in [797.0, 1040.0] {
            let mut b = Bench::new(width);
            let title = "Lanterns Over Water";
            b.player.current.as_mut().expect("song").title = title.into();
            let place = b.places().title.expect("title");
            b.frame(vec![Event::PointerMoved(place.center())]);
            let whole = format!("{title}\nMarlow Fern");
            assert!((0..20).all(|_| b.frame(vec![]).find(&whole).is_none()));
        }
    }

    #[test]
    fn the_buttons_do_not_move_with_the_song() {
        for width in [723.0, 797.0, 1040.0] {
            let mut b = Bench::new(width);
            let mut at = vec![];
            for (title, length) in [
                ("Io", Some(s(9))),
                (
                    "Lanterns Over Water, or What the Harbour Kept",
                    Some(s(6_100)),
                ),
                ("", None),
            ] {
                let song = b.player.current.as_mut().expect("song");
                (song.title, song.duration) = (title.into(), length);
                let drawn = b.frame(vec![]);
                at.push(["−5 s", "+5 s"].map(|step| drawn.find(step).expect("step")));
            }
            at.dedup();
            assert_eq!(at.len(), 1, "{width} {at:?}");
        }
    }

    #[test]
    fn a_long_title_is_cut_off_and_in_full_in_a_tooltip() {
        let long = "Lanterns Over Water, or What the Harbour Kept".to_owned();
        for title in ["Lanterns", &long] {
            let mut b = Bench::new(1040.0);
            b.player.current.as_mut().expect("song").title = title.to_owned();
            let place = b.places().title.expect("title");
            let drawn = b.frame(vec![Event::PointerMoved(place.center())]);
            let whole = drawn
                .texts
                .iter()
                .filter(|(_, rect)| place.x_range().contains(rect.left()));
            for (text, rect) in whole {
                assert!(rect.right() <= place.right() + 0.5, "{text:?} {rect:?}");
            }
            let tip = format!("{title}\nMarlow Fern");
            let shown = (0..20).any(|_| b.frame(vec![]).find(&tip).is_some());
            assert_eq!(shown, title == long, "{title}");
        }
    }

    #[test]
    fn the_cover_is_its_small_copy() {
        let mut b = Bench::new(1040.0);
        let cover = |side| {
            cover_images(
                RgbImage::from_pixel(side, side, [200, 30, 40].into()).into(),
                None,
            )
        };
        let images = cover(1024);
        assert_eq!(images.small.size, [96, 96]);
        assert_eq!(images.cover.size, [1024, 1024]);
        let art = upload(&b.ctx, "a.flac", images);
        let (small, large) = (art.small.id(), art.cover.id());
        b.cover = Some(art);
        let pictures = b.frame(vec![]).pictures;
        assert!(pictures.contains(&small) && !pictures.contains(&large));
        // Neither the grey pixel of a song without a cover nor the cover of the song before.
        let missing = upload(&b.ctx, "b.flac", cover(1));
        let small = missing.small.id();
        b.cover = Some(missing);
        assert!(!b.frame(vec![]).pictures.contains(&small));
        let last = upload(&b.ctx, "c.flac", cover(64));
        let small = last.small.id();
        b.cover = Some(last);
        assert!(b.frame(vec![]).pictures.contains(&small));
        b.player = PlayerState::default();
        assert!(!b.frame(vec![]).pictures.contains(&small));
    }
}
