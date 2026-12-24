//! The app window: one window over the layout with a sidebar to go from page to page, a header, the
//! page itself, which scrolls, and the playback strip below it. It is as large as Encore's own
//! window leaves room for, up to a size that every page shares.

mod menu_button;
mod sidebar;
mod strip;

use egui::emath::GuiRounding;
use egui::{
    Align2, Area, Context, Frame, Id, Margin, Modal, Order, Pos2, Rect, ScrollArea, Sense, Ui,
    UiBuilder, UiKind, Vec2,
};

pub use menu_button::MenuButton;
pub use strip::{Playing, HEIGHT as STRIP_HEIGHT};

use super::kit::{
    self, icon_button, side, title_font, Icon, Material, CONTROL_HEIGHT, GAP_L, GAP_M, GAP_S,
    GAP_XL, NAV_HEIGHT,
};
use super::pages::{about, shortcuts, Env, Page};
use super::panel_theme::PanelTheme;
use super::widgets::ease;
use super::with_alpha;
use crate::player::Command;

/// The largest size, and the height it can grow to where there is no room for the width.
const SIZE: Vec2 = Vec2::new(1240.0, 800.0);
const TALL: f32 = 1100.0;
/// Width of Encore's window below which the sidebar has icons alone and the height can grow.
const NARROW: f32 = 980.0;
/// Least room between the window and the edges of Encore's own.
const EDGE: f32 = 24.0;
const HEADER: f32 = 56.0;
/// Middle of what is in the header, that of the sidebar's first entry.
const HEADER_MIDDLE: f32 = GAP_M + NAV_HEIGHT / 2.0;
/// From the header to the top of a page, which is level with the sidebar's second entry.
const PAGE_TOP: f32 = GAP_M + NAV_HEIGHT + GAP_S - HEADER;
/// Width of a page, its padding included, from which on it has two columns.
const TWO_COLUMNS: f32 = 860.0;

/// Opacity of the scrim over the layout.
const SCRIM: f32 = 130.0 / 255.0;
/// Seconds that the window takes to fade in or out.
const FADE: f32 = 0.15;

/// What is chosen in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Page(Page),
    Fullscreen,
    Quit,
    /// Something that the player is to do.
    Playback(Command),
    /// Close the window.
    Close,
}

/// Where the window is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub rect: Rect,
    /// The sidebar has icons alone.
    pub sidebar_icons: bool,
}

/// Where the window is on `screen`, the whole of Encore's window, with its sizes scaled by
/// `scale`.
pub fn placement(screen: Rect, scale: f32) -> Placement {
    let narrow = screen.width() < NARROW * scale;
    let height = if narrow { TALL } else { SIZE.y };
    let most = Vec2::new(SIZE.x, height) * scale;
    let room = screen.size() - Vec2::splat(2.0 * EDGE * scale);
    let size = most.min(room).max(Vec2::ZERO).floor();
    let corner = Align2::CENTER_CENTER.align_size_within_rect(size, screen);
    Placement {
        rect: Rect::from_min_size(corner.min.floor(), size),
        sidebar_icons: narrow,
    }
}

/// The parts of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Parts {
    sidebar: Rect,
    header: Rect,
    page: Rect,
    strip: Rect,
}

impl Parts {
    fn of(placement: Placement, t: &PanelTheme) -> Self {
        let width = if placement.sidebar_icons {
            sidebar::ICONS_WIDTH
        } else {
            sidebar::WIDTH
        };
        let (sidebar, rest) = placement
            .rect
            .split_left_right_at_x(placement.rect.left() + t.px(width));
        let (header, rest) = rest.split_top_bottom_at_y(rest.top() + t.px(HEADER));
        let (page, strip) = rest.split_top_bottom_at_y(rest.bottom() - t.px(STRIP_HEIGHT));
        Self {
            sidebar,
            header,
            page,
            strip,
        }
    }
}

/// Whether the app window is open, and on which page.
#[derive(Debug)]
pub struct AppWindow {
    open: bool,
    /// The page that shows, or that showed last while the window is closed.
    page: Page,
}

impl Default for AppWindow {
    fn default() -> Self {
        Self {
            open: false,
            page: Page::About,
        }
    }
}

impl AppWindow {
    /// The page showing, or `None` while the window is closed.
    pub fn page(&self) -> Option<Page> {
        self.open.then_some(self.page)
    }

    /// Where the window is, or `None` while it is closed.
    pub fn rect(&self, ctx: &Context, t: &PanelTheme) -> Option<Rect> {
        self.open
            .then(|| placement(ctx.content_rect(), t.scale).rect)
    }

    /// Opens the window on `page`, or switches to it.
    pub fn open(&mut self, page: Page) {
        self.open = true;
        self.page = page;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// Closes the window, or opens it on the page that it showed last.
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    /// Draws the window over the layout, fading in and out as it opens and closes, on a base made
    /// of `material`, and returns what is chosen in it. While it is open no click reaches the
    /// layout.
    pub fn show(
        &self,
        ctx: &Context,
        t: &PanelTheme,
        material: &Material<'_>,
        env: &Env<'_>,
        playing: &Playing<'_>,
    ) -> Option<Choice> {
        let id = Id::unique("app-window");
        let shown = ease(ctx.animate_bool_with_time(id, self.open, FADE));
        if shown <= 0.0 {
            return None;
        }
        let choice = t.scope(ctx, || {
            let contents = |ui: &mut Ui, place| contents(ui, t, place, self.page, env, playing);
            self.show_modal(ctx, t, material, id, shown, contents)
        });
        choice.filter(|_| self.open)
    }

    fn show_modal(
        &self,
        ctx: &Context,
        t: &PanelTheme,
        material: &Material<'_>,
        id: Id,
        shown: f32,
        contents: impl FnOnce(&mut Ui, Placement) -> Option<Choice>,
    ) -> Option<Choice> {
        let place = placement(ctx.content_rect(), t.scale);
        let area = Area::new(id)
            .kind(UiKind::Modal)
            .sense(Sense::hover())
            .order(Order::Foreground)
            .fixed_pos(place.rect.min)
            .default_size(place.rect.size())
            .constrain(false)
            .interactable(self.open)
            .fade_in(false);
        let modal = Modal::new(id)
            .area(area)
            .frame(Frame::NONE)
            .backdrop_color(with_alpha(t.scrim, SCRIM * shown))
            .show(ctx, |ui| {
                ui.multiply_opacity(shown);
                ui.allocate_exact_size(place.rect.size(), Sense::hover());
                ui.painter().add(material.base(ctx, t, place.rect));
                contents(ui, place)
            });
        if modal.backdrop_response.clicked() {
            return Some(Choice::Close);
        }
        modal.inner
    }
}

/// A ui of its own for the part of the window over `rect`, which cuts off what goes beyond it.
fn part(ui: &mut Ui, name: &str, rect: Rect) -> Ui {
    let mut part = ui.new_child(UiBuilder::new().id_salt(name).max_rect(rect));
    part.shrink_clip_rect(rect);
    part
}

fn contents(
    ui: &mut Ui,
    t: &PanelTheme,
    place: Placement,
    page: Page,
    env: &Env<'_>,
    playing: &Playing<'_>,
) -> Option<Choice> {
    let parts = Parts::of(place, t);
    ui.painter().add(side(t, parts.sidebar));
    let mut ui_side = part(ui, "sidebar", parts.sidebar);
    let choice = sidebar::show(&mut ui_side, t, page, place.sidebar_icons, env);
    let closed = header(ui, t, parts.header, page.title());
    ui.painter().add(kit::strip(t, parts.strip));
    let mut ui_strip = part(ui, "strip", parts.strip);
    let command = strip::show(&mut ui_strip, t, env.player, playing, false);

    let mut body = part(ui, "page", parts.page);
    let columns = if parts.page.width() < t.px(TWO_COLUMNS) {
        1
    } else {
        2
    };
    // Each page keeps its place.
    ScrollArea::vertical()
        .id_salt(page.title())
        .auto_shrink(false)
        .show(&mut body, |ui| {
            let side = t.px(GAP_XL);
            let padding = Margin {
                top: t.px(PAGE_TOP) as i8,
                ..Margin::from(Vec2::splat(side))
            };
            Frame::new()
                .inner_margin(padding)
                .show(ui, |ui| match page {
                    Page::Shortcuts => shortcuts::show(ui, t),
                    Page::About => about::show(ui, t, env, columns),
                    // Dialogs of their own, which the window makes room for.
                    Page::Lyrics | Page::Export => {}
                });
        });
    choice
        .or(command.map(Choice::Playback))
        .or(closed.then_some(Choice::Close))
}

/// The title of the page, and the button that closes the window; returns whether it is clicked.
fn header(ui: &Ui, t: &PanelTheme, rect: Rect, title: &str) -> bool {
    let middle = rect.top() + t.px(HEADER_MIDDLE);
    let left = Pos2::new(rect.left() + t.px(GAP_XL), middle);
    let font = title_font(t);
    ui.painter()
        .text(left, Align2::LEFT_CENTER, title, font, t.heading);
    let side = t.px(CONTROL_HEIGHT);
    let center = Pos2::new(rect.right() - t.px(GAP_L) - side / 2.0, middle);
    let place = Rect::from_center_size(center, Vec2::splat(side)).round_ui();
    let close = icon_button(
        ui,
        t,
        place,
        ui.scope_id().with("close"),
        Icon::Cross,
        false,
        true,
    );
    close.on_hover_text("Close (Esc)").clicked()
}

#[cfg(test)]
mod snapshot {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use egui::Event;
    use encore::lyrics::{lrc, LyricsState};

    use super::*;
    use crate::app::keys::{chosen, steer};
    use crate::art;
    use crate::config::{Config, LyricsFlow, LyricsWriting};
    use crate::export::render::Renderer;
    use crate::layout::Layout;
    use crate::player::{Origin, PlayState, PlayerState, SongInfo};
    use crate::ui::kit::Script;
    use crate::ui::panel_theme::{is_light, theme_named};
    use crate::ui::toasts::{Progress, Toast, Toasts};
    use crate::ui::{ArtView, View};

    /// Renders Encore with the app window open to the PNG named by `ENCORE_WINDOW_SNAPSHOT`, or
    /// `window.png` in the temp folder. `ENCORE_WINDOW_SNAPSHOT_PAGE` names the page, `about` by
    /// default, or is `none` for a closed window. `_LAYOUT` gives the layout behind it by its id,
    /// `_FRAME=<width>x<height>` sets the size, 1920x1080 by default, `_COVER=<image file>` gives
    /// the cover and `_THEME=dark|light|cover` picks the theme. With `_SONG=off` nothing is playing.
    /// `_TOASTS=<count>` adds notifications, and `_EXPORT=on` the progress of an export. `_PLAY=paused`
    /// pauses the song, and `_TITLE=long` gives it a long title and artist. With the window closed
    /// `_MENU=rest` shows the menu button, and `_MENU=hovered` with the pointer on it.
    #[test]
    #[ignore = "needs a GPU"]
    fn window_snapshot() {
        let env = |name: &str| std::env::var(format!("ENCORE_WINDOW_SNAPSHOT_{name}")).ok();
        let out = std::env::var_os("ENCORE_WINDOW_SNAPSHOT")
            .map_or_else(|| std::env::temp_dir().join("window.png"), Into::into);
        let page = env("PAGE").unwrap_or_else(|| "about".into());
        let mut window = AppWindow::default();
        if page != "none" {
            let mut pages = Page::ALL.into_iter();
            let page = pages.find(|p| p.title().to_lowercase() == page);
            let page = page.expect("a page");
            steer(&mut window, chosen(Choice::Page(page)));
            assert_eq!(window.page(), Some(page), "not a page of the window");
        }
        let mut toasts = Toasts::default();
        let ttl = Duration::from_secs(8);
        let saved = "Saved: Marlow Fern - Lanterns Over Water (0m26-0m41) 9x16.mp4";
        let count = env("TOASTS").map_or(0, |n| n.parse().expect("a number"));
        for i in 0..count {
            toasts.push(match i % 3 {
                0 => Toast::new("Display font: Figtree", ttl),
                1 => Toast::new("In 0:41", ttl).detail("Press E to export"),
                _ => Toast::new(saved, ttl).detail("Click to open the folder"),
            });
        }
        let progress = env("EXPORT").map(|_| Progress {
            title: "Exporting 9:16 (1/2), 42%".into(),
            fraction: 0.42,
            queued: 1,
        });
        let layout = env("LAYOUT").map_or_else(Layout::default, |id| {
            Layout::from_id(&id).expect("a layout")
        });
        let (w, h): (u32, u32) = env("FRAME").map_or((1920, 1080), |frame| {
            let (w, h) = frame.split_once('x').expect("<width>x<height>");
            (w.parse().expect("width"), h.parse().expect("height"))
        });

        let mut song = SongInfo {
            id: 1,
            file: "Marlow Fern/Slow Harbour (Deluxe Edition)/07 Lanterns Over Water.flac".into(),
            title: "Lanterns Over Water".into(),
            artist: "Marlow Fern".into(),
            album: "Slow Harbour (Deluxe Edition)".into(),
            duration: Some(Duration::from_secs(232)),
            origin: Origin::Mpd,
        };
        if env("TITLE").is_some() {
            song.title = "Lanterns Over Water, or What the Harbour Kept (Live in Aldermoor)".into();
            song.artist = "Marlow Fern, the Aldermoor Tidal Choir and Friends".into();
        }
        let play = match env("PLAY").as_deref() {
            Some("paused") => PlayState::Paused,
            _ => PlayState::Playing,
        };
        let player = if env("SONG").as_deref() == Some("off") {
            PlayerState::default()
        } else {
            let elapsed = Duration::from_secs(41);
            let mut player = PlayerState::snapshot(song.clone(), elapsed, play);
            player.queue_len = 48;
            player.source = Some("MPD".into());
            player
        };
        let lines = [
            "Lanterns over water",
            "Would you wait for me where the paper boats go sailing?",
            "Nobody remembers the harbour",
        ];
        let text: String = (0..30)
            .map(|i| format!("[00:{:02}.00]{}\n", 2 * i, lines[i % lines.len()]))
            .collect();
        let lyrics = LyricsState::Found(Arc::new(lrc::parse_lrc(&text)));
        let config = Config::from_lookup(|key| {
            let value = match key {
                "MPD_HOST" => "password@media.lan",
                "MPD_MUSIC_DIR" => "/srv/media/music",
                _ => return None,
            };
            Some(value.to_owned())
        });

        let mut r = Renderer::new([w, h]).expect("renderer");
        let cover = env("COVER").map(|path| {
            let cover = image::open(path).expect("cover");
            art::upload(r.ctx(), &song.file, art::cover_images(cover, None))
        });
        let art = ArtView {
            current: cover.as_ref(),
            fade: 1.0,
            ..Default::default()
        };
        let material = Material::new(art, true);
        let light = is_light(theme_named("ENCORE_WINDOW_SNAPSHOT_THEME"), &art);
        let size = Vec2::new(w as f32, h as f32);
        let theme = PanelTheme::new(material.scheme().as_ref(), light, size);
        let shown = Env {
            config: &config,
            player: &player,
            lyrics: Some(&lyrics),
            layout,
            font: "Figtree",
            fullscreen: true,
            art_file: cover.as_ref().map(|art| art.song_file.as_str()),
        };
        let playing = Playing {
            position: player.elapsed(),
            cover: cover.as_ref(),
        };
        // The pointer moves in the first frames, over the button or beside it.
        let events = Arc::new(Mutex::new(vec![]));
        r.ctx().add_plugin(Script(Arc::clone(&events)));
        let mut menu_button = MenuButton::default();
        let to = env("MENU").map(|state| match state.as_str() {
            "hovered" => Pos2::ZERO + Vec2::splat(theme.px(GAP_XL)),
            _ => Pos2::new(size.x / 2.0, size.y * 0.75),
        });
        let mut pixels = Vec::new();
        for i in 0..20 {
            if let Some(to) = to.filter(|_| i < 2) {
                let at = to - Vec2::splat((1 - i) as f32);
                *events.lock().expect("events") = vec![Event::PointerMoved(at)];
            }
            let frame = r.render_frame(f64::from(i) / 30.0, 1.0 / 30.0, |ui| {
                let view = View {
                    player: &player,
                    art,
                    next_cover: None,
                    show_clock: true,
                    lyrics_enabled: true,
                    lyrics: lyrics.clone(),
                    singers: None,
                    notes: None,
                    notes_missing: false,
                    now: Default::default(),
                    capture: false,
                    motion: false,
                    artist_bg: false,
                    tint: true,
                    skip_buttons: true,
                    lyrics_align: layout.lyrics_align,
                    lyrics_flow: LyricsFlow::Stacked,
                    lyrics_writing: LyricsWriting::Ahead,
                    sizes: Default::default(),
                    up_next_size: 1.0,
                };
                (layout.draw)(ui, &view);
                let ctx = ui.ctx().clone();
                menu_button.show(&ctx, &theme, window.page().is_some());
                window.show(&ctx, &theme, &material, &shown, &playing);
                toasts.show(&ctx, &theme, window.rect(&ctx, &theme), progress.as_ref());
            });
            pixels = frame.expect("frame").to_vec();
        }
        image::RgbaImage::from_raw(w, h, pixels)
            .expect("image")
            .save(&out)
            .expect("save");
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use egui::{Event, Modifiers, MouseWheelUnit, PointerButton, RawInput, Shape, TouchPhase};
    use encore::lyrics::LyricsState;

    use super::*;
    use crate::config::Config;
    use crate::layout::Layout;
    use crate::player::{Origin, PlayState, PlayerState, SongInfo};
    use crate::ui::pages::shortcuts::Group;
    use crate::ui::toasts::{Clicked, Progress, Toast, Toasts};

    /// The pages that the window shows itself.
    const PAGES: [Page; 2] = [Page::Shortcuts, Page::About];

    /// Sizes of Encore's window, with that of the app window in each and whether its sidebar has
    /// icons alone.
    const SCREENS: [([f32; 2], [f32; 2], bool); 6] = [
        ([640.0, 480.0], [592.0, 432.0], true),
        ([909.0, 998.0], [861.0, 950.0], true),
        ([1280.0, 720.0], [1232.0, 672.0], false),
        ([1920.0, 1080.0], [1240.0, 800.0], false),
        ([1080.0, 1920.0], [1032.0, 800.0], false),
        ([3840.0, 2160.0], [2480.0, 1600.0], false),
    ];

    fn theme(screen: Vec2) -> PanelTheme {
        PanelTheme::new(None, false, screen)
    }

    fn whole(screen: Vec2) -> Rect {
        Rect::from_min_size(Pos2::ZERO, screen)
    }

    #[test]
    fn the_window_is_centred_inside_its_margins() {
        for (screen, size, icons) in SCREENS {
            let screen = Vec2::from(screen);
            let scale = theme(screen).scale;
            let place = placement(whole(screen), scale);
            assert_eq!(place.rect.size(), Vec2::from(size), "{screen}");
            assert_eq!(place.sidebar_icons, icons, "{screen}");
            let off = place.rect.center() - whole(screen).center();
            assert!(off.abs().max_elem() <= 0.5, "{screen} {off}");
            let inside = whole(screen).shrink(EDGE * scale);
            assert!(inside.contains_rect(place.rect), "{screen} {place:?}");
        }
    }

    #[test]
    fn the_window_grows_taller_only_where_encore_is_narrow() {
        let size = |w, h| placement(whole(Vec2::new(w, h)), 1.0).rect.size();
        assert_eq!(size(979.0, 1400.0), Vec2::new(931.0, 1100.0));
        assert_eq!(size(980.0, 1400.0), Vec2::new(932.0, 800.0));
        assert_eq!(size(20.0, 20.0), Vec2::ZERO);
    }

    fn song() -> SongInfo {
        SongInfo {
            id: 1,
            file: format!("Marlow Fern/{}.flac", "SlowHarbour".repeat(20)),
            title: "Lanterns Over Water".into(),
            artist: "Marlow Fern".into(),
            album: "Slow Harbour ".repeat(12),
            duration: Some(Duration::from_secs(200)),
            origin: Origin::Mpd,
        }
    }

    fn config(host: &'static str) -> Config {
        Config::from_lookup(|key| match key {
            "MPD_HOST" => Some(host.to_owned()),
            "MPD_MUSIC_DIR" => Some("/srv/media/music".to_owned()),
            _ => None,
        })
    }

    /// The window in an egui context without a screen, over a layout that takes every click.
    struct Bench {
        ctx: Context,
        screen: Vec2,
        time: f64,
        window: AppWindow,
        config: Config,
        player: PlayerState,
        fullscreen: bool,
        toasts: Toasts,
        progress: Option<Progress>,
        /// Clicks that reached the layout.
        through: usize,
    }

    /// A text drawn, with its place and the area that it is cut off at.
    struct Text {
        text: String,
        rect: Rect,
        clip: Rect,
    }

    #[derive(Default)]
    struct Drawn {
        choice: Option<Choice>,
        /// What was clicked in the toasts.
        clicked: Option<Clicked>,
        texts: Vec<Text>,
        /// Filled boxes, with the area that they are cut off at.
        boxes: Vec<(Rect, Rect)>,
        repaint: Duration,
    }

    impl Drawn {
        fn find(&self, text: &str) -> Option<&Text> {
            self.texts.iter().find(|t| t.text == text)
        }

        fn add(&mut self, shape: &Shape, clip: Rect) {
            match shape {
                Shape::Vec(shapes) => shapes.iter().for_each(|s| self.add(s, clip)),
                Shape::Text(t) => self.texts.push(Text {
                    text: t.galley.text().to_owned(),
                    rect: Rect::from_min_size(t.pos, t.galley.size()),
                    clip,
                }),
                Shape::Rect(r) => self.boxes.push((r.rect, clip)),
                _ => {}
            }
        }
    }

    impl Bench {
        /// The window open on `page`, with a song playing.
        fn new(screen: impl Into<Vec2>, page: Page) -> Self {
            let ctx = Context::default();
            crate::ui::install_fonts(&ctx);
            let player = PlayerState::snapshot(song(), Duration::from_secs(5), PlayState::Playing);
            let mut window = AppWindow::default();
            window.open(page);
            let mut bench = Self {
                ctx,
                screen: screen.into(),
                time: 0.0,
                window,
                config: config("localhost"),
                player,
                fullscreen: true,
                toasts: Toasts::default(),
                progress: None,
                through: 0,
            };
            // The first frame only measures the window.
            bench.frame(vec![]);
            bench
        }

        fn parts(&self) -> Parts {
            let t = theme(self.screen);
            Parts::of(placement(whole(self.screen), t.scale), &t)
        }

        fn frame(&mut self, events: Vec<Event>) -> Drawn {
            self.time += 0.05;
            let input = RawInput {
                screen_rect: Some(whole(self.screen)),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let t = theme(self.screen);
            let mut drawn = Drawn::default();
            let lyrics = LyricsState::NotFound;
            let mut output = self.ctx.run_ui(input, |ui| {
                let layout = ui.interact(whole(self.screen), Id::unique("layout"), Sense::click());
                self.through += usize::from(layout.clicked());
                let env = Env {
                    config: &self.config,
                    player: &self.player,
                    lyrics: Some(&lyrics),
                    layout: Layout::default(),
                    font: "Figtree",
                    fullscreen: self.fullscreen,
                    art_file: Some("Marlow Fern/Cover.flac"),
                };
                let playing = Playing {
                    position: self.player.elapsed(),
                    cover: None,
                };
                let ctx = ui.ctx().clone();
                let material = Material::default();
                let choice = self.window.show(&ctx, &t, &material, &env, &playing);
                drawn.choice = drawn.choice.or(choice);
                let window = self.window.rect(&ctx, &t);
                let clicked = self.toasts.show(&ctx, &t, window, self.progress.as_ref());
                drawn.clicked = drawn.clicked.take().or(clicked);
            });
            output.textures_delta.clear();
            drawn.repaint = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            for shape in &output.shapes {
                drawn.add(&shape.shape, shape.clip_rect);
            }
            drawn
        }

        /// Clicks at `pos` and returns what that chose in the window.
        fn click(&mut self, pos: Pos2) -> Option<Choice> {
            self.click_any(pos).0
        }

        /// Clicks at `pos` and returns what that chose in the window and in the toasts.
        fn click_any(&mut self, pos: Pos2) -> (Option<Choice>, Option<Clicked>) {
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(pos)]);
            let frames = [vec![button(true)], vec![button(false)], vec![]];
            let mut hit = (None, None);
            for events in frames {
                let drawn = self.frame(events);
                hit = (hit.0.or(drawn.choice), hit.1.or(drawn.clicked));
            }
            hit
        }

        /// The middle of the entry at `index` of the sidebar, counted from its bottom when
        /// `from_bottom`.
        fn entry(&self, index: usize, from_bottom: bool) -> Pos2 {
            let t = theme(self.screen);
            let sidebar = self.parts().sidebar;
            let step = t.px(NAV_HEIGHT) + t.px(GAP_S);
            let off = t.px(GAP_M) + t.px(NAV_HEIGHT) / 2.0 + index as f32 * step;
            let y = if from_bottom {
                sidebar.bottom() - off
            } else {
                sidebar.top() + off
            };
            Pos2::new(sidebar.center().x, y)
        }
    }

    #[test]
    fn every_entry_of_the_sidebar_does_what_it_says() {
        for (screen, _, icons) in SCREENS {
            let mut b = Bench::new(screen, Page::About);
            let drawn = b.frame(vec![]);
            let entries = Page::ALL.into_iter().enumerate();
            let entries =
                entries.map(|(i, page)| (b.entry(i, false), page.title(), Choice::Page(page)));
            let mut entries: Vec<_> = entries.collect();
            entries.push((b.entry(1, true), "Leave fullscreen", Choice::Fullscreen));
            entries.push((b.entry(0, true), "Quit Encore", Choice::Quit));
            for (at, label, choice) in entries {
                let sidebar = b.parts().sidebar;
                let on_it = |t: &Text| t.text == label && sidebar.contains_rect(t.rect);
                let shown = drawn.texts.iter().find(|t| on_it(t));
                assert_eq!(shown.is_none(), icons, "{screen:?} {label}");
                if let Some(text) = shown {
                    assert!((text.rect.center().y - at.y).abs() < 2.0, "{label}");
                }
                assert_eq!(b.click(at), Some(choice), "{screen:?} {label}");
            }
            assert_eq!(b.through, 0);
        }
    }

    #[test]
    fn pages_that_need_a_song_do_nothing_without_one() {
        for screen in [[640.0, 480.0], [1920.0, 1080.0]] {
            let mut b = Bench::new(screen, Page::About);
            b.player = PlayerState::default();
            for (i, page) in Page::ALL.into_iter().enumerate() {
                let open = !matches!(page, Page::Lyrics | Page::Export);
                let at = b.entry(i, false);
                // Resting on it, the pointer brings up why.
                b.frame(vec![Event::PointerMoved(at)]);
                let mut why = false;
                for _ in 0..30 {
                    let drawn = b.frame(vec![]);
                    // The strip says so too, but not why the page is blocked.
                    why |= drawn.texts.iter().any(|t| {
                        t.text.contains("Nothing is playing") && t.clip != b.parts().strip
                    });
                }
                assert_eq!(why, !open, "{page:?}");
                assert_eq!(b.click(at), open.then_some(Choice::Page(page)), "{page:?}");
            }
        }
    }

    #[test]
    fn the_fullscreen_entry_says_what_it_does() {
        let mut b = Bench::new([1920.0, 1080.0], Page::About);
        for (fullscreen, shown, not) in [
            (true, "Leave fullscreen", "Fullscreen"),
            (false, "Fullscreen", "Leave fullscreen"),
        ] {
            b.fullscreen = fullscreen;
            let sidebar = b.parts().sidebar;
            let drawn = b.frame(vec![]);
            let has = |text: &str| {
                let mut texts = drawn.texts.iter();
                texts.any(|t| t.text == text && sidebar.contains_rect(t.rect))
            };
            assert!(has(shown) && !has(not), "{fullscreen}");
        }
    }

    #[test]
    fn a_click_outside_closes_the_window_and_one_inside_does_not() {
        for (screen, ..) in SCREENS {
            let mut b = Bench::new(screen, Page::About);
            let parts = b.parts();
            let window = parts.sidebar.union(parts.strip);
            for outside in [
                Pos2::new(5.0, 5.0),
                window.left_center() - Vec2::new(4.0, 0.0),
                window.center_bottom() + Vec2::new(0.0, 4.0),
            ] {
                assert_eq!(
                    b.click(outside),
                    Some(Choice::Close),
                    "{screen:?} {outside}"
                );
            }
            for inside in [
                window.left_top() + Vec2::splat(8.0),
                parts.header.center(),
                parts.page.center(),
                parts.page.left_bottom() + Vec2::new(8.0, -8.0),
                parts.sidebar.center(),
                parts.strip.left_center() + Vec2::new(8.0, 0.0),
                parts.strip.right_bottom() - Vec2::splat(8.0),
            ] {
                assert_eq!(b.click(inside), None, "{screen:?} {inside}");
            }
            // The close button.
            let t = theme(b.screen);
            let off = t.px(GAP_L) + t.px(CONTROL_HEIGHT) / 2.0;
            let button = parts.header.right_top() + Vec2::new(-off, t.px(HEADER_MIDDLE));
            assert_eq!(b.click(button), Some(Choice::Close), "{screen:?}");
            assert_eq!(b.through, 0, "{screen:?}");
        }
    }

    #[test]
    fn the_strip_works_on_every_page() {
        let toggle = Some(Choice::Playback(Command::TogglePause));
        for (screen, ..) in SCREENS {
            for page in PAGES {
                let mut b = Bench::new(screen, page);
                let parts = b.parts();
                assert_eq!(parts.page.bottom(), parts.strip.top());
                let height = theme(b.screen).px(STRIP_HEIGHT);
                assert_eq!(parts.strip.height(), height, "{screen:?}");
                // Its largest button, wherever the parts beside it leave it.
                b.frame(vec![]);
                let side = theme(b.screen).px(40.0);
                let drawn = b.frame(vec![]);
                let play = drawn.boxes.iter().find(|(rect, clip)| {
                    *clip == parts.strip
                        && rect.size() == Vec2::splat(side)
                        && rect.center().x > parts.strip.left() + theme(b.screen).px(70.0)
                });
                let (play, _) = play.expect("play button");
                assert_eq!(b.click(play.center()), toggle, "{screen:?} {page:?}");
                assert_eq!(b.window.page(), Some(page));
                assert_eq!(b.through, 0);
            }
        }
    }

    #[test]
    fn a_window_at_rest_asks_for_no_frames() {
        for (screen, ..) in SCREENS {
            for page in PAGES {
                let mut b = Bench::new(screen, page);
                for _ in 0..10 {
                    b.frame(vec![]);
                }
                let rest = b.frame(vec![]);
                assert!(rest.find(page.title()).is_some());
                assert!(
                    rest.repaint > Duration::from_secs(60),
                    "{screen:?} {page:?}"
                );
            }
        }
    }

    #[test]
    fn a_closed_window_takes_no_clicks_and_no_frames() {
        let mut b = Bench::new([1920.0, 1080.0], Page::About);
        for _ in 0..10 {
            b.frame(vec![]);
        }
        b.window.close();
        // It fades out over a few frames.
        let fading = b.frame(vec![]);
        assert!(fading.find("Encore").is_some());
        assert_eq!(b.click(b.entry(0, true)), None);
        for _ in 0..5 {
            b.frame(vec![]);
        }
        let closed = b.frame(vec![]);
        assert!(closed.texts.is_empty() && closed.boxes.is_empty());
        assert!(closed.repaint > Duration::from_secs(60));
        let before = b.through;
        assert_eq!(b.click(b.entry(0, true)), None);
        assert_eq!(b.through, before + 1);
    }

    /// Checks that the page showing is inside its area in a window of size `screen`: what is
    /// drawn keeps to its width, none of its texts is cut off at a side, and what is too tall
    /// scrolls until `last` is there to read.
    fn assert_page_fits(b: &mut Bench, last: &str) {
        let screen = b.screen;
        let page = b.parts().page;
        let t = theme(screen);
        let inner = page.shrink2(Vec2::new(t.px(GAP_XL), 0.0)).expand(0.5);
        let on_page = |clip: &Rect| page.contains_rect(*clip);
        let mut drawn = b.frame(vec![]);
        for _ in 0..2 {
            let texts: Vec<&Text> = drawn.texts.iter().filter(|t| on_page(&t.clip)).collect();
            assert!(!texts.is_empty(), "{screen}");
            for text in texts {
                assert_ne!(text.text, "Unaligned", "{screen}");
                let across = text.rect.x_range();
                let fits =
                    inner.x_range().contains(across.min) && inner.x_range().contains(across.max);
                assert!(fits, "{screen} {:?} {:?}", text.text, text.rect);
            }
            for (rect, clip) in drawn.boxes.iter().filter(|(_, clip)| on_page(clip)) {
                let across = rect.intersect(*clip).x_range();
                assert!(page.x_range().contains(across.min), "{screen} {rect:?}");
                assert!(page.x_range().contains(across.max), "{screen} {rect:?}");
            }
            // To the end of the page.
            let over = Event::PointerMoved(page.center());
            let wheel = Event::MouseWheel {
                source: egui::MouseWheelSource::Wheel,
                unit: MouseWheelUnit::Page,
                delta: Vec2::new(0.0, -10.0),
                phase: TouchPhase::Move,
                modifiers: Modifiers::NONE,
            };
            b.frame(vec![over, wheel]);
            for _ in 0..30 {
                b.frame(vec![]);
            }
            drawn = b.frame(vec![]);
        }
        let end = drawn
            .find(last)
            .unwrap_or_else(|| panic!("{screen}: no {last}"));
        assert!(page.contains_rect(end.rect), "{screen} {:?}", end.rect);
    }

    #[test]
    fn about_fits_its_area_at_every_size() {
        for (screen, ..) in SCREENS {
            assert_page_fits(&mut Bench::new(screen, Page::About), "Online lyrics");
        }
    }

    #[test]
    fn shortcuts_fit_their_area_at_every_size() {
        for (screen, ..) in SCREENS {
            assert_page_fits(&mut Bench::new(screen, Page::Shortcuts), "Quit");
        }
    }

    #[test]
    fn shortcuts_line_up_in_one_column_or_two() {
        let columns = [1, 2, 2, 2, 2, 2];
        for ((screen, ..), columns) in SCREENS.into_iter().zip(columns) {
            let mut b = Bench::new(screen, Page::Shortcuts);
            let drawn = b.frame(vec![]);
            let t = theme(b.screen);
            // What is cut off at the edges of the page; the rest of it scrolls.
            let page = b.parts().page;
            let texts = drawn.texts.iter();
            let on_page: Vec<&Text> = texts.filter(|t| page.contains_rect(t.clip)).collect();
            let mut lefts = [None; 2];
            let mut end = 0.0_f32;
            for shortcut in shortcuts::SHORTCUTS {
                let text = on_page.iter().find(|t| t.text == shortcut.description);
                let text = text.unwrap_or_else(|| panic!("no {}", shortcut.description));
                let first = matches!(shortcut.group, Group::Playback | Group::Display);
                let column = usize::from(columns == 2 && !first);
                let left = text.rect.left();
                assert_eq!(*lefts[column].get_or_insert(left), left, "{}", text.text);
                if column == 0 {
                    end = end.max(text.rect.right());
                }

                // Its keys end before it.
                let from = [page.left(), page.center().x][column];
                let keys = on_page.iter().filter(|key| {
                    let level = (key.rect.center().y - text.rect.center().y).abs() < t.px(4.0);
                    level && (from..left).contains(&key.rect.left())
                });
                let ends: Vec<f32> = keys.map(|key| key.rect.right()).collect();
                assert!(!ends.is_empty(), "{screen:?} {}", text.text);
                let room = left - t.px(GAP_M);
                assert!(ends.iter().all(|end| *end <= room), "{}", text.text);
            }
            // The keys of the second column start well after the first.
            let first_keys = page.left() + t.px(GAP_XL + GAP_L);
            let step = lefts[1].zip(lefts[0]).map(|(second, first)| second - first);
            let apart = step.map(|step| first_keys + step - end >= t.px(2.0 * GAP_L));
            assert_eq!(apart, (columns == 2).then_some(true), "{screen:?}");
        }
    }

    #[test]
    fn each_page_keeps_its_place() {
        let mut b = Bench::new([640.0, 480.0], Page::Shortcuts);
        assert_page_fits(&mut b, "Quit");
        let page = b.parts().page;
        let shows = |b: &mut Bench, text| {
            b.frame(vec![]);
            let drawn = b.frame(vec![]);
            let shown = drawn.find(text).expect("text");
            page.contains_rect(shown.rect)
        };
        b.window.open(Page::About);
        assert!(shows(&mut b, "Frame rate"));
        b.window.open(Page::Shortcuts);
        assert!(shows(&mut b, "Quit"));
    }

    #[test]
    fn toasts_take_clicks_above_the_open_window() {
        let long = Duration::from_secs(600);
        for (screen, ..) in SCREENS {
            for page in PAGES {
                let mut b = Bench::new(screen, page);
                let folder = std::path::PathBuf::from("/srv/media/clips");
                b.toasts.push(Toast::new("Plain", long));
                b.toasts
                    .push(Toast::new("Saved", long).opens(folder.clone()));
                b.progress = Some(Progress {
                    title: "Exporting".into(),
                    fraction: 0.4,
                    queued: 0,
                });
                for _ in 0..10 {
                    b.frame(vec![]);
                }
                let drawn = b.frame(vec![]);
                let at = |text| drawn.find(text).expect("toast").rect;
                let t = theme(b.screen);
                let middle = b.screen.x / 2.0;

                // On its text, and beside that.
                let text = at("Saved");
                for saved in [text.center(), Pos2::new(middle, text.center().y)] {
                    let open = Some(Clicked::Open(folder.clone()));
                    assert_eq!(b.click_any(saved), (None, open), "{screen:?}");
                }
                // The cancel button is at the end of the title's line.
                let line = at("Exporting");
                let right = middle + t.px(320.0) / 2.0 - t.px(GAP_L);
                let cancel = Pos2::new(right - line.height() / 2.0, line.center().y);
                let cancelled = Some(Clicked::Cancel);
                assert_eq!(b.click_any(cancel), (None, cancelled), "{screen:?}");
                // The rest neither does anything nor closes the window.
                let plain = Pos2::new(middle + t.px(100.0), at("Plain").center().y);
                for nothing in [plain, line.left_center(), at("Plain").center()] {
                    assert_eq!(b.click_any(nothing), (None, None), "{screen:?} {nothing}");
                }
                assert_eq!(b.through, 0);
                // Beside the toasts a click still closes the window.
                let beside = Pos2::new(5.0, 5.0);
                assert_eq!(b.click_any(beside), (Some(Choice::Close), None));
            }
        }
    }

    #[test]
    fn about_never_shows_the_password() {
        for (host, shown) in [
            ("hunter2@media.lan", "media.lan:6600"),
            ("hunter2@hunter2@media.lan", "media.lan:6600"),
            ("hunter2@/run/mpd/socket", "/run/mpd/socket:6600"),
            ("hunter2@", "localhost:6600"),
            ("media.lan", "media.lan:6600"),
        ] {
            // As the settings are read, and with the password left in the host.
            for left_in in [false, true] {
                let mut b = Bench::new([1920.0, 1080.0], Page::About);
                b.config = config(host);
                if left_in && !host.ends_with('@') {
                    b.config.mpd_host = host.to_owned();
                }
                let drawn = b.frame(vec![]);
                assert!(drawn.find(shown).is_some(), "{host}");
                for text in &drawn.texts {
                    assert!(!text.text.contains("hunter2"), "{host} {:?}", text.text);
                }
            }
        }
    }
}
