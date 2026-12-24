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

pub use super::pages::Choice;
pub use menu_button::MenuButton;
pub use strip::{Playing, HEIGHT as STRIP_HEIGHT};

use super::kit::{
    self, icon_button, side, title_font, Icon, Material, CONTROL_HEIGHT, GAP_L, GAP_M, GAP_S,
    GAP_XL, NAV_HEIGHT,
};
use super::pages::{about, display, now_playing, shortcuts, Env, Page};
use super::panel_theme::PanelTheme;
use super::widgets::{ease, lerp};
use super::with_alpha;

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
/// The same for the Display page. Its cards are narrow, and side by side all of them show in a
/// window docked above or below the lyrics.
const DISPLAY_COLUMNS: f32 = 780.0;

/// Width of a docked window beside the lyrics, and the least that it leaves of Encore's.
const DOCKED_WIDTH: f32 = 640.0;
const FREE_WIDTH: f32 = 480.0;
/// Height of one above or below them, and the least that it leaves.
const DOCKED_HEIGHT: f32 = 480.0;
const FREE_HEIGHT: f32 = 400.0;

/// Opacity of the scrim over the layout, and while the window is docked.
const SCRIM: f32 = 130.0 / 255.0;
const DOCKED_SCRIM: f32 = 30.0 / 255.0;
/// Seconds that the window takes to move between two places.
const MOVE: f32 = 0.25;
const ID: &str = "app-window";
/// Seconds that the window takes to fade in or out.
const FADE: f32 = 0.15;

/// The side and the end of Encore's window that a docked window goes to, clear of the lyrics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Prefer {
    /// Right, not left, where there is room beside the lyrics.
    pub right: bool,
    /// At the bottom, not at the top, where there is room only above or below them.
    pub bottom: bool,
}

/// The edge that a docked window is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dock {
    Left,
    Right,
    Top,
    Bottom,
}

/// Where the window is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub rect: Rect,
    /// `None` when it is in the middle.
    pub dock: Option<Dock>,
    /// The sidebar has icons alone.
    pub sidebar_icons: bool,
}

/// Where the window is on `screen`, the whole of Encore's window, with its sizes scaled by
/// `scale`. When it is to be `docked`, it goes to the edges that `prefer` names if it leaves enough
/// of the display free there: to the side, or else to the top or the bottom of a tall window.
pub fn placement(screen: Rect, scale: f32, docked: bool, prefer: Prefer) -> Placement {
    let narrow = screen.width() < NARROW * scale;
    let height = if narrow { TALL } else { SIZE.y };
    let most = Vec2::new(SIZE.x, height) * scale;
    let room = screen.size() - Vec2::splat(2.0 * EDGE * scale);
    let size = most.min(room).max(Vec2::ZERO).floor();
    let beside = Vec2::new((DOCKED_WIDTH * scale).floor(), size.y);
    let across = Vec2::new(size.x, (DOCKED_HEIGHT * scale).floor().min(size.y));
    let free = screen.size() - Vec2::splat(EDGE * scale) - Vec2::new(beside.x, across.y);
    let (dock, size) = if docked && free.x >= FREE_WIDTH * scale {
        let side = if prefer.right {
            Dock::Right
        } else {
            Dock::Left
        };
        (Some(side), beside)
    } else if docked && screen.height() > screen.width() && free.y >= FREE_HEIGHT * scale {
        let end = if prefer.bottom {
            Dock::Bottom
        } else {
            Dock::Top
        };
        (Some(end), across)
    } else {
        (None, size)
    };
    let align = match dock {
        None => Align2::CENTER_CENTER,
        Some(Dock::Left) => Align2::LEFT_CENTER,
        Some(Dock::Right) => Align2::RIGHT_CENTER,
        Some(Dock::Top) => Align2::CENTER_TOP,
        Some(Dock::Bottom) => Align2::CENTER_BOTTOM,
    };
    let inside = screen.shrink(EDGE * scale);
    let corner = align.align_size_within_rect(size, inside);
    Placement {
        rect: Rect::from_min_size(corner.min.floor(), size),
        dock,
        sidebar_icons: narrow || dock.is_some(),
    }
}

/// The window on its way between two places, or at rest in one.
#[derive(Clone, Copy, Debug)]
struct Place {
    rect: Rect,
    /// Width of the sidebar.
    sidebar: f32,
    /// Where it comes to rest. The page is laid out for that all along.
    rest: Placement,
}

impl Place {
    /// `moved` of the way from the place `from`, where `rest` is the one that the window goes to.
    fn between(
        from: Placement,
        to: Placement,
        rest: Placement,
        moved: f32,
        t: &PanelTheme,
    ) -> Self {
        let rect = from.rect.lerp_towards(&to.rect, moved);
        Self {
            rect: Rect::from_min_size(rect.min.round(), rect.size().round()),
            sidebar: lerp(sidebar_width(from, t), sidebar_width(to, t), moved).round(),
            rest,
        }
    }
}

fn sidebar_width(place: Placement, t: &PanelTheme) -> f32 {
    t.px(if place.sidebar_icons {
        sidebar::ICONS_WIDTH
    } else {
        sidebar::WIDTH
    })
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
    /// The parts of a window over `rect` whose sidebar is `sidebar` wide.
    fn of(rect: Rect, sidebar: f32, t: &PanelTheme) -> Self {
        let (sidebar, rest) = rect.split_left_right_at_x(rect.left() + sidebar);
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
    /// Where it docks: what suits the display, or did when it docked.
    prefer: Prefer,
}

impl Default for AppWindow {
    fn default() -> Self {
        Self {
            open: false,
            page: Page::NowPlaying,
            prefer: Prefer::default(),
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
        self.open.then(|| self.rest(ctx, t).rect)
    }

    /// Where the window comes to rest with the page it shows.
    fn rest(&self, ctx: &Context, t: &PanelTheme) -> Placement {
        let docked = self.page.docks();
        placement(ctx.content_rect(), t.scale, docked, self.prefer)
    }

    /// How far the window has faded in, from 0 to 1.
    fn shown(&self, ctx: &Context) -> f32 {
        ctx.animate_bool_with_time(Id::unique(ID), self.open, FADE)
    }

    /// How far the window has moved from the middle to where it docks, from 0 to 1. It moves only
    /// while it is there in full, so one that opens is in its place at once.
    fn docked(&self, ctx: &Context, t: &PanelTheme) -> f32 {
        let docked = self.rest(ctx, t).dock.is_some();
        let time = if self.shown(ctx) < 1.0 { 0.0 } else { MOVE };
        ctx.animate_bool_with_time(Id::unique(ID).with("dock"), docked, time)
    }

    /// Follows the edges that suit the display best, `prefer`, while the window is not docked. A
    /// docked one stays where it is, whatever is changed in it.
    pub fn follow(&mut self, ctx: &Context, t: &PanelTheme, prefer: Prefer) {
        if self.shown(ctx) <= 0.0 || self.docked(ctx, t) <= 0.0 {
            self.prefer = prefer;
        }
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
        let docked = ease(self.docked(ctx, t));
        let shown = ease(self.shown(ctx));
        if shown <= 0.0 {
            return None;
        }
        let [from, to] =
            [false, true].map(|docked| placement(ctx.content_rect(), t.scale, docked, self.prefer));
        let place = Place::between(from, to, self.rest(ctx, t), docked, t);
        let scrim = shown * lerp(SCRIM, DOCKED_SCRIM, docked);
        let choice = t.scope(ctx, || {
            let contents = |ui: &mut Ui| contents(ui, t, place, self.page, env, playing);
            self.show_modal(ctx, t, material, [shown, scrim], place.rect, contents)
        });
        choice.filter(|_| self.open)
    }

    fn show_modal(
        &self,
        ctx: &Context,
        t: &PanelTheme,
        material: &Material<'_>,
        [shown, scrim]: [f32; 2],
        rect: Rect,
        contents: impl FnOnce(&mut Ui) -> Option<Choice>,
    ) -> Option<Choice> {
        let id = Id::unique(ID);
        let area = Area::new(id)
            .kind(UiKind::Modal)
            .sense(Sense::hover())
            .order(Order::Foreground)
            .fixed_pos(rect.min)
            .default_size(rect.size())
            .constrain(false)
            .interactable(self.open)
            .fade_in(false);
        let modal = Modal::new(id)
            .area(area)
            .frame(Frame::NONE)
            .backdrop_color(with_alpha(t.scrim, scrim))
            .show(ctx, |ui| {
                ui.multiply_opacity(shown);
                ui.allocate_exact_size(rect.size(), Sense::hover());
                ui.painter().add(material.base(ctx, t, rect));
                contents(ui)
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
    place: Place,
    page: Page,
    env: &Env<'_>,
    playing: &Playing<'_>,
) -> Option<Choice> {
    let parts = Parts::of(place.rect, place.sidebar, t);
    ui.painter().add(side(t, parts.sidebar));
    let mut ui_side = part(ui, "sidebar", parts.sidebar);
    // The labels go only once the sidebar has no room for them.
    let icons = place.sidebar <= t.px(sidebar::ICONS_WIDTH);
    let choice = sidebar::show(&mut ui_side, t, page, icons, env);
    let closed = header(ui, t, parts.header, page.title());
    ui.painter().add(kit::strip(t, parts.strip));
    let mut ui_strip = part(ui, "strip", parts.strip);
    let command = strip::show(&mut ui_strip, t, env.player, playing, false);

    // Moving, the window uncovers or cuts off a page that is as wide as it will be at rest.
    let rest = Parts::of(place.rest.rect, sidebar_width(place.rest, t), t).page;
    let width = rest.width();
    let mut body = part(ui, "page", parts.page.with_max_x(parts.page.left() + width));
    body.shrink_clip_rect(parts.page);
    let two = if page == Page::Display {
        DISPLAY_COLUMNS
    } else {
        TWO_COLUMNS
    };
    let columns = if width < t.px(two) { 1 } else { 2 };
    let height = rest.height() - t.px(PAGE_TOP) - t.px(GAP_XL);
    let mut chosen = None;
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
                    Page::NowPlaying => {
                        chosen = now_playing::show(ui, t, env, height, columns);
                    }
                    Page::Display => {
                        chosen =
                            display::show(ui, t, env.settings, height, columns).map(Choice::Set);
                    }
                    Page::Shortcuts => shortcuts::show(ui, t),
                    Page::About => about::show(ui, t, env, columns),
                    // Dialogs of their own, which the window makes room for.
                    Page::Lyrics | Page::Export => {}
                });
        });
    choice
        .or(chosen)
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
    use crate::app::settings::Settings;
    use crate::art;
    use crate::config::{Config, FontEntry, LyricsAlign, LyricsFlow, LyricsWriting};
    use crate::export::render::Renderer;
    use crate::layout::Layout;
    use crate::player::{Origin, PlayState, PlayerState, SongInfo};
    use crate::ui::fonts::{DisplayFonts, Status, TextLook};
    use crate::ui::kit::Script;
    use crate::ui::panel_theme::{is_light, theme_named};
    use crate::ui::toasts::{Progress, Toast, Toasts};
    use crate::ui::{ArtView, View};

    fn page_named(name: &str) -> Page {
        let mut pages = Page::ALL.into_iter();
        let page = pages.find(|p| p.title().to_lowercase() == name);
        page.expect("a page")
    }

    /// The settings with a list of display fonts, one of which is missing, or with `one` alone.
    fn settings(config: &Config, one: bool) -> Settings {
        let file =
            |name: &str| concat!(env!("CARGO_MANIFEST_DIR"), "/assets/font/").to_owned() + name;
        let mut fonts = vec!["Figtree".to_owned()];
        if !one {
            let files = [
                "LexendDeca-Regular.ttf",
                "Caveat.ttf",
                "CrimsonPro.ttf",
                "Gone.ttf",
            ];
            fonts.extend(files.map(file));
        }
        let fonts: Vec<FontEntry> = fonts.into_iter().map(FontEntry::plain).collect();
        let mut fonts = DisplayFonts::new(&fonts, 0, None, || {});
        let start = std::time::Instant::now();
        while fonts.entries().any(|font| font.status == Status::Loading) {
            assert!(start.elapsed().as_secs() < 10, "still loading");
            fonts.poll();
            std::thread::yield_now();
        }
        Settings::new(config, fonts, TextLook::default())
    }

    /// Renders Encore with the app window open to the PNG named by `ENCORE_WINDOW_SNAPSHOT`, or
    /// `window.png` in the temp folder. `ENCORE_WINDOW_SNAPSHOT_PAGE` names the page, `about` by
    /// default, or is `none` for a closed window. With `_FROM`, another page, the window is on its
    /// way from there. `_LAYOUT` gives the layout behind it by its id,
    /// `_FRAME=<width>x<height>` sets the size, 1920x1080 by default, `_COVER=<image file>` gives
    /// the cover and `_THEME=dark|light|cover` picks the theme. `_NEXT=<image file>` gives the next
    /// song a cover, and `_NEXT=off` leaves it out. `_SOURCE=mpris` takes a player that does not
    /// tell what comes next. With `_SONG=off` nothing is playing, and with `_SONG=none` there is no
    /// player. `_ALBUM=off` leaves out the album, `_ALIGN=left` puts the lyrics on the left,
    /// `_TINT=off` turns the album colours off, and `_FONTS=one` leaves one display font.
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
        let page = (page != "none").then(|| page_named(&page));
        let from = env("FROM").map(|page| page_named(&page));
        let mut toasts = Toasts::default();
        let ttl = Duration::from_secs(8);
        let saved = "Saved: Marlow Fern - Lanterns Over Water (0m26-0m41) 9x16.mp4";
        let count = env("TOASTS").map_or(0, |n| n.parse().expect("a number"));
        for i in 0..count {
            toasts.push(match i % 3 {
                0 => Toast::new("Display font: Figtree", ttl),
                1 => Toast::new("In 0:41", ttl).detail("Press e to export"),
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
        if env("ALBUM").is_some() {
            song.album.clear();
        }
        let play = match env("PLAY").as_deref() {
            Some("paused") => PlayState::Paused,
            _ => PlayState::Playing,
        };
        let next = env("NEXT");
        let mut player = PlayerState::snapshot(song.clone(), Duration::from_secs(41), play);
        player.queue_len = 48;
        player.source = Some("MPD".into());
        player.repeat = true;
        if next.as_deref() != Some("off") {
            player.next = Some(SongInfo {
                id: 2,
                file: "Ada Quill/Paper Maps/03 Everything North of Here.flac".into(),
                title: "Everything North of Here".into(),
                artist: "Ada Quill".into(),
                album: "Paper Maps".into(),
                duration: Some(Duration::from_secs(187)),
                origin: Origin::Mpd,
            });
        }
        if env("SOURCE").is_some() {
            song.origin = Origin::Mpris { art_url: None };
            player.current = Some(song.clone());
            player.next = None;
            player.source = Some("MPRIS: spotify".into());
        }
        match env("SONG").as_deref() {
            Some("off") => player.current = None,
            Some("none") => player = PlayerState::default(),
            _ => {}
        }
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
        let mut settings = settings(&config, env("FONTS").is_some());
        settings.layout = layout;
        settings.tint = env("TINT").is_none();
        settings.motion = false;
        settings.artist_bg.clear();
        if env("ALIGN").is_some() {
            settings.lyrics_align.insert(layout, LyricsAlign::Left);
        }
        let next_cover = next.filter(|next| next != "off").map(|path| {
            let cover = image::open(path).expect("cover").thumbnail(192, 192);
            let cover = art::cover_images(cover, None).cover;
            let file = player.next.as_ref().map_or("", |next| &next.file);
            art::upload_thumb(r.ctx(), file, cover)
        });
        let cover = env("COVER").map(|path| {
            let cover = image::open(path).expect("cover");
            art::upload(r.ctx(), &song.file, art::cover_images(cover, None))
        });
        let art = ArtView {
            current: cover.as_ref(),
            fade: 1.0,
            ..Default::default()
        };
        let material = Material::new(art, settings.tint);
        settings.window_theme = theme_named("ENCORE_WINDOW_SNAPSHOT_THEME");
        let light = is_light(settings.window_theme, &art);
        let size = Vec2::new(w as f32, h as f32);
        let theme = material.theme(light, size);
        let shown = Env {
            config: &config,
            settings: &settings,
            player: &player,
            lyrics: Some(&lyrics),
            layout,
            font: "Figtree",
            fullscreen: true,
            art_file: cover.as_ref().map(|art| art.song_file.as_str()),
            art,
            next_cover: next_cover.as_ref(),
        };
        let playing = Playing {
            position: player.elapsed(),
            cover: cover.as_ref(),
        };
        // The pointer moves in the first frames, over the button or beside it.
        let events = Arc::new(Mutex::new(vec![]));
        r.ctx().add_plugin(Script(Arc::clone(&events)));
        let mut menu_button = MenuButton::default();
        let pointer = env("MENU").map(|state| match state.as_str() {
            "hovered" => Pos2::ZERO + Vec2::splat(theme.px(GAP_XL)),
            _ => Pos2::new(size.x / 2.0, size.y * 0.75),
        });
        let mut pixels = Vec::new();
        for i in 0..20 {
            // It opens in the second frame, and is halfway to another place in the last one.
            let opened = match i {
                1 => from.or(page),
                16 => page,
                _ => None,
            };
            if let Some(page) = opened {
                steer(&mut window, chosen(Choice::Page(page)));
                assert_eq!(window.page(), Some(page), "not a page of the window");
            }
            if let Some(to) = pointer.filter(|_| i < 2) {
                let at = to - Vec2::splat((1 - i) as f32);
                *events.lock().expect("events") = vec![Event::PointerMoved(at)];
            }
            let frame = r.render_frame(f64::from(i) / 30.0, 1.0 / 30.0, |ui| {
                let view = View {
                    player: &player,
                    art,
                    next_cover: None,
                    show_clock: settings.clock,
                    lyrics_enabled: settings.lyrics_enabled,
                    lyrics: lyrics.clone(),
                    singers: None,
                    notes: None,
                    notes_missing: false,
                    now: Default::default(),
                    capture: false,
                    motion: settings.motion,
                    artist_bg: false,
                    tint: settings.tint,
                    skip_buttons: settings.skip_buttons,
                    lyrics_align: settings.lyrics_align(),
                    lyrics_flow: LyricsFlow::Stacked,
                    lyrics_writing: LyricsWriting::Ahead,
                    sizes: Default::default(),
                    up_next_size: 1.0,
                };
                (layout.draw)(ui, &view);
                let ctx = ui.ctx().clone();
                menu_button.show(&ctx, &theme, window.page().is_some());
                window.follow(&ctx, &theme, settings.prefer());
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

    use egui::{
        CursorIcon, Event, Key, Modifiers, MouseWheelUnit, PointerButton, RawInput, Shape,
        TextureId, TouchPhase,
    };
    use encore::lyrics::LyricsState;

    use super::*;
    use crate::app::keys::{chosen, key_action, Action, Open, Press};
    use crate::app::settings::{Change, Settings};
    use crate::art::Thumb;
    use crate::config::{
        Config, FontEntry, LyricsAlign, LyricsFlow, LyricsWriting, Source, WindowTheme,
    };
    use crate::layout::Layout;
    use crate::player::{Command, Origin, PlayState, PlayerState, SongInfo};
    use crate::ui::fonts::{DisplayFonts, Status, TextLook};
    use crate::ui::pages::shortcuts::Group;
    use crate::ui::panel_theme::is_light;
    use crate::ui::toasts::{Clicked, Progress, Toast, Toasts};
    use crate::ui::{ArtView, View};

    /// The pages that the window shows itself.
    const PAGES: [Page; 4] = [
        Page::NowPlaying,
        Page::Display,
        Page::Shortcuts,
        Page::About,
    ];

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

    /// Where the window is with a page that does not dock.
    fn centred(screen: Rect, scale: f32) -> Placement {
        placement(screen, scale, false, Prefer::default())
    }

    fn whole(screen: Vec2) -> Rect {
        Rect::from_min_size(Pos2::ZERO, screen)
    }

    #[test]
    fn the_window_is_centred_inside_its_margins() {
        for (screen, size, icons) in SCREENS {
            let screen = Vec2::from(screen);
            let scale = theme(screen).scale;
            let place = centred(whole(screen), scale);
            assert_eq!(place.dock, None, "{screen}");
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
        let size = |w, h| centred(whole(Vec2::new(w, h)), 1.0).rect.size();
        assert_eq!(size(979.0, 1400.0), Vec2::new(931.0, 1100.0));
        assert_eq!(size(980.0, 1400.0), Vec2::new(932.0, 800.0));
        assert_eq!(size(20.0, 20.0), Vec2::ZERO);
    }

    const PREFER: [Prefer; 4] = [
        Prefer {
            right: false,
            bottom: false,
        },
        Prefer {
            right: false,
            bottom: true,
        },
        Prefer {
            right: true,
            bottom: false,
        },
        Prefer {
            right: true,
            bottom: true,
        },
    ];

    #[test]
    fn a_docked_window_leaves_enough_of_the_display_free() {
        // Whether there is room beside the lyrics, and above or below them.
        let room = [
            (false, false),
            (false, true),
            (true, false),
            (true, false),
            (false, true),
            (true, false),
        ];
        for ((screen, ..), (beside, across)) in SCREENS.into_iter().zip(room) {
            let screen = whole(Vec2::from(screen));
            let scale = theme(screen.size()).scale;
            for prefer in PREFER {
                let place = placement(screen, scale, true, prefer);
                let middle = centred(screen, scale);
                let rect = place.rect;
                assert!(screen.shrink(EDGE * scale).contains_rect(rect), "{place:?}");
                let side = if prefer.right {
                    Dock::Right
                } else {
                    Dock::Left
                };
                let end = if prefer.bottom {
                    Dock::Bottom
                } else {
                    Dock::Top
                };
                if beside {
                    assert_eq!(place.dock, Some(side), "{screen}");
                    let size = Vec2::new(640.0 * scale, middle.rect.height());
                    assert_eq!(rect.size(), size, "{screen}");
                    let (free, edge) = if prefer.right {
                        (rect.left(), screen.right() - rect.right())
                    } else {
                        (screen.right() - rect.right(), rect.left())
                    };
                    assert!(free >= 480.0 * scale, "{screen} {free}");
                    assert_eq!(edge, EDGE * scale, "{screen}");
                } else if across {
                    assert_eq!(place.dock, Some(end), "{screen}");
                    let size = Vec2::new(middle.rect.width(), 480.0 * scale);
                    assert_eq!(rect.size(), size, "{screen}");
                    let (free, edge) = if prefer.bottom {
                        (rect.top(), screen.bottom() - rect.bottom())
                    } else {
                        (screen.bottom() - rect.bottom(), rect.top())
                    };
                    assert!(free >= 400.0 * scale, "{screen} {free}");
                    assert_eq!(edge, EDGE * scale, "{screen}");
                } else {
                    assert_eq!(place, middle, "{screen}");
                }
                let docked = beside || across;
                assert!(!docked || place.sidebar_icons, "{screen}");
                // A page that does not dock is in the middle, whatever is preferred.
                assert_eq!(placement(screen, scale, false, prefer), middle);
            }
        }
    }

    #[test]
    fn a_window_docks_from_the_least_room_on() {
        let dock = |w, h| placement(whole(Vec2::new(w, h)), 1.0, true, Prefer::default()).dock;
        assert_eq!(dock(1144.0, 720.0), Some(Dock::Left));
        assert_eq!(dock(1143.0, 720.0), None);
        assert_eq!(dock(800.0, 904.0), Some(Dock::Top));
        assert_eq!(dock(800.0, 903.0), None);
        // Only a tall window has the lyrics above or below.
        assert_eq!(dock(1000.0, 1001.0), Some(Dock::Top));
        assert_eq!(dock(1000.0, 1000.0), None);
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

    fn fonts(list: &[&str]) -> DisplayFonts {
        let list: Vec<FontEntry> = list.iter().map(|font| FontEntry::plain(*font)).collect();
        DisplayFonts::new(&list, 0, None, || {})
    }

    /// The settings that Encore starts with, and these display fonts.
    fn settings(list: &[&str]) -> Settings {
        Settings::new(&config("localhost"), fonts(list), TextLook::default())
    }

    fn layout(id: &str) -> Layout {
        Layout::from_id(id).expect(id)
    }

    /// The window in an egui context without a screen, over a layout that takes every click.
    struct Bench {
        ctx: Context,
        screen: Vec2,
        time: f64,
        window: AppWindow,
        config: Config,
        settings: Settings,
        player: PlayerState,
        fullscreen: bool,
        toasts: Toasts,
        progress: Option<Progress>,
        next_cover: Option<Thumb>,
        art_file: Option<String>,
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
        /// Those of them that can be seen and are no shadows.
        solid: Vec<(Rect, Rect)>,
        /// Pictures that boxes are filled with.
        pictures: Vec<TextureId>,
        repaint: Duration,
    }

    impl Drawn {
        fn find(&self, text: &str) -> Option<&Text> {
            self.texts.iter().find(|t| t.text == text)
        }

        fn has(&self, text: &str) -> bool {
            self.find(text).is_some()
        }

        /// The largest text that says this, such as the title of the page.
        fn title(&self, text: &str) -> Rect {
            let texts = self.texts.iter().filter(|t| t.text == text);
            let height = |t: &&Text| t.rect.height();
            let largest = texts.max_by(|a, b| height(a).total_cmp(&height(b)));
            largest.expect("title").rect
        }

        fn add(&mut self, shape: &Shape, clip: Rect) {
            match shape {
                Shape::Vec(shapes) => shapes.iter().for_each(|s| self.add(s, clip)),
                Shape::Text(t) => self.texts.push(Text {
                    text: t.galley.text().to_owned(),
                    rect: t.galley.rect.translate(t.pos.to_vec2()),
                    clip,
                }),
                Shape::Rect(r) => {
                    self.boxes.push((r.rect, clip));
                    if r.blur_width == 0.0 && r.fill != egui::Color32::TRANSPARENT {
                        self.solid.push((r.rect, clip));
                    }
                    let picture = r.brush.as_ref().map(|brush| brush.fill_texture_id);
                    self.pictures.extend(picture);
                }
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
                settings: settings(&["Figtree"]),
                player,
                fullscreen: true,
                toasts: Toasts::default(),
                progress: None,
                next_cover: None,
                art_file: Some("Marlow Fern/Cover.flac".into()),
                through: 0,
            };
            // The first frame only measures the window.
            bench.frame(vec![]);
            bench
        }

        fn parts(&self) -> Parts {
            let t = theme(self.screen);
            let place = self.window.rest(&self.ctx, &t);
            Parts::of(place.rect, sidebar_width(place, &t), &t)
        }

        fn frame(&mut self, events: Vec<Event>) -> Drawn {
            self.time += 0.05;
            let input = RawInput {
                screen_rect: Some(whole(self.screen)),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let light = is_light(self.settings.window_theme, &ArtView::default());
            let t = PanelTheme::new(None, light, self.screen);
            let mut drawn = Drawn::default();
            let lyrics = LyricsState::NotFound;
            let mut output = self.ctx.run_ui(input, |ui| {
                let layout = ui.interact(whole(self.screen), Id::unique("layout"), Sense::click());
                self.through += usize::from(layout.clicked());
                let env = Env {
                    config: &self.config,
                    settings: &self.settings,
                    player: &self.player,
                    lyrics: Some(&lyrics),
                    layout: self.settings.layout,
                    font: "Figtree",
                    fullscreen: self.fullscreen,
                    art_file: self.art_file.as_deref(),
                    art: ArtView::default(),
                    next_cover: self.next_cover.as_ref(),
                };
                let playing = Playing {
                    position: self.player.elapsed(),
                    cover: None,
                };
                let ctx = ui.ctx().clone();
                let material = Material::default();
                self.window.follow(&ctx, &t, self.settings.prefer());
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
                parts.sidebar.left_center() + Vec2::new(4.0, 0.0),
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

    /// More than any page shows of it.
    fn endless() -> String {
        "Unaligned harbours and tides ".repeat(9).trim().to_owned()
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Queue {
        Next,
        End,
        /// The player does not tell what comes next.
        Untold,
    }

    /// Has `b` play a song called `title` with what comes next.
    fn play(b: &mut Bench, title: &str, queue: Queue) {
        let current = b.player.current.as_mut().expect("song");
        current.title = title.to_owned();
        current.artist = title.to_owned();
        current.origin = match queue {
            Queue::Untold => Origin::Mpris { art_url: None },
            _ => Origin::Mpd,
        };
        b.player.next = (queue == Queue::Next).then(song);
    }

    /// The Now playing page as it is drawn.
    struct Shown {
        /// The song is below its cover, not beside it.
        poster: bool,
        cover: Rect,
        /// From the end of what it shows to the end of the page.
        empty: f32,
    }

    fn now_playing(b: &mut Bench) -> Shown {
        b.frame(vec![]);
        let drawn = b.frame(vec![]);
        let page = b.parts().page;
        let title = &b.player.current.as_ref().expect("song").title;
        let on_page = |text: &&Text| page.contains_rect(text.clip) && text.text == *title;
        let title = drawn.texts.iter().find(on_page).expect("title").rect;
        let boxes = drawn.solid.iter().filter(|(_, clip)| *clip == page);
        let boxes: Vec<Rect> = boxes.map(|(rect, _)| *rect).collect();
        let square = |r: &&Rect| (r.width() - r.height()).abs() < 1.5 && r.width() > 100.0;
        let cover = boxes.iter().filter(square);
        let cover = cover.min_by(|a, b| a.top().total_cmp(&b.top()));
        let cover = *cover.expect("cover");
        let end = boxes.iter().map(|r| r.bottom()).fold(0.0, f32::max);
        Shown {
            poster: title.top() > cover.bottom(),
            cover,
            empty: page.bottom() - end,
        }
    }

    #[test]
    fn now_playing_fits_its_area_at_every_size() {
        let screens = SCREENS.map(|(screen, ..)| screen);
        let others = [
            [860.0, 998.0],
            [979.0, 998.0],
            [981.0, 998.0],
            [700.0, 1100.0],
            [640.0, 1200.0],
        ];
        let mut posters = vec![];
        for screen in screens.into_iter().chain(others) {
            for title in ["Lanterns Over Water", &endless()] {
                for queue in [Queue::Next, Queue::End, Queue::Untold] {
                    let mut b = Bench::new(screen, Page::NowPlaying);
                    play(&mut b, title, queue);
                    let shown = now_playing(&mut b);
                    let t = theme(b.screen);
                    if shown.poster {
                        posters.push((screen, title.len() < 20, queue));
                        assert!(shown.empty.abs() <= t.px(GAP_XL) + 1.0, "{screen:?}");
                        let page = b.parts().page;
                        assert!((shown.cover.center().x - page.center().x).abs() < 1.0);
                        // Its shadow is whole.
                        assert!(shown.cover.left() - page.left() >= t.px(GAP_XL) - 1.0);
                    }
                    assert_page_fits(&mut b, "Repeat");
                }
            }
        }
        let is = |screen, short, queue| posters.contains(&(screen, short, queue));
        for queue in [Queue::Next, Queue::End, Queue::Untold] {
            for screen in [[909.0, 998.0], [860.0, 998.0], [979.0, 998.0]] {
                assert!(is(screen, true, queue) && is(screen, false, queue));
            }
            assert!(is([981.0, 998.0], true, queue));
            for screen in [[640.0, 480.0], [1280.0, 720.0], [1920.0, 1080.0]] {
                assert!(!is(screen, true, queue) && !is(screen, false, queue));
            }
        }
    }

    #[test]
    fn now_playing_is_a_poster_from_its_limits_on() {
        // Where the cover beside the song would leave a hole below it.
        let mut b = Bench::new([909.0, 700.0], Page::NowPlaying);
        play(&mut b, "Lanterns Over Water", Queue::Next);
        let mut last: Option<Shown> = None;
        let mut changes = 0;
        for height in (700..=998).step_by(2) {
            b.screen.y = height as f32;
            let shown = now_playing(&mut b);
            let hole = 80.0 + GAP_XL;
            if !shown.poster {
                assert!(shown.empty < hole + 1.0, "{height} {}", shown.empty);
            } else if last.as_ref().is_some_and(|last| !last.poster) {
                changes += 1;
                let before = last.as_ref().map_or(0.0, |last| last.empty);
                assert!(before > hole - 4.0, "{height} {before}");
            }
            assert!(shown.poster || last.is_none_or(|last| !last.poster));
            last = Some(shown);
        }
        assert_eq!(changes, 1);

        // Where the texts leave it a large cover.
        let mut b = Bench::new([981.0, 998.0], Page::NowPlaying);
        play(&mut b, "Lanterns Over Water", Queue::Next);
        let short = now_playing(&mut b);
        assert!(short.poster && short.cover.width() >= 300.0);
        play(&mut b, &endless(), Queue::Next);
        assert!(!now_playing(&mut b).poster);
        // With more height for them it has one again.
        b.screen.x = 979.0;
        let tall = now_playing(&mut b);
        assert!(tall.poster && tall.cover.width() >= 300.0);
    }

    #[test]
    fn display_shows_every_setting_at_once_in_half_a_screen() {
        let files = ["/nonexistent/One.ttf", "/nonexistent/Two.ttf"];
        for id in ["encore-classic", "classic", "blend", "handwritten"] {
            let mut b = Bench::new([909.0, 998.0], Page::Display);
            b.settings.fonts = fonts(&[&["Figtree"], &files[..]].concat());
            b.settings.layout = layout(id);
            b.frame(vec![]);
            let drawn = b.frame(vec![]);
            let page = b.parts().page;
            let motion = if id == "handwritten" {
                "Moving handwriting"
            } else {
                "Moving backdrop"
            };
            for label in [
                "Layout",
                "Handwritten",
                motion,
                "Artist background",
                "Skip buttons",
                "Album colours",
                "Date and clock",
                "Display font",
                "Window theme",
                "Follow cover",
                "Mouse cursor",
            ] {
                let text = drawn.find(label).expect(label);
                assert!(page.contains_rect(text.rect), "{id} {label}");
            }
            // Down to the edges of its cards.
            let cards = drawn.solid.iter().filter(|(_, clip)| *clip == page);
            for (card, _) in cards {
                assert!(card.bottom() <= page.bottom(), "{id} {card:?}");
            }
        }
    }

    #[test]
    fn display_has_two_columns_in_less_width_than_other_pages() {
        // Of the width, 48 are beside the window and 64 are its sidebar.
        for (width, page, two) in [
            (892.0, Page::Display, true),
            (891.0, Page::Display, false),
            (979.0, Page::About, true),
            (971.0, Page::About, false),
        ] {
            let mut b = Bench::new([width, 998.0], page);
            let drawn = b.frame(vec![]);
            let [first, second] = match page {
                Page::Display => ["Layout", "Display font"],
                _ => ["Window", "Now playing"],
            };
            let left = |text| drawn.find(text).expect(text).rect.left();
            assert_eq!(left(second) > left(first) + 100.0, two, "{width} {page:?}");
        }
    }

    #[test]
    fn the_window_is_right_of_handwritten_lyrics() {
        for align in [LyricsAlign::Left, LyricsAlign::Right] {
            for screen in [[1280.0, 720.0], [1920.0, 1080.0]] {
                for (id, right) in [("handwritten", true), ("classic", false)] {
                    let mut b = Bench::new(screen, Page::About);
                    b.settings.layout = layout(id);
                    b.settings.lyrics_align.insert(layout(id), align);
                    b.frame(vec![]);
                    b.window.open(Page::Display);
                    for _ in 0..10 {
                        b.frame(vec![]);
                    }
                    let left = b.parts().sidebar.left();
                    assert_eq!(left > screen[0] / 3.0, right, "{id} {screen:?}");
                }
            }
        }
    }

    #[test]
    fn display_fits_its_area_at_every_size() {
        for (screen, ..) in SCREENS {
            for prefer in PREFER {
                let mut b = Bench::new(screen, Page::Display);
                b.settings.fonts = fonts(&["Figtree", "/nonexistent/A Font With a Name So Long That No Chip Can Take It All In-Regular.ttf", "/nonexistent/B.ttf"]);
                b.window.prefer = prefer;
                assert_page_fits(&mut b, "Mouse cursor");
            }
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
                let middle = at("Saved").left() + t.px(320.0 / 2.0 - GAP_L);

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

    #[test]
    fn about_begins_with_the_name_and_shows_the_art_file_when_it_is_another() {
        let mut b = Bench::new([1920.0, 1080.0], Page::About);
        let own = song().file;
        for (file, shown) in [
            (Some("Marlow Fern/Cover.flac"), true),
            (Some(own.as_str()), false),
            (None, false),
        ] {
            b.art_file = file.map(str::to_owned);
            let drawn = b.frame(vec![]);
            assert_eq!(drawn.has("Art file"), shown, "{file:?}");
            assert!(drawn.has("Song file"));
            let [name, card] = ["Encore", "Window"].map(|text| drawn.find(text).expect(text));
            assert!(name.rect.height() > 1.5 * card.rect.height());
            assert!(name.rect.bottom() < card.rect.top());
            let version = concat!("Version ", env!("CARGO_PKG_VERSION"));
            assert!(drawn.has(version) && drawn.has("Size"));
        }
    }

    /// Where the window's page has its title, from the left end of Encore's window.
    fn title_at(b: &mut Bench, page: Page) -> f32 {
        b.frame(vec![]).title(page.title()).left()
    }

    #[test]
    fn the_window_moves_between_the_middle_and_its_dock() {
        for (screen, right) in [([1920.0, 1080.0], true), ([3840.0, 2160.0], false)] {
            let mut b = Bench::new(screen, Page::About);
            let align = if right {
                LyricsAlign::Left
            } else {
                LyricsAlign::Right
            };
            b.settings.lyrics_align.insert(b.settings.layout, align);
            for _ in 0..10 {
                b.frame(vec![]);
            }
            let start = title_at(&mut b, Page::About);
            for (to, back) in [(Page::Display, false), (Page::About, true)] {
                b.window.open(to);
                let from = title_at(&mut b, to);
                let end = b.parts().header.left() + theme(b.screen).px(GAP_XL);
                assert!((from - end).abs() > 100.0, "{from} {end}");
                let mut last = from;
                let mut moves = 0;
                for _ in 0..12 {
                    let drawn = b.frame(vec![]);
                    let now = drawn.title(to.title()).left();
                    assert_eq!((now - last) * (end - last).signum(), (now - last).abs());
                    let moving = now != last;
                    moves += usize::from(moving);
                    // While it moves, the next frame comes at once.
                    assert!(!moving || now == end || drawn.repaint < Duration::from_millis(50));
                    last = now;
                }
                assert!((4..=6).contains(&moves), "{moves}");
                assert_eq!(last, end);
                assert_eq!(last == start, back);
                let rest = b.frame(vec![]);
                assert!(rest.repaint > Duration::from_secs(60));
            }
        }
    }

    #[test]
    fn a_window_opens_in_its_place() {
        let mut b = Bench::new([1920.0, 1080.0], Page::About);
        for page in [Page::Display, Page::About] {
            b.window.close();
            for _ in 0..10 {
                b.frame(vec![]);
            }
            b.window.open(page);
            b.frame(vec![]);
            let end = b.parts().header.left() + theme(b.screen).px(GAP_XL);
            for _ in 0..5 {
                assert_eq!(title_at(&mut b, page), end, "{page:?}");
            }
        }
    }

    #[test]
    fn the_side_does_not_change_while_the_window_is_docked() {
        // At the side, and at an end.
        for (screen, axis) in [([1920.0, 1080.0], 0), ([1080.0, 1920.0], 1)] {
            let mut b = Bench::new(screen, Page::Display);
            b.settings.layout = layout("encore-classic");
            let align = |b: &mut Bench, align| {
                b.settings
                    .lyrics_align
                    .insert(layout("encore-classic"), align);
                b.settings.lyrics_align.insert(layout("blend"), align);
            };
            align(&mut b, LyricsAlign::Left);
            b.window.close();
            for _ in 0..10 {
                b.frame(vec![]);
            }
            b.window.open(Page::Display);
            for _ in 0..10 {
                b.frame(vec![]);
            }
            // Right of the lyrics on the left, and below those at the top.
            let docked = b.parts();
            let far = |parts: &Parts, b: &Bench| parts.header.center()[axis] > b.screen[axis] / 2.0;
            assert!(far(&docked, &b), "{screen:?}");

            align(&mut b, LyricsAlign::Right);
            b.settings.layout = layout("blend");
            for _ in 0..10 {
                b.frame(vec![]);
            }
            assert_eq!(b.parts().header, docked.header, "{screen:?}");

            // On another page it is in the middle, and docks anew from there.
            b.window.open(Page::About);
            for _ in 0..10 {
                b.frame(vec![]);
            }
            b.window.open(Page::Display);
            for _ in 0..10 {
                b.frame(vec![]);
            }
            assert!(!far(&b.parts(), &b), "{screen:?}");
        }
    }

    /// What the key does while the window shows the Display page.
    fn key(key: Key) -> Option<Action> {
        let open = Open {
            page: Some(Page::Display),
            ..Open::default()
        };
        key_action(Press::key(key), open)
    }

    /// Clicks on `label` of the page.
    fn click_on(b: &mut Bench, label: &str) -> Option<Choice> {
        b.frame(vec![]);
        let page = b.parts().page;
        let drawn = b.frame(vec![]);
        let on_page = |t: &&Text| t.text == label && page.contains_rect(t.rect) && t.clip != page;
        let text = drawn.texts.iter().find(on_page);
        let text = text.or_else(|| {
            drawn
                .texts
                .iter()
                .find(|t| t.text == label && page.contains_rect(t.rect))
        });
        let at = text.unwrap_or_else(|| panic!("no {label}")).rect.center();
        b.click(at)
    }

    #[test]
    fn display_changes_what_the_keys_change() {
        let mut b = Bench::new([1920.0, 1080.0], Page::Display);
        b.settings.layout = layout("encore-classic");
        for (label, pressed) in [
            ("Moving backdrop", Key::B),
            ("Artist background", Key::A),
            ("Skip buttons", Key::S),
            ("Album colours", Key::K),
            ("Date and clock", Key::T),
            ("Mouse cursor", Key::C),
        ] {
            for _ in 0..2 {
                let choice = click_on(&mut b, label).expect(label);
                assert_eq!(Some(chosen(choice)), key(pressed), "{label}");
                let Choice::Set(change) = choice else {
                    panic!("{label} {choice:?}");
                };
                b.settings.apply(change);
            }
        }

        // Every layout, where the keys reach them one after the other.
        let mut keyed = settings(&["Figtree"]);
        keyed.layout = b.settings.layout;
        for _ in Layout::all() {
            let Some(Action::Set(step)) = key(Key::L) else {
                panic!("no layout key");
            };
            keyed.apply(step);
            let choice = click_on(&mut b, keyed.layout.name).expect(keyed.layout.name);
            assert_eq!(choice, Choice::Set(Change::Layout(keyed.layout)));
            b.settings.apply(Change::Layout(keyed.layout));
            // The one that is shown changes nothing.
            assert_eq!(click_on(&mut b, keyed.layout.name), None);
        }

        for (theme, label) in [
            (WindowTheme::Light, "Light"),
            (WindowTheme::Cover, "Follow cover"),
            (WindowTheme::Dark, "Dark"),
        ] {
            let choice = click_on(&mut b, label);
            assert_eq!(choice, Some(Choice::Set(Change::WindowTheme(theme))));
            b.settings.apply(Change::WindowTheme(theme));
            assert_eq!(click_on(&mut b, label), None);
        }
        assert_eq!(b.through, 0);
    }

    #[test]
    fn what_a_layout_lacks_is_blocked_with_the_reason() {
        let switches = ["Moving backdrop", "Artist background", "Skip buttons"];
        for (id, whys) in [
            ("encore-classic", [None, None, None]),
            (
                "classic",
                [None, None, Some("Only Encore Classic has them")],
            ),
            (
                "vibrant",
                [None, None, Some("Only Encore Classic has them")],
            ),
            (
                "blend",
                [
                    Some("Blend always stands still"),
                    Some("Blend always uses the album cover"),
                    Some("Only Encore Classic has them"),
                ],
            ),
            (
                "handwritten",
                [
                    None,
                    Some("Handwritten always uses the album cover"),
                    Some("Only Encore Classic has them"),
                ],
            ),
        ] {
            // With the reason below the label, and in a tooltip where the page is low.
            for screen in [[1920.0, 1080.0], [1280.0, 720.0]] {
                for (label, why) in switches.into_iter().zip(whys) {
                    let mut b = Bench::new(screen, Page::Display);
                    b.settings.layout = layout(id);
                    let label = if b.settings.layout.writes_lyrics && label == switches[0] {
                        "Moving handwriting"
                    } else {
                        label
                    };
                    let at = b.frame(vec![]).find(label).expect(label).rect.center();
                    b.frame(vec![Event::PointerMoved(at)]);
                    let mut said = vec![];
                    for _ in 0..30 {
                        said.extend(b.frame(vec![]).texts.into_iter().map(|t| t.text));
                    }
                    for reason in whys
                        .into_iter()
                        .flatten()
                        .chain(["Blend always stands still", "Only Encore Classic has them"])
                    {
                        let told = said.iter().any(|text| text == reason);
                        let full = screen[1] > 1000.0;
                        let expected = if full {
                            whys.contains(&Some(reason))
                        } else {
                            why == Some(reason)
                        };
                        assert_eq!(told, expected, "{id} {label} {reason}");
                    }
                    assert_eq!(b.click(at).is_none(), why.is_some(), "{id} {label}");
                }
            }
        }
    }

    #[test]
    fn a_display_font_is_chosen_from_its_list() {
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/font/LexendDeca-Regular.ttf"
        );
        let mut b = Bench::new([1920.0, 1080.0], Page::Display);
        // With one alone, there is a word on where to list more.
        let more = "List more under display_fonts in the config file";
        assert!(b.frame(vec![]).has(more));
        b.settings.fonts = fonts(&["Figtree", file, "/nonexistent/Missing-Regular.ttf"]);
        let loading = b.frame(vec![]);
        assert!(!loading.has(more));
        assert!(loading.has("LexendDeca, loading…") && loading.has("Missing, loading…"));
        assert_eq!(click_on(&mut b, "Figtree"), None);
        let choice = click_on(&mut b, "LexendDeca, loading…");
        assert_eq!(choice, Some(Choice::Set(Change::Font(1))));
        b.settings.apply(Change::Font(1));
        assert_eq!(click_on(&mut b, "LexendDeca, loading…"), None);

        let start = std::time::Instant::now();
        while b
            .settings
            .fonts
            .entries()
            .any(|font| font.status == Status::Loading)
        {
            assert!(start.elapsed().as_secs() < 10, "still loading");
            b.settings.poll_fonts();
            std::thread::yield_now();
        }
        assert_eq!(b.settings.text.font.name(), "LexendDeca");
        assert_eq!(click_on(&mut b, "LexendDeca"), None);
        let choice = click_on(&mut b, "Figtree");
        assert_eq!(choice, Some(Choice::Set(Change::Font(0))));
        // The one that was not found says so, and does nothing.
        assert_eq!(click_on(&mut b, "Missing"), None);
        let at = b.frame(vec![]).find("Missing").expect("chip").rect.center();
        // A click hides the tooltip until the pointer moves.
        b.frame(vec![Event::PointerMoved(at + Vec2::X)]);
        let why = "Missing was not found on this computer";
        let why = (0..30).any(|_| b.frame(vec![]).has(why));
        assert!(why);
    }

    #[test]
    fn the_cursor_stays_while_the_window_is_open() {
        let mut b = Bench::new([1920.0, 1080.0], Page::Display);
        let mut button = MenuButton::default();
        let choice = click_on(&mut b, "Mouse cursor");
        assert_eq!(choice, Some(Choice::Set(Change::Cursor)));
        b.settings.apply(Change::Cursor);
        assert!(!b.settings.cursor);
        button.dismiss();
        let mut icon = |b: &mut Bench| {
            let covered = b.window.page().is_some();
            let input = RawInput {
                time: Some(b.time),
                ..Default::default()
            };
            let output = b.ctx.run_ui(input, |ui| {
                button.show_cursor(ui.ctx(), b.settings.cursor, covered);
            });
            output.platform_output.cursor_icon
        };
        assert_ne!(icon(&mut b), CursorIcon::None);
        b.window.close();
        assert_eq!(icon(&mut b), CursorIcon::None);
    }

    /// What `shape` looks like. A text is told by its words, place and colours, as its glyphs are
    /// wherever the font atlas had room for them.
    fn look(shape: &Shape) -> String {
        match shape {
            Shape::Vec(shapes) => shapes.iter().map(look).collect(),
            Shape::Text(t) => {
                let sections = t.galley.job.sections.iter();
                let colors: Vec<_> = sections.map(|section| section.format.color).collect();
                let rect = t.galley.rect.translate(t.pos.to_vec2());
                let over = (t.override_text_color, t.fallback_color, t.opacity_factor);
                format!("{} {rect:?} {colors:?} {over:?}", t.galley.text())
            }
            shape => format!("{shape:?}"),
        }
    }

    /// Everything drawn in each layer with the window theme `theme`: the layout `id`, with the
    /// window, or without it the menu button, and a toast over it.
    fn layers(id: &str, theme: WindowTheme, window: bool) -> Vec<(egui::Order, String)> {
        let mut b = Bench::new([1920.0, 1080.0], Page::Display);
        b.settings.layout = layout(id);
        let choice = match theme {
            WindowTheme::Light => click_on(&mut b, "Light"),
            _ => None,
        };
        if let Some(Choice::Set(change)) = choice {
            b.settings.apply(change);
        }
        assert_eq!(b.settings.window_theme, theme);

        let ctx = Context::default();
        crate::ui::install_fonts(&ctx);
        let light = is_light(b.settings.window_theme, &ArtView::default());
        let t = PanelTheme::new(None, light, b.screen);
        let mut button = MenuButton::default();
        let toast = Toast::new("Saved", Duration::from_secs(600));
        b.toasts.push(toast);
        if !window {
            b.window.close();
        }
        // Everything has faded in by the last frame.
        const FRAMES: u32 = 20;
        let mut layers = vec![];
        for i in 0..FRAMES {
            let input = RawInput {
                screen_rect: Some(whole(b.screen)),
                time: Some(f64::from(i) * 0.05),
                events: vec![Event::PointerMoved(Pos2::new(600.0 + i as f32, 700.0))],
                ..Default::default()
            };
            let settings = &b.settings;
            let mut output = ctx.run_ui(input, |ui| {
                let view = View {
                    player: &b.player,
                    art: ArtView::default(),
                    next_cover: None,
                    show_clock: false,
                    lyrics_enabled: true,
                    lyrics: LyricsState::NotFound,
                    singers: None,
                    notes: None,
                    notes_missing: false,
                    now: chrono::Local::now(),
                    capture: true,
                    motion: false,
                    artist_bg: false,
                    tint: settings.tint,
                    skip_buttons: settings.skip_buttons,
                    lyrics_align: settings.lyrics_align(),
                    lyrics_flow: LyricsFlow::default(),
                    lyrics_writing: LyricsWriting::default(),
                    sizes: Default::default(),
                    up_next_size: 1.0,
                };
                (settings.layout.draw)(ui, &view);
                let ctx = ui.ctx().clone();
                button.show(&ctx, &t, window);
                let lyrics = LyricsState::NotFound;
                let env = Env {
                    config: &b.config,
                    settings,
                    player: &b.player,
                    lyrics: Some(&lyrics),
                    layout: settings.layout,
                    font: "Figtree",
                    fullscreen: true,
                    art_file: None,
                    art: ArtView::default(),
                    next_cover: None,
                };
                let playing = Playing {
                    position: Duration::from_secs(5),
                    cover: None,
                };
                b.window
                    .show(&ctx, &t, &Material::default(), &env, &playing);
                b.toasts.show(&ctx, &t, None, None);
                if i + 1 < FRAMES {
                    return;
                }
                let ids: Vec<_> = ctx.memory(|m| m.layer_ids().collect());
                for id in ids {
                    let shapes = ctx.graphics(|g| {
                        let list = g.get(id)?;
                        let shapes: Vec<_> = list.all_entries().map(|s| look(&s.shape)).collect();
                        (!shapes.is_empty()).then(|| shapes.join("\n"))
                    });
                    layers.extend(shapes.map(|shapes| (id.order, shapes)));
                }
            });
            output.textures_delta.clear();
        }
        layers
    }

    #[test]
    fn the_window_theme_changes_everything_but_the_layouts() {
        for (id, window) in [
            ("encore-classic", true),
            ("classic", true),
            ("vibrant", true),
            ("blend", true),
            ("handwritten", true),
            ("encore-classic", false),
        ] {
            let dark = layers(id, WindowTheme::Dark, window);
            let light = layers(id, WindowTheme::Light, window);
            let orders = |layers: &[(egui::Order, String)]| -> Vec<_> {
                layers.iter().map(|(order, _)| *order).collect()
            };
            assert_eq!(orders(&dark), orders(&light));
            // The layout, the window or the button, and the toast.
            assert_eq!(dark.len(), 3, "{id} {:?}", orders(&dark));
            for ((order, dark), (_, light)) in dark.iter().zip(&light) {
                let layout = *order == egui::Order::Background;
                assert_eq!(dark == light, layout, "{id} {order:?}");
            }
        }
    }

    #[test]
    fn now_playing_shows_the_song_and_what_comes_next() {
        for (screen, ..) in SCREENS {
            let mut b = Bench::new(screen, Page::NowPlaying);
            let page = b.parts().page;
            let on_page = |b: &mut Bench| -> Vec<String> {
                b.frame(vec![]);
                let texts = b.frame(vec![]).texts.into_iter();
                let texts = texts.filter(|t| page.contains_rect(t.clip));
                texts.map(|t| t.text).collect()
            };
            let has = |texts: &[String], text: &str| texts.iter().any(|t| t == text);
            let current = b.player.current.as_mut().expect("song");
            current.album = "Slow Harbour".into();
            b.player.source = Some("MPD".into());

            // At the end of the queue.
            let end = "This is the last song in the queue";
            let shown = on_page(&mut b);
            for text in [
                "Lanterns Over Water",
                "Marlow Fern",
                "Slow Harbour",
                "Up next",
                end,
            ] {
                assert!(has(&shown, text), "{screen:?} {text}");
            }

            b.player.next = Some(SongInfo {
                title: "Everything North of Here".into(),
                artist: "Ada Quill".into(),
                ..song()
            });
            let shown = on_page(&mut b);
            for text in ["Up next", "Everything North of Here", "Ada Quill"] {
                assert!(has(&shown, text), "{screen:?} {text}");
            }
            assert!(!has(&shown, end));

            // A player that does not tell what comes next, and a song without an album.
            b.player.next = None;
            b.player.source = Some("MPRIS: spotify.instance7".into());
            let current = b.player.current.as_mut().expect("song");
            current.origin = Origin::Mpris { art_url: None };
            current.album.clear();
            let shown = on_page(&mut b);
            for text in ["Slow Harbour", "Up next", end, ""] {
                assert!(!has(&shown, text), "{screen:?} {text}");
            }
            for text in ["Lanterns Over Water", "Marlow Fern", "Player"] {
                assert!(has(&shown, text), "{screen:?} {text}");
            }
            assert_page_fits(&mut b, "Spotify");
        }
    }

    #[test]
    fn the_cover_of_the_next_song_is_never_that_of_another() {
        let mut b = Bench::new([1920.0, 1080.0], Page::NowPlaying);
        let image = egui::ColorImage::filled([4, 4], egui::Color32::RED);
        let thumb = crate::art::upload_thumb(&b.ctx, "next.flac", image);
        let id = thumb.texture.id();
        b.next_cover = Some(thumb);
        for (file, shown) in [("next.flac", true), ("other.flac", false)] {
            b.player.next = Some(SongInfo {
                file: file.into(),
                ..song()
            });
            assert_eq!(b.frame(vec![]).pictures.contains(&id), shown, "{file}");
        }
    }

    #[test]
    fn shuffle_and_repeat_are_switched_at_the_player() {
        for (screen, ..) in SCREENS.into_iter().skip(1) {
            let mut b = Bench::new(screen, Page::NowPlaying);
            for (label, command) in [
                ("Shuffle", Command::ToggleRandom),
                ("Repeat", Command::ToggleRepeat),
            ] {
                let choice = click_on(&mut b, label);
                assert_eq!(choice, Some(Choice::Playback(command)), "{screen:?}");
            }
            // The player is no choice.
            assert_eq!(click_on(&mut b, "Player"), None);
            assert_eq!(b.window.page(), Some(Page::NowPlaying));
        }
    }

    #[test]
    fn without_a_song_now_playing_says_what_encore_waits_for() {
        let some_app = "an app that has media controls, such as a browser or Spotify";
        for (screen, ..) in SCREENS {
            for (source, app, title, hint) in [
                (
                    Source::Mpd,
                    None,
                    "Waiting for MPD",
                    "connects as soon as MPD answers",
                ),
                (
                    Source::Mpris,
                    Some("spotify"),
                    "Waiting for spotify",
                    "Play a song there",
                ),
                (Source::Mpris, None, "Waiting for a player", some_app),
                (Source::Auto, None, "Waiting for a player", some_app),
                (
                    Source::Auto,
                    Some("spotify"),
                    "Waiting for a player",
                    "in spotify.",
                ),
            ] {
                let mut b = Bench::new(screen, Page::NowPlaying);
                b.player = PlayerState::default();
                b.config.mpd_host = "hunter2@media.lan".into();
                b.config.source = source;
                b.config.mpris_player = app.map(str::to_owned);
                let page = b.parts().page;
                let drawn = b.frame(vec![]);
                let title = drawn.find(title).expect(title);
                assert!((title.rect.center().x - page.center().x).abs() < 1.0);
                assert!(drawn.texts.iter().any(|t| t.text.contains(hint)), "{hint}");
                assert!(!drawn.texts.iter().any(|t| t.text.contains("hunter2")));
                assert!(!drawn.has("Up next") && !drawn.has("Player"));
                let choice = click_on(&mut b, "Open About");
                assert_eq!(choice, Some(Choice::Page(Page::About)), "{screen:?}");

                // Connected, there is nothing to look up.
                b.player.connected = true;
                b.player.source = Some("MPRIS: firefox".into());
                let drawn = b.frame(vec![]);
                assert!(drawn.has("Start a song in Firefox and it shows up here."));
                assert!(!drawn.has("Open About"));
            }
        }
    }
}
