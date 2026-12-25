//! The app window: three panels over the layout, with the display between them. The navigation goes
//! from page to page, the page scrolls beside it, and the controls of the song float below the
//! page. The window is as large as Encore's own leaves room for, up to a size that every page
//! shares.

mod menu_button;
mod sidebar;
mod strip;

use std::sync::Arc;
use std::time::Duration;

use egui::{
    Area, Context, Frame, Id, Margin, Modal, Order, Rect, ScrollArea, Sense, Shape, Ui, UiKind,
    Vec2,
};
use encore::lyrics::{Lyrics, LyricsProvider, SongKey};

pub use super::pages::Choice;
pub use menu_button::MenuButton;
#[cfg(test)]
pub use strip::slider_id;
pub use strip::{close_slider, Playing};

use super::kit::{
    more_below, part, Material, BAR_HEIGHT, BAR_RADIUS, GAP_L, GAP_M, GAP_XL, PAGE_PAD,
    WINDOW_RADIUS,
};
use super::pages::export::{self, ExportPage, Grab, Marks};
use super::pages::lyrics::{self, LyricsPage};
use super::pages::{about, display, home, shortcuts, Env, Page};
use super::panel_theme::PanelTheme;
use super::toasts::Toast;
use super::widgets::ease;
use super::with_alpha;
#[cfg(test)]
use crate::app::settings::Settings;
use crate::export::ExportRequest;
#[cfg(test)]
use crate::player::PlayerState;
use crate::player::{Command, PlayState, SongInfo};
#[cfg(test)]
use crate::ui::SongLyrics;
use sidebar::{Click, Fold};
use strip::Ask;

/// The largest size of the panels together, and the height it can grow to where there is no room
/// for the width.
const SIZE: Vec2 = Vec2::new(1240.0, 800.0);
const TALL: f32 = 1100.0;
/// Width of Encore's window below which the sidebar has icons alone and the height can grow.
const NARROW: f32 = 980.0;
/// Least width of a page beside the unfolded sidebar. With less the sidebar stays folded.
const LEAST_PAGE: f32 = 480.0;
/// Least room between the panels and the edges of Encore's own window.
const EDGE: f32 = 24.0;
/// Width of a page, its padding included, from which on it has two columns.
const TWO_COLUMNS: f32 = 860.0;
/// The same for the Display page, whose sections are narrow.
const DISPLAY_COLUMNS: f32 = 780.0;

/// Opacity of the scrim over the layout.
const SCRIM: f32 = 0.44;
const ID: &str = "app-window";
/// Seconds that the window takes to fade in or out.
const FADE: f32 = 0.15;
/// Seconds that the sidebar takes to fold or unfold.
const FOLD: f32 = 0.2;

/// Where the panels of the window are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub sidebar: Rect,
    pub page: Rect,
    pub controls: Rect,
    /// The sidebar has icons alone.
    pub sidebar_icons: bool,
    /// The sidebar has room to unfold.
    pub folds: bool,
}

/// Where the panels are on `screen`, the whole of Encore's window, with their sizes scaled by
/// `scale`: together in the middle of it, the sidebar and the page side by side, and the controls
/// in the middle below the page. The sidebar is folded to its icons as `folded` says, or without a
/// choice where Encore's window is narrow. What it leaves goes to the page.
pub fn placement(screen: Rect, scale: f32, folded: Option<bool>) -> Placement {
    let narrow = screen.width() < NARROW * scale;
    let unfolded = placement_at(screen, scale, 1.0);
    if !unfolded.folds || folded.unwrap_or(narrow) {
        placement_at(screen, scale, 0.0)
    } else {
        unfolded
    }
}

/// The [`placement`] with the sidebar unfolded by the share `open` of the way.
fn placement_at(screen: Rect, scale: f32, open: f32) -> Placement {
    let px = |v: f32| (v * scale).round();
    let narrow = screen.width() < NARROW * scale;
    let height = if narrow { TALL } else { SIZE.y };
    let most = Vec2::new(SIZE.x, height) * scale;
    let room = screen.size() - Vec2::splat(2.0 * EDGE * scale);
    let size = most.min(room).max(Vec2::ZERO).floor();
    let corner = (screen.center() - size / 2.0).floor();
    let all = Rect::from_min_size(corner, size);

    let gap = px(GAP_M);
    let width = px(sidebar::ICONS_WIDTH + open * (sidebar::WIDTH - sidebar::ICONS_WIDTH));
    let foot = (all.bottom() - px(BAR_HEIGHT)).max(all.top());
    let end = (foot - gap).max(all.top());
    let sidebar = all
        .with_max_x(all.right().min(all.left() + width))
        .with_max_y(end);
    let page = sidebar
        .with_min_x(all.right().min(sidebar.right() + gap))
        .with_max_x(all.right());
    // As much room on the left of the controls as on the right, in whole points.
    let beside = ((page.width() - px(strip::WIDTH)) / 2.0).ceil().max(0.0);
    let controls = page.shrink2(Vec2::new(beside, 0.0)).with_min_y(foot);
    Placement {
        sidebar,
        page,
        controls: controls.with_max_y(all.bottom()),
        sidebar_icons: open <= 0.0,
        folds: size.x - px(sidebar::WIDTH) - gap >= LEAST_PAGE * scale,
    }
}

impl Placement {
    fn all(&self) -> Rect {
        self.sidebar.union(self.page).union(self.controls)
    }

    /// What is beside the controls, below the other panels, which is outside the window.
    fn beside_controls(&self) -> [Rect; 2] {
        let foot = self.all().with_min_y(self.page.bottom());
        [
            foot.with_max_x(self.controls.left()),
            foot.with_min_x(self.controls.right()),
        ]
    }
}

/// Whether the app window is open, on which page, and what its pages keep.
pub struct AppWindow {
    open: bool,
    /// The page that shows, or that showed last while the window is closed.
    page: Page,
    /// Whether the sidebar is folded to its icons, once that has been chosen.
    folded: Option<bool>,
    export: ExportPage,
    lyrics: LyricsPage,
}

impl Default for AppWindow {
    fn default() -> Self {
        Self {
            open: false,
            page: Page::Home,
            folded: None,
            export: ExportPage::default(),
            lyrics: LyricsPage::default(),
        }
    }
}

impl AppWindow {
    /// The page showing, or `None` while the window is closed.
    pub fn page(&self) -> Option<Page> {
        self.open.then_some(self.page)
    }

    /// The Export page while it shows, or `None`. Called in every frame.
    pub fn export(&mut self) -> Option<&mut ExportPage> {
        if self.page() == Some(Page::Export) {
            Some(&mut self.export)
        } else {
            self.export.leave();
            None
        }
    }

    /// The song whose notes the clip on the Export page is to have, while that shows.
    pub fn song_to_look_up(&self) -> Option<SongKey> {
        let shows = self.page() == Some(Page::Export);
        shows.then(|| self.export.song_to_look_up()).flatten()
    }

    /// Whether the Export page shows a running export, which then needs no notification.
    pub fn shows_progress(&self) -> bool {
        self.page() == Some(Page::Export) && self.export.has_clip()
    }

    /// Sets the start or the end of the clip on the Export page as a mark of the app does, which
    /// are `marks` now. Returns whether that page shows and its clip is of `song`, which is at
    /// `position`.
    pub fn mark(&mut self, grab: Grab, position: Duration, song: &SongInfo, marks: Marks) -> bool {
        self.page() == Some(Page::Export) && self.export.mark(grab, position, song, marks)
    }

    /// What the Export page is to export, if that is possible.
    pub fn take_export(&mut self) -> Option<ExportRequest> {
        self.export.export()
    }

    /// Has the Lyrics page follow the player and `provider`, and take its keys while it shows.
    /// Called in every frame; returns what the keys ask of the player.
    pub fn follow_lyrics(
        &mut self,
        ctx: &Context,
        provider: &LyricsProvider,
        now: &lyrics::Now<'_>,
    ) -> Vec<Command> {
        let shows = self.page() == Some(Page::Lyrics);
        self.lyrics.follow(ctx, provider, now, shows)
    }

    /// Whether the Lyrics page shows its sync view, which has keys of its own.
    pub fn is_syncing(&self) -> bool {
        self.page() == Some(Page::Lyrics) && self.lyrics.is_syncing()
    }

    /// What the display shows in place of the lyrics of the song `key` while the Lyrics page shows
    /// a sync view for it.
    pub fn lyrics_preview(&self, key: &SongKey) -> Option<Arc<Lyrics>> {
        let shows = self.page() == Some(Page::Lyrics);
        shows.then(|| self.lyrics.preview(key)).flatten()
    }

    /// The notifications of the Lyrics page since the last call.
    pub fn take_toasts(&mut self) -> Vec<Toast> {
        self.lyrics.take_toasts()
    }

    /// Where the window is, or `None` while it is closed.
    pub fn place(&self, ctx: &Context, t: &PanelTheme) -> Option<Placement> {
        self.open.then(|| self.placed(ctx, t).0)
    }

    /// Where the panels are in this frame, and the share of the way that the sidebar is unfolded.
    fn placed(&self, ctx: &Context, t: &PanelTheme) -> (Placement, f32) {
        let screen = ctx.content_rect();
        let open = !placement(screen, t.scale, self.folded).sidebar_icons;
        let open = ctx.animate_bool_with_time(Id::unique(ID).with("fold"), open, FOLD);
        let open = ease(open);
        (placement_at(screen, t.scale, open), open)
    }

    /// The side in pixels of the largest cover beside the current one on the Home page, or `None`
    /// while nothing of the window is to be seen. It is the same with the sidebar folded and
    /// unfolded, so that no cover is loaded again for that.
    pub fn cover_side(&self, ctx: &Context, t: &PanelTheme) -> Option<u32> {
        if !self.shows(ctx) {
            return None;
        }
        let side = [true, false].map(|folded| {
            let page = placement(ctx.content_rect(), t.scale, Some(folded)).page;
            let room = page.size() - Vec2::splat(2.0 * t.px(GAP_XL));
            home::side_cover(t, room, columns(t, Page::Home, page))
        });
        Some((side[0].max(side[1]) * ctx.pixels_per_point()).ceil() as u32)
    }

    /// Whether any of the window is to be seen, while it fades out as well.
    pub fn shows(&self, ctx: &Context) -> bool {
        self.open || ctx.animate_bool_with_time(Id::unique(ID), false, FADE) > 0.0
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

    /// Draws the window over the layout, fading in and out as it opens and closes, on panels made
    /// of `material`, and returns what is chosen in it. While it is open no click reaches the
    /// layout.
    pub fn show(
        &mut self,
        ctx: &Context,
        t: &PanelTheme,
        material: &Material<'_>,
        env: &Env<'_>,
        playing: &Playing<'_>,
    ) -> Option<Choice> {
        // A click beside the panels that only closes the volume's slider leaves the window open,
        // and so does one that misses the sync view.
        let stays = strip::slider_open(ctx) || self.is_syncing();
        if !self.open {
            close_slider(ctx);
        }
        let id = Id::unique(ID);
        let shown = ease(ctx.animate_bool_with_time(id, self.open, FADE));
        // Followed while the window is closed as well, so that it opens as it stays.
        let (place, open) = self.placed(ctx, t);
        if shown <= 0.0 {
            home::forget(ctx);
            shortcuts::forget(ctx);
            return None;
        }
        let all = place.all();
        let area = Area::new(id)
            .kind(UiKind::Modal)
            .sense(Sense::hover())
            .order(Order::Foreground)
            .fixed_pos(all.min)
            .default_size(all.size())
            .constrain(false)
            .interactable(self.open)
            .fade_in(false);
        let modal = Modal::new(id)
            .area(area)
            .frame(Frame::NONE)
            .backdrop_color(with_alpha(t.scrim, shown * SCRIM));
        let click = t.scope(ctx, || {
            let modal = modal.show(ctx, |ui| {
                ui.multiply_opacity(shown);
                ui.allocate_exact_size(all.size(), Sense::hover());
                let panels = [
                    (place.sidebar, WINDOW_RADIUS),
                    (place.page, WINDOW_RADIUS),
                    (place.controls, BAR_RADIUS),
                ];
                let bases = panels.map(|(rect, radius)| material.base(ctx, t, rect, radius));
                ui.painter().extend(shadows_first(bases));
                contents(self, ui, t, material, &place, open, env, playing, stays)
            });
            if modal.backdrop_response.clicked() {
                return (!stays).then_some(Click::Choice(Choice::Close));
            }
            modal.inner
        });
        match click.filter(|_| self.open)? {
            Click::Choice(choice) => Some(choice),
            Click::Fold => {
                let now = placement(ctx.content_rect(), t.scale, self.folded);
                self.folded = Some(!now.sidebar_icons);
                ctx.request_repaint();
                None
            }
        }
    }
}

/// The shapes of `bases` with their shadows, the first of each, below all of them, so that no panel
/// casts its shadow on another.
fn shadows_first(bases: [Shape; 3]) -> Vec<Shape> {
    let mut shadows = vec![];
    let mut faces = vec![];
    for base in bases {
        let Shape::Vec(mut base) = base else {
            continue;
        };
        faces.extend(base.split_off(1));
        shadows.extend(base);
    }
    shadows.extend(faces);
    shadows
}

/// How many columns `page` has over `rect`.
fn columns(t: &PanelTheme, page: Page, rect: Rect) -> usize {
    let two = if page == Page::Display {
        DISPLAY_COLUMNS
    } else {
        TWO_COLUMNS
    };
    if rect.width() < t.px(two) {
        1
    } else {
        2
    }
}

/// Draws what is on the panels at `place`, with the sidebar unfolded by the share `open` of the
/// way, and returns what is clicked. A click between the panels closes the window unless it
/// `stays`.
#[allow(clippy::too_many_arguments)]
fn contents(
    window: &mut AppWindow,
    ui: &mut Ui,
    t: &PanelTheme,
    material: &Material<'_>,
    place: &Placement,
    open: f32,
    env: &Env<'_>,
    playing: &Playing<'_>,
    stays: bool,
) -> Option<Click> {
    let page = window.page;
    let mut closed = false;
    for (i, rect) in place.beside_controls().into_iter().enumerate() {
        let id = ui.scope_id().with(("beside", i));
        closed |= ui.interact(rect, id, Sense::click()).clicked();
    }
    let mut ui_side = part(ui, "sidebar", place.sidebar);
    let does = if open > 0.5 {
        "Show icons only"
    } else {
        "Show names"
    };
    let fold = Fold {
        // Gone before the edge of the panel gets to them.
        names: (2.0 * open - 1.0).max(0.0),
        does: place.folds.then_some(does),
    };
    let click = sidebar::show(&mut ui_side, t, page, fold, env);
    let mut ui_strip = part(ui, "strip", place.controls);
    let ask = strip::show(&mut ui_strip, t, env.player, playing);

    let mut body = part(ui, "page", place.page);
    if page != Page::Home {
        home::forget(ui.ctx());
    }
    if page != Page::Shortcuts {
        shortcuts::forget(ui.ctx());
    }
    let columns = columns(t, page, place.page);
    let padding = t.px(match page {
        Page::About => PAGE_PAD,
        _ => GAP_XL,
    });
    let height = place.page.height() - 2.0 * padding;
    let mut chosen = None;
    // Each page keeps its place.
    let area = ScrollArea::vertical()
        .id_salt(page.title())
        .auto_shrink(false);
    // These three have their main button below what scrolls.
    if page == Page::Display {
        chosen = display::show(&mut body, t, env.settings, place.page, columns);
    } else if page == Page::Export {
        let place = export::Place {
            material,
            panel: place.page,
            columns,
            playing: env.player.current.as_ref(),
            position: playing.position,
            progress: env.progress,
        };
        chosen = export::show(&mut body, t, &mut window.export, &place);
    } else if page == Page::Lyrics {
        let place = lyrics::Place {
            material,
            panel: place.page,
            columns,
            provider: env.provider,
            online: env.config.lyrics_online,
            lyrics_visible: env.settings.lyrics_enabled,
            song: env.player.current.as_ref(),
            position: playing.position,
            playing: env.player.state == PlayState::Playing,
            here: window.open,
        };
        chosen = lyrics::show(&mut body, t, &mut window.lyrics, &place);
    } else {
        // As above a main button, the page's contents end a little above its edge, where a line can
        // be told from that. The room around them is larger than this.
        let end = place.page.bottom() - t.px(GAP_L);
        let shown = area.show(&mut body, |ui| {
            if page != Page::Home {
                ui.shrink_clip_rect(place.page.with_max_y(end));
            }
            Frame::new()
                .inner_margin(Margin::from(Vec2::splat(padding)))
                .show(ui, |ui| match page {
                    Page::Home => {
                        let panel = place.page;
                        let under = home::Under { material, panel };
                        chosen = home::show(ui, t, under, env, height, columns);
                    }
                    Page::Shortcuts => shortcuts::show(ui, t, height),
                    Page::About => about::show(ui, t, env, height, columns),
                    // They are drawn above, on the whole panel.
                    Page::Display | Page::Lyrics | Page::Export => {}
                });
        });
        if page != Page::Home {
            let column = place.page.x_range().shrink(padding);
            more_below(body.painter(), t, column, end, &shown);
        }
    }
    let choice = chosen
        .or(ask.map(|ask| match ask {
            Ask::Playback(command) => Choice::Playback(command),
            Ask::Volume(percent) => Choice::Volume(percent),
        }))
        .or((closed && !stays).then_some(Choice::Close));
    click.or(choice.map(Click::Choice))
}

/// What the Export page gets to know in the tests, where nothing is looked up.
#[cfg(test)]
struct Known {
    lyrics: SongLyrics,
    notes: export::SongNotes,
    files: export::Files,
    marks: Marks,
}

#[cfg(test)]
impl Known {
    /// Does for the Export page what the app does in every frame.
    fn follow(&self, window: &mut AppWindow, player: &PlayerState, settings: &Settings) {
        let Some(page) = window.export() else {
            return;
        };
        let song = player.current.as_ref();
        let position = player.elapsed();
        let now = export::Now {
            song,
            next: None,
            position,
            marks: self.marks,
            look: settings.look(),
        };
        page.follow(now, |_| self.files);
        if let Some(clip) = page.clip() {
            let playing = song.is_some_and(|song| song.file == clip.song().file);
            clip.refresh_lyrics(&self.lyrics, playing.then_some(position));
            clip.refresh_notes(self.notes.clone());
        }
    }
}

#[cfg(test)]
mod snapshot {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use egui::{Event, Key, Pos2};
    use encore::lyrics::{lrc, Lyrics, LyricsState};

    use super::*;
    use crate::app::keys::{chosen, steer};
    use crate::app::playback::Played;
    use crate::app::settings::Settings;
    use crate::art;
    use crate::config::{Config, FontEntry, LyricsAlign, LyricsFlow, LyricsWriting};
    use crate::export::Aspect;
    use crate::layout::Layout;
    use crate::player::{Neighbours, Origin, PlayState, PlayerState, SongInfo};
    use crate::ui::fonts::{DisplayFonts, Status, TextLook};
    use crate::ui::kit::{Glass, Screen, Script};
    use crate::ui::panel_theme::{is_light, theme_named};
    use crate::ui::toasts::{Progress, Toast, Toasts};
    use crate::ui::{ArtView, SongLyrics, View};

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
    /// default, or is `none` for a closed window. `_LAYOUT` gives the layout behind it by its id,
    /// `_FRAME=<width>x<height>` sets the size, 1920x1080 by default, `_COVER=<image file>` gives
    /// the cover and `_THEME=dark|light|cover` picks the theme. `_BESIDE=<before>,<after>` tells
    /// how many songs are around the current one, two each by default, `_COVERS=<image file>,...`
    /// gives them covers, the next one first, then the one before, and `_MOVED=<frames>` takes the
    /// picture so many frames after the song before has ended. With `_SONG=off` nothing is playing,
    /// and with `_SONG=none` there is no player. `_ALBUM=off` leaves out the album, `_ALIGN=left`
    /// puts the lyrics on the left, `_TINT=off` turns the album colours off, and `_FONTS=one`
    /// leaves one display font. With `_SAVED=on` the settings have no change to save.
    /// `_TOASTS=<count>` adds notifications, and `_EXPORT=on` the progress of an export.
    /// `_PLAY=paused` pauses the song, `_MODES=on|off` turns shuffle and repeat both on or off,
    /// where repeat alone is on by default, and `_TITLE=long` gives the songs long titles and
    /// artists. `_VOLUME=<percent>` sets the volume, 40 by default, or `none` for a player without
    /// one, and `_BAR=song` puts the pointer on the song in the controls, `_BAR=play` on their play
    /// button and `_BAR=volume` opens the volume's slider. `_POINT=<x>,<y>` puts it anywhere else,
    /// where it clicks and leaves with `_CLICK=on`, and `_HOLD=<key>` holds that key down.
    /// `_CLIP=<state>,...` is for the Export page: `other` plays another song than that of the
    /// clip, `gone` none, `long` has long lines, `untimed` lyrics without times, `none` no lyrics
    /// and `awaited` none yet, `far` is too long a clip, `sizes` has two of them ticked, `tail`
    /// begins near the end, and `plain` has neither files nor notes. `_NAV=folded|open` folds the
    /// navigation to its icons or not, and `_FOLDING=<frames>` changes that so many frames of 1/30
    /// s before the picture. With the window closed `_MENU=rest` shows the menu button, and
    /// `_MENU=hovered` with the pointer on it.
    ///
    /// `_LYRICS=<state>,...` is for the Lyrics page: `none` has a song without lyrics, `results`,
    /// `searching`, `nothing` and `failed` are what a search comes to, `file` adds one, `second`
    /// selects the second row, `edited` edits the selected one, `performers` and `delete` open
    /// that part of its row, `error` says that something went wrong, and `syncing` and `timing`
    /// open these views.
    #[test]
    #[ignore = "needs a GPU"]
    fn window_snapshot() {
        let env = |name: &str| std::env::var(format!("ENCORE_WINDOW_SNAPSHOT_{name}")).ok();
        let out = std::env::var_os("ENCORE_WINDOW_SNAPSHOT")
            .map_or_else(|| std::env::temp_dir().join("window.png"), Into::into);
        let page = env("PAGE").unwrap_or_else(|| "about".into());
        let mut window = AppWindow::default();
        let folded = env("NAV").map(|nav| nav == "folded");
        window.folded = folded;
        let folding: Option<i32> = env("FOLDING").map(|n| n.parse().expect("frames"));
        let page = (page != "none").then(|| page_named(&page));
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
        let mut player = PlayerState::snapshot(song.clone(), Duration::from_secs(41), play);
        player.queue_len = 48;
        player.source = Some("MPD".into());
        let modes = env("MODES");
        player.random = modes.as_deref() == Some("on");
        player.repeat = modes.as_deref() != Some("off");
        player.volume = match env("VOLUME").as_deref() {
            Some("none") => None,
            volume => Some(volume.map_or(40, |v| v.parse().expect("percent"))),
        };
        let beside = env("BESIDE").map_or([2, 2], |beside| {
            let (before, after) = beside.split_once(',').expect("<before>,<after>");
            [before, after].map(|n| n.parse::<usize>().expect("a number"))
        });
        let named = |(id, title, artist): (u32, &str, &str)| SongInfo {
            id,
            file: format!("{title}.flac"),
            title: if env("TITLE").is_some() {
                format!("{title} and Other Songs from the Harbour")
            } else {
                title.into()
            },
            artist: artist.into(),
            ..song.clone()
        };
        let before = [
            (10, "Slow Harbour", "Ada Quill"),
            (11, "Everything North of Here", "Ada Quill"),
        ];
        let after = [(12, "Lanterns", ""), (13, "Paper Boats", "Marlow Fern")];
        let (before, after) = (before.map(named), after.map(named));
        player.neighbours = Arc::new(Neighbours {
            before: Some(before[..beside[0]].to_vec()),
            after: after[..beside[1]].to_vec(),
            played: vec![],
        });
        // The song before is in the middle until this one plays.
        let moved: Option<i32> = env("MOVED").map(|n| n.parse().expect("frames"));
        let mut earlier = player.clone();
        earlier.current = Some(before[0].clone());
        earlier.neighbours = Arc::new(Neighbours {
            before: Some(vec![
                before[1].clone(),
                named((14, "Undertow", "Ada Quill")),
            ]),
            after: vec![song.clone(), after[0].clone()],
            played: vec![],
        });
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

        let clip = env("CLIP").unwrap_or_default();
        let clip = |state: &str| clip.split(',').any(|given| given == state);
        let times = [(30, 50), (8, 200), (205, 222)];
        let (from, to) = times[usize::from(clip("far")) + 2 * usize::from(clip("tail"))];
        let sung = [
            "Lanterns over water",
            "Nobody remembers the harbour",
            "",
            "Paper boats go sailing",
            "Leave a light on for the tide",
            "I kept your letters dry",
        ];
        let long = "Would you wait for me where the paper boats go sailing out of the harbour, \
                    or have you gone ahead with all of the others?";
        let sung: String = (0..54)
            .map(|i| {
                let line = if clip("long") && i % 3 > 0 {
                    long
                } else {
                    sung[i % sung.len()]
                };
                let at = 6 + 4 * i;
                format!("[{:02}:{:02}.00]{line}\n", at / 60, at % 60)
            })
            .collect();
        let store = lyrics::samples::Store::new();
        let page_state = env("LYRICS").unwrap_or_default();
        if !page_state.contains("none") {
            store.cache(&song.lyrics_key(), &lyrics::samples::sung());
            store.wait(&song.lyrics_key());
        }
        let known = Known {
            lyrics: SongLyrics {
                state: if clip("none") {
                    LyricsState::NotFound
                } else if clip("awaited") {
                    LyricsState::Loading
                } else if clip("untimed") {
                    LyricsState::Found(Arc::new(Lyrics::Plain(vec!["Lanterns".into()])))
                } else {
                    LyricsState::Found(Arc::new(lrc::parse_lrc(&sung)))
                },
                singers: None,
            },
            notes: if clip("plain") {
                export::SongNotes::Nothing
            } else {
                export::SongNotes::Awaited
            },
            files: export::Files {
                artist: !clip("plain"),
                audio: !clip("plain"),
            },
            marks: Marks {
                start: Some(Duration::from_secs(from)),
                end: Some(Duration::from_secs(to)),
            },
        };

        // The song that the clip is of plays only at first.
        let at_first = player.clone();
        if clip("other") {
            player.current = Some(after[1].clone());
        } else if clip("gone") {
            player.current = None;
        }

        let r = Screen::new([w, h]);
        let mut settings = settings(&config, env("FONTS").is_some());
        settings.layout = layout;
        settings.tint = env("TINT").is_none();
        settings.motion = false;
        settings.artist_bg.clear();
        if env("ALIGN").is_some() {
            settings.lyrics_align.insert(layout, LyricsAlign::Left);
        }
        let paths = env("COVERS");
        let paths = paths.iter().flat_map(|paths| paths.split(','));
        let songs = [&after[0], &before[0], &after[1], &before[1]];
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
        if env("SAVED").is_some() {
            settings.save(|_| Ok(vec![])).expect("nothing to go wrong");
        }
        let light = is_light(settings.window_theme, &art);
        let size = Vec2::new(w as f32, h as f32);
        let theme = material.theme(light, size);
        let side = {
            let screen = Rect::from_min_size(Pos2::ZERO, size);
            let page = placement(screen, theme.scale, folded).page;
            let room = page.size() - Vec2::splat(2.0 * theme.px(GAP_XL));
            home::side_cover(&theme, room, columns(&theme, Page::Home, page)).ceil() as u32
        };
        let covers = paths.zip(songs).map(|(path, song)| {
            let picture = image::open(path).expect("cover");
            art::cover_beside(r.ctx(), song, picture, side)
        });
        let covers: Vec<_> = covers.collect();
        let played = Played::default();
        let arounds = [&earlier, &player].map(|player| played.around(player));
        let shown = |now: bool| Env {
            config: &config,
            settings: &settings,
            player: if now { &player } else { &earlier },
            lyrics: Some(&lyrics),
            provider: &store.provider,
            layout,
            font: "Figtree",
            fullscreen: true,
            art_file: cover.as_ref().map(|art| art.song_file.as_str()),
            art,
            around: &arounds[usize::from(now)],
            covers: &covers,
            progress: None,
        };
        let playing = Playing {
            position: player.elapsed(),
            volume: player.volume,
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
        // Where the pointer goes on the controls, and whether it clicks there.
        let bar = env("BAR").map(|part| {
            let bar =
                placement(Rect::from_min_size(Pos2::ZERO, size), theme.scale, folded).controls;
            let end = theme.px(46.0);
            match part.as_str() {
                "song" => (bar.center(), false),
                "play" => (bar.left_center() + Vec2::new(theme.px(102.0), 0.0), false),
                "volume" => (bar.right_center() - Vec2::new(end, 0.0), true),
                part => panic!("no {part}"),
            }
        });
        let point = env("POINT").map(|at| {
            let (x, y) = at.split_once(',').expect("<x>,<y>");
            Pos2::new(x.parse().expect("x"), y.parse().expect("y"))
        });
        let clicks = env("CLICK").is_some();
        let hold = env("HOLD").map(|name| Key::from_name(&name).expect("a key"));
        let (gpu, mut glass) = (r.state(), Glass::default());
        for i in 0..20 {
            // It opens in the second frame.
            if let Some(page) = page.filter(|_| i == 1) {
                steer(&mut window, chosen(Choice::Page(page)));
                assert_eq!(window.page(), Some(page), "not a page of the window");
            }
            if i == 3 && clip("sizes") {
                window.export.tick(Aspect::Landscape);
            }
            let playing_now = if i < 3 { &at_first } else { &player };
            known.follow(&mut window, playing_now, &settings);
            let now = lyrics::Now {
                song: playing_now.current.as_ref(),
                position: playing_now.elapsed(),
                playing: true,
                typing: false,
            };
            window.follow_lyrics(r.ctx(), &store.provider, &now);
            if i == 3 && !page_state.is_empty() {
                window.lyrics.pose(&page_state);
            }
            if folding.is_some_and(|frames| i == 19 - frames) {
                window.folded = window.folded.map(|folded| !folded);
            }
            if let Some(to) = pointer.filter(|_| i < 2) {
                let at = to - Vec2::splat((1 - i) as f32);
                *events.lock().expect("events") = vec![Event::PointerMoved(at)];
            }
            if let Some((pos, clicks)) = bar {
                let button = |pressed| Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                *events.lock().expect("events") = match i {
                    3 => vec![Event::PointerMoved(pos)],
                    4 | 5 if clicks => vec![button(i == 4)],
                    _ => vec![],
                };
            }
            if i == 3 {
                let mut events = events.lock().expect("events");
                events.extend(point.map(Event::PointerMoved));
                events.extend(hold.map(|key| Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }));
            }
            if let Some(pos) = point.filter(|_| clicks && (4..7).contains(&i)) {
                let event = Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: i == 4,
                    modifiers: egui::Modifiers::NONE,
                };
                let event = if i == 6 { Event::PointerGone } else { event };
                events.lock().expect("events").push(event);
            }
            r.frame(f64::from(i) / 30.0, |ui| {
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
                glass.follow(&ctx, Some(&gpu), &theme, window.shows(&ctx));
                let material = material.over(glass.pane());
                let now = moved.is_none_or(|moved| i >= 19 - moved);
                let shows = window.shows_progress();
                let progress = progress.as_ref();
                let env = Env {
                    progress: progress.filter(|_| shows),
                    ..shown(now)
                };
                window.show(&ctx, &theme, &material, &env, &playing);
                let page = window.place(&ctx, &theme).map(|place| place.page);
                toasts.show(&ctx, &theme, page, progress.filter(|_| !shows));
            });
        }
        r.picture().save(&out).expect("save");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use egui::{
        CursorIcon, Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, RawInput,
        TextureId, TouchPhase,
    };
    use encore::lyrics::{LyricLine, Lyrics, LyricsState};

    use super::*;
    use crate::app::keys::{self, chosen, key_action, steer, Action, Open, Press};
    use crate::app::playback::{Around, Played};
    use crate::app::settings::{Change, Settings};
    use crate::art::{self, ArtTextures, Cover};
    use crate::config::{
        Config, FontEntry, LyricsAlign, LyricsFlow, LyricsWriting, SaveError, Source, WindowTheme,
    };
    use crate::layout::Layout;
    use crate::player::{Command, Neighbours, Origin, PlayState, PlayerState, SongInfo};
    use crate::ui::fonts::{DisplayFonts, Status, TextLook};
    use crate::ui::kit::{Pane, COLUMN_GAP, GAP_L, MAIN_HEIGHT, NAV_HEIGHT, NAV_MIDDLE};
    use crate::ui::pages::lyrics::samples::Store;
    use crate::ui::pages::shortcuts::Group;
    use crate::ui::panel_theme::is_light;
    use crate::ui::toasts::{Clicked, Progress, Toast, Toasts};
    use crate::ui::{ArtView, SongLyrics, View};

    /// Sizes of Encore's window, with that of the panels together in each and whether the sidebar
    /// has icons alone.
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

    /// Every size of Encore's window that the tests of the panels go through.
    fn every_screen() -> impl Iterator<Item = Vec2> {
        let named = SCREENS.into_iter().map(|(screen, ..)| Vec2::from(screen));
        let widths = (400..2000).step_by(37).map(|w| Vec2::new(w as f32, 700.0));
        let heights = (300..2000).step_by(41).map(|h| Vec2::new(909.0, h as f32));
        named.chain(widths).chain(heights)
    }

    #[test]
    fn the_panels_are_together_in_the_middle() {
        for (screen, size, icons) in SCREENS {
            let screen = Vec2::from(screen);
            let place = placement(whole(screen), theme(screen).scale, None);
            assert_eq!(place.all().size(), Vec2::from(size), "{screen}");
            assert_eq!(place.sidebar_icons, icons, "{screen}");
        }
        for screen in every_screen() {
            let scale = theme(screen).scale;
            let all = placement(whole(screen), scale, None).all();
            let off = all.center() - whole(screen).center();
            assert!(off.abs().max_elem() <= 0.5, "{screen} {off}");
            let inside = whole(screen).shrink(EDGE * scale);
            assert!(inside.contains_rect(all), "{screen} {all:?}");
        }
    }

    #[test]
    fn the_panels_keep_their_gap_and_are_aligned() {
        for screen in every_screen() {
            let scale = theme(screen).scale;
            let place = placement(whole(screen), scale, None);
            let Placement {
                sidebar,
                page,
                controls,
                ..
            } = place;
            let gap = (12.0 * scale).round();
            assert_eq!(page.left() - sidebar.right(), gap, "{screen}");
            assert_eq!(controls.top() - page.bottom(), gap, "{screen}");
            assert_eq!(page.y_range(), sidebar.y_range(), "{screen}");
            assert_eq!(controls.center().x, page.center().x, "{screen}");
            assert_eq!(controls.height(), (64.0 * scale).round(), "{screen}");
            let width = [200.0, 64.0][usize::from(place.sidebar_icons)];
            assert_eq!(sidebar.width(), (width * scale).round(), "{screen}");
            // Narrower than the page where there is room, and never wider.
            let most = strip::WIDTH * scale + 1.0;
            assert!(controls.width() <= page.width().min(most), "{screen}");
            let least = page.width().min(strip::WIDTH * scale) - 2.0;
            assert!(controls.width() >= least, "{screen}");
            for panel in [sidebar, page, controls] {
                assert!(panel.is_positive(), "{screen} {panel:?}");
                assert_eq!(
                    panel,
                    Rect::from_min_max(panel.min.round(), panel.max.round())
                );
            }
        }
    }

    #[test]
    fn the_window_grows_taller_only_where_encore_is_narrow() {
        let size = |w, h| placement(whole(Vec2::new(w, h)), 1.0, None).all().size();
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

    fn fonts(list: &[&str]) -> DisplayFonts {
        let list: Vec<FontEntry> = list.iter().map(|font| FontEntry::plain(*font)).collect();
        DisplayFonts::new(&list, 0, None, || {})
    }

    /// The lyrics of a song with `count` lines, four seconds each, which read `text` and a number.
    fn lines(count: u64, text: &str) -> SongLyrics {
        let line = |i| LyricLine {
            time: Duration::from_secs(4 * i),
            text: format!("{text} {i}"),
        };
        let lines = Lyrics::Synced((0..count).map(line).collect());
        SongLyrics {
            state: LyricsState::Found(Arc::new(lines)),
            singers: None,
        }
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
        /// What the Export page gets to know.
        known: Known,
        art: Option<ArtTextures>,
        covers: Vec<Cover>,
        played: Played,
        art_file: Option<String>,
        glass: Option<Pane>,
        /// The lyrics that the Lyrics page finds, or none.
        store: Option<Store>,
        /// Where the player is, if not where its state says.
        position: Option<Duration>,
        /// The keys as the app has them, and whether they steer the window.
        keys: keys::Keys,
        steered: bool,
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
        /// The colour that each of them is filled with.
        fills: Vec<egui::Color32>,
        /// Those of them that can be seen and are no shadows.
        solid: Vec<(Rect, Rect)>,
        /// Whether each filled box is a shadow, in the order in which they are drawn.
        shadows: Vec<bool>,
        /// The icons and logos, with the area that they are cut off at.
        marks: Vec<(Rect, Rect)>,
        /// The level lines that can be seen, with the area that they are cut off at.
        rules: Vec<(Rect, Rect)>,
        /// Pictures that boxes are filled with.
        pictures: Vec<TextureId>,
        /// Those over a box that is still fading, or not, with the part that shows.
        parts: Vec<(TextureId, Rect, Rect, bool)>,
        repaint: Duration,
        /// What the keys do in the app, and what those of a page ask of the player.
        actions: Vec<Action>,
        commands: Vec<Command>,
        /// The clipboard is asked for its text, or is given this one.
        asked: bool,
        copied: Option<String>,
    }

    impl Drawn {
        fn find(&self, text: &str) -> Option<&Text> {
            self.texts.iter().find(|t| t.text == text)
        }

        /// As [`Self::find`], on the panel over `panel` alone.
        fn on(&self, panel: Rect, text: &str) -> Option<&Text> {
            let there = |t: &&Text| t.text == text && panel.contains_rect(t.clip);
            self.texts.iter().find(there)
        }

        fn has(&self, text: &str) -> bool {
            self.find(text).is_some()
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
                    self.fills.push(r.fill);
                    self.shadows.push(r.blur_width > 0.0);
                    if r.blur_width == 0.0 && r.fill != egui::Color32::TRANSPARENT {
                        self.solid.push((r.rect, clip));
                    }
                    let picture = r.brush.as_ref().map(|brush| brush.fill_texture_id);
                    self.pictures.extend(picture);
                    let part = |brush: &std::sync::Arc<egui::epaint::Brush>| {
                        let fades = r.fill.a() < 255;
                        (brush.fill_texture_id, r.rect, brush.uv, fades)
                    };
                    self.parts.extend(r.brush.as_ref().map(part));
                }
                Shape::Mesh(mesh) if mesh.texture_id != TextureId::default() => {
                    self.pictures.push(mesh.texture_id);
                }
                Shape::Mesh(mesh) => self.marks.push((mesh.calc_bounds(), clip)),
                Shape::LineSegment { points, stroke }
                    if points[0].y == points[1].y && stroke.color.a() > 0 =>
                {
                    self.rules.push((Rect::from_points(points), clip));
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
            let mut player =
                PlayerState::snapshot(song(), Duration::from_secs(5), PlayState::Playing);
            player.volume = Some(40);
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
                known: Known {
                    lyrics: lines(40, "Lanterns"),
                    notes: export::SongNotes::Nothing,
                    files: export::Files {
                        artist: true,
                        audio: true,
                    },
                    marks: Marks::default(),
                },
                art: None,
                covers: vec![],
                played: Played::default(),
                art_file: Some("Marlow Fern/Cover.flac".into()),
                glass: None,
                store: None,
                position: None,
                keys: keys::Keys::default(),
                steered: false,
                through: 0,
            };
            // The first frame only measures the window.
            bench.frame(vec![]);
            bench
        }

        /// As [`Self::new`], with the sidebar folded or not, at rest.
        fn folded(screen: impl Into<Vec2>, page: Page, folded: bool) -> Self {
            let mut b = Self::new(screen, page);
            b.window.folded = Some(folded);
            settle(&mut b);
            b
        }

        fn parts(&self) -> Placement {
            let place = self.window.place(&self.ctx, &theme(self.screen));
            place.expect("an open window")
        }

        fn frame(&mut self, events: Vec<Event>) -> Drawn {
            self.time += 0.05;
            let input = RawInput {
                screen_rect: Some(whole(self.screen)),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            self.frame_of(input)
        }

        /// A frame with everything that `input` has.
        fn frame_of(&mut self, mut input: RawInput) -> Drawn {
            self.keys.hook(&self.ctx, &mut input);
            let light = is_light(self.settings.window_theme, &ArtView::default());
            let t = PanelTheme::new(None, light, self.screen);
            let mut drawn = Drawn::default();
            self.known
                .follow(&mut self.window, &self.player, &self.settings);
            let progress = self.progress.as_ref();
            let (on_page, in_toast) = if self.window.shows_progress() {
                (progress, None)
            } else {
                (None, progress)
            };
            let lyrics = LyricsState::NotFound;
            let around = self.played.around(&self.player);
            let art = ArtView {
                current: self.art.as_ref(),
                ..Default::default()
            };
            let provider = match &self.store {
                Some(store) => &store.provider,
                None => lyrics::samples::nothing(),
            };
            let position = self.position.unwrap_or(self.player.elapsed());
            let mut output = self.ctx.run_ui(input, |ui| {
                let presses = ui.input(|i| self.keys.presses(&i.events));
                for press in presses {
                    let open = Open {
                        page: self.window.page(),
                        syncing: self.window.is_syncing(),
                        typing: self.keys.typing(),
                    };
                    let Some(action) = key_action(press, open) else {
                        continue;
                    };
                    drawn.actions.push(action);
                    if self.steered {
                        steer(&mut self.window, action);
                    }
                }
                let now = lyrics::Now {
                    song: self.player.current.as_ref(),
                    position,
                    playing: self.player.state == PlayState::Playing,
                    typing: self.keys.typing(),
                };
                let commands = self.window.follow_lyrics(ui.ctx(), provider, &now);
                drawn.commands.extend(commands);
                let layout = ui.interact(whole(self.screen), Id::unique("layout"), Sense::click());
                self.through += usize::from(layout.clicked());
                let env = Env {
                    config: &self.config,
                    settings: &self.settings,
                    player: &self.player,
                    lyrics: Some(&lyrics),
                    provider,
                    layout: self.settings.layout,
                    font: "Figtree",
                    fullscreen: self.fullscreen,
                    art_file: self.art_file.as_deref(),
                    art,
                    around: &around,
                    covers: &self.covers,
                    progress: on_page,
                };
                let playing = Playing {
                    position,
                    volume: self.player.volume,
                    cover: None,
                };
                let ctx = ui.ctx().clone();
                let material = Material::default().over(self.glass);
                let choice = self.window.show(&ctx, &t, &material, &env, &playing);
                drawn.choice = drawn.choice.or(choice);
                for toast in self.window.take_toasts() {
                    self.toasts.push(toast);
                }
                let page = self.window.place(&ctx, &t).map(|place| place.page);
                let clicked = self.toasts.show(&ctx, &t, page, in_toast);
                drawn.clicked = drawn.clicked.take().or(clicked);
            });
            output.textures_delta.clear();
            let root = &output.viewport_output[&egui::ViewportId::ROOT];
            drawn.repaint = root.repaint_delay;
            let paste = egui::ViewportCommand::RequestPaste;
            drawn.asked = root.commands.contains(&paste);
            let commands = output.platform_output.commands.iter();
            drawn.copied = commands.fold(None, |copied, command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => copied,
            });
            for shape in &output.shapes {
                drawn.add(&shape.shape, shape.clip_rect);
            }
            drawn
        }

        /// Turns the wheel by `lines` at `pos` and returns what that chose in the window.
        fn scroll(&mut self, pos: Pos2, lines: f32) -> Option<Choice> {
            let wheel = Event::MouseWheel {
                source: egui::MouseWheelSource::Wheel,
                unit: MouseWheelUnit::Line,
                delta: Vec2::new(0.0, lines),
                phase: TouchPhase::Move,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![wheel]).choice
        }

        /// The middle of the button that opens the volume's slider.
        fn volume(&self) -> Pos2 {
            let t = theme(self.screen);
            self.parts().controls.right_center() - Vec2::new(t.px(46.0), 0.0)
        }

        /// Opens the volume's slider and returns a spot in its middle, over the page.
        fn open_slider(&mut self) -> Pos2 {
            let at = self.volume();
            assert_eq!(self.click(at), None);
            for _ in 0..5 {
                self.frame(vec![]);
            }
            assert!(strip::slider_open(&self.ctx));
            let t = theme(self.screen);
            let controls = self.parts().controls;
            Pos2::new(at.x, controls.top() - t.px(80.0))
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

        /// The rows of the sidebar.
        fn rows(&self) -> sidebar::Rows {
            let t = theme(self.screen);
            sidebar::Rows::of(&t, self.parts().sidebar.height() - 2.0 * t.px(GAP_M))
        }

        /// The middle of the logo.
        fn logo(&self) -> Pos2 {
            let t = theme(self.screen);
            let corner = self.parts().sidebar.min + Vec2::splat(t.px(GAP_M));
            corner + Vec2::new(t.px(NAV_MIDDLE), self.rows().logo / 2.0)
        }

        /// The middle of the entry at `index` of the sidebar, counted from its bottom when
        /// `from_bottom`.
        fn entry(&self, index: usize, from_bottom: bool) -> Pos2 {
            let t = theme(self.screen);
            let sidebar = self.parts().sidebar;
            let rows = self.rows();
            let off = t.px(GAP_M) + rows.entry / 2.0 + index as f32 * (rows.entry + rows.gap);
            let y = if from_bottom {
                sidebar.bottom() - off
            } else {
                sidebar.top() + rows.logo + rows.logo_gap + off
            };
            Pos2::new(sidebar.center().x, y)
        }
    }

    /// Each panel has the part of the glass that is behind it, from the first moment that it can be
    /// seen, at every size of Encore's window.
    #[test]
    fn the_glass_stays_in_place_while_the_window_fades() {
        for screen in every_screen() {
            let texture = TextureId::User(3);
            let pane = Pane {
                texture,
                over: whole(screen),
            };
            let mut b = Bench::new(screen, Page::About);
            b.glass = Some(pane);
            let place = b.parts();
            let panels = [place.sidebar, place.page, place.controls];
            for _ in 0..5 {
                b.frame(vec![]);
            }
            let mut faded = 0;
            for frame in 0..14 {
                match frame {
                    1 => b.window.close(),
                    7 => b.window.open(Page::About),
                    _ => {}
                }
                let shows = b.window.shows(&b.ctx);
                let drawn = b.frame(vec![]);
                let glass = drawn.parts.iter().filter(|part| part.0 == texture);
                let glass: Vec<_> = glass.collect();
                assert!(shows || glass.is_empty(), "{screen} {frame}");
                for ((_, rect, uv, fades), panel) in glass.iter().zip(panels) {
                    faded += usize::from(*fades);
                    assert_eq!(*rect, panel, "{screen} {frame}");
                    assert_eq!(*uv, pane.behind(panel), "{screen} {frame}");
                }
                assert!([0, 3].contains(&glass.len()), "{screen} {frame}");
            }
            assert!(faded >= 6, "{screen} {faded}");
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
    fn every_page_opens_without_a_song() {
        for screen in [[640.0, 480.0], [1920.0, 1080.0]] {
            let mut b = Bench::new(screen, Page::About);
            b.player = PlayerState::default();
            for (i, page) in Page::ALL.into_iter().enumerate() {
                let at = b.entry(i, false);
                assert_eq!(b.click(at), Some(Choice::Page(page)), "{page:?}");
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
    fn the_entries_of_the_sidebar_fit_and_the_actions_are_apart() {
        for (screen, ..) in SCREENS {
            let b = Bench::new(screen, Page::About);
            let t = theme(b.screen);
            let rows = b.rows();
            let full = rows.entry == t.px(NAV_HEIGHT);
            assert_eq!(full, screen[1] > 480.0, "{screen:?}");
            let apart = b.entry(1, true).y - b.entry(5, false).y - rows.entry;
            assert!(apart > 1.9 * rows.gap, "{screen:?} {apart}");
        }
    }

    /// What the sidebar has of icons and names, at rest.
    fn navigation(b: &mut Bench) -> (Vec<Rect>, Vec<String>) {
        let sidebar = b.parts().sidebar;
        let drawn = b.frame(vec![]);
        let marks = drawn.marks.iter().filter(|(_, clip)| *clip == sidebar);
        let texts = drawn.texts.iter().filter(|t| t.clip == sidebar);
        (
            marks.map(|(rect, _)| *rect).collect(),
            texts.map(|t| t.text.clone()).collect(),
        )
    }

    #[test]
    fn a_click_on_the_logo_folds_the_sidebar_and_unfolds_it() {
        for (screen, size, icons) in SCREENS {
            let mut b = Bench::new(screen, Page::About);
            let before = b.parts();
            // At 640 a page beside the names would be too narrow.
            let folds = screen[0] > 640.0;
            assert_eq!(before.folds, folds, "{screen:?}");
            for click in 1..=3 {
                let logo = b.logo();
                assert_eq!(b.click(logo), None, "{screen:?}");
                settle(&mut b);
                let now = b.parts();
                let folded = icons != (folds && click % 2 == 1);
                assert_eq!(now.sidebar_icons, folded, "{screen:?} {click}");
                assert_eq!(now.all().size(), Vec2::from(size), "{screen:?}");
                assert_eq!(now.all(), before.all(), "{screen:?}");
                assert_eq!(now.page.right(), before.page.right(), "{screen:?}");
                let (marks, names) = navigation(&mut b);
                assert_eq!(marks.len(), 9, "{screen:?}");
                assert_eq!(names.len(), if folded { 0 } else { 8 }, "{screen:?}");
            }
            assert_eq!(b.through, 0);
        }
    }

    #[test]
    fn the_sidebar_unfolds_only_beside_a_page_wide_enough() {
        let mut both = [0, 0];
        for screen in every_screen() {
            let t = theme(screen);
            let of = |folded| placement(whole(screen), t.scale, Some(folded));
            let (folded, open) = (of(true), of(false));
            assert!(folded.sidebar_icons, "{screen}");
            assert_eq!(open.sidebar_icons, !open.folds, "{screen}");
            assert_eq!(folded.folds, open.folds, "{screen}");
            let beside = folded.all().width() - t.px(200.0 + 12.0);
            if (beside - t.px(480.0)).abs() > 2.0 {
                assert_eq!(open.folds, beside > t.px(480.0), "{screen}");
            }
            both[usize::from(open.folds)] += 1;
        }
        assert!(both.iter().all(|n| *n > 5), "{both:?}");
    }

    #[test]
    fn the_choice_to_fold_holds_on_every_page_and_after_closing() {
        for (screen, _, icons) in SCREENS.into_iter().skip(1) {
            let mut b = Bench::new(screen, Page::About);
            let logo = b.logo();
            b.click(logo);
            for page in Page::ALL {
                b.window.open(page);
                settle(&mut b);
                assert_eq!(b.parts().sidebar_icons, !icons, "{screen:?} {page:?}");
            }
            b.window.close();
            settle(&mut b);
            b.window.toggle();
            // From its first frame on.
            assert_eq!(b.parts().sidebar_icons, !icons, "{screen:?}");
            // It wins over the width of Encore's window.
            for other in [[909.0, 998.0], [1920.0, 1080.0]] {
                b.screen = other.into();
                settle(&mut b);
                assert_eq!(b.parts().sidebar_icons, !icons, "{screen:?} {other:?}");
            }
        }
    }

    #[test]
    fn the_icons_and_the_logo_stay_on_one_line_as_the_sidebar_folds() {
        for (screen, ..) in SCREENS.into_iter().skip(1) {
            let of = |folded| navigation(&mut Bench::folded(screen, Page::About, folded)).0;
            let (folded, open) = (of(true), of(false));
            assert_eq!(folded, open, "{screen:?}");
            let b = Bench::folded(screen, Page::About, true);
            let t = theme(b.screen);
            let middle = b.parts().sidebar.center().x;
            assert_eq!(folded.len(), 9);
            for (i, mark) in folded.iter().enumerate() {
                let off = (mark.center().x - middle).abs();
                assert!(off <= t.px(1.0), "{screen:?} {i} {off}");
            }
        }
    }

    #[test]
    fn the_sidebar_folds_evenly_and_comes_to_rest() {
        let mut b = Bench::folded([1920.0, 1080.0], Page::About, false);
        let before = b.parts();
        let (icons, _) = navigation(&mut b);
        b.window.folded = Some(true);
        let mut widths = vec![];
        for _ in 0..12 {
            let place = b.parts();
            assert_eq!(place.all(), before.all());
            assert_eq!(place.page.left() - place.sidebar.right(), 12.0);
            widths.push(place.sidebar.width());
            // A name goes before the edge gets to it.
            let drawn = b.frame(vec![]);
            let sidebar = b.parts().sidebar;
            for name in drawn.texts.iter().filter(|t| t.clip == sidebar) {
                assert!(name.rect.right() < sidebar.right(), "{}", name.text);
            }
            let marks = drawn.marks.iter().filter(|(_, clip)| *clip == sidebar);
            assert_eq!(marks.map(|(rect, _)| *rect).collect::<Vec<_>>(), icons);
        }
        assert!(widths.is_sorted_by(|a, b| a >= b), "{widths:?}");
        assert_eq!((widths[0], widths[11]), (200.0, 64.0));
        let between = widths.iter().filter(|w| (65.0..199.0).contains(*w));
        assert!(between.count() >= 2, "{widths:?}");
        let rest = b.frame(vec![]);
        assert!(rest.repaint > Duration::from_secs(60));
    }

    #[test]
    fn the_logo_says_what_a_click_does() {
        for (screen, folded, says) in [
            ([1920.0, 1080.0], false, Some("Show icons only")),
            ([1920.0, 1080.0], true, Some("Show names")),
            ([640.0, 480.0], true, None),
        ] {
            let mut b = Bench::folded(screen, Page::About, folded);
            let logo = b.logo();
            b.frame(vec![Event::PointerMoved(logo)]);
            let mut shown = vec![];
            for _ in 0..30 {
                shown.extend(b.frame(vec![]).texts.into_iter().map(|t| t.text));
            }
            for text in ["Show icons only", "Show names"] {
                let there = shown.iter().any(|t| t == text);
                assert_eq!(there, says == Some(text), "{screen:?} {text}");
            }
        }
    }

    #[test]
    fn a_click_outside_closes_the_window_and_one_inside_does_not() {
        for (screen, ..) in SCREENS {
            for page in Page::ALL {
                let mut b = Bench::new(screen, page);
                let Placement {
                    sidebar,
                    page,
                    controls,
                    ..
                } = b.parts();
                let near = 4.0;
                let mut outside = vec![
                    Pos2::new(5.0, 5.0),
                    sidebar.left_center() - Vec2::new(near, 0.0),
                    page.right_center() + Vec2::new(near, 0.0),
                    controls.center_bottom() + Vec2::new(0.0, near),
                    // Below the sidebar, beside the controls.
                    Pos2::new(sidebar.center().x, controls.center().y),
                    controls.left_center() - Vec2::new(near, 0.0),
                ];
                if controls.right() + 2.0 * near < page.right() {
                    outside.push(controls.right_center() + Vec2::new(near, 0.0));
                }
                for at in outside {
                    assert_eq!(b.click(at), Some(Choice::Close), "{screen:?} {at}");
                }
                for inside in [
                    sidebar.left_top() + Vec2::splat(8.0),
                    sidebar.left_center() + Vec2::new(near, 0.0),
                    page.left_bottom() + Vec2::new(8.0, -8.0),
                    page.center_top() + Vec2::new(0.0, near),
                    controls.left_center() + Vec2::new(near, 0.0),
                    controls.right_center() - Vec2::new(near, 0.0),
                    // The gaps between the panels.
                    Pos2::new((sidebar.right() + page.left()) / 2.0, page.center().y),
                    Pos2::new(controls.center().x, (page.bottom() + controls.top()) / 2.0),
                ] {
                    assert_eq!(b.click(inside), None, "{screen:?} {inside}");
                }
                assert_eq!(b.through, 0, "{screen:?}");
            }
        }
    }

    #[test]
    fn no_panel_casts_its_shadow_on_another() {
        let mut b = Bench::new([1920.0, 1080.0], Page::About);
        let place = b.parts();
        let drawn = b.frame(vec![]);
        let panels = [place.sidebar, place.page, place.controls];
        let of = |shadow: bool, panel: Rect| {
            let boxes = drawn.boxes.iter().zip(&drawn.shadows).enumerate();
            let mut found = boxes.filter(|(_, ((rect, _), is))| {
                **is == shadow && (rect.center().x - panel.center().x).abs() < 0.5 && {
                    // A shadow is moved down.
                    (rect.size() - panel.size()).length() < 1.0
                }
            });
            found.next().expect("a panel").0
        };
        let last = panels.map(|panel| of(true, panel)).into_iter().max();
        let first = panels.map(|panel| of(false, panel)).into_iter().min();
        assert!(last < first, "{last:?} {first:?}");
    }

    /// Everything that can be done with the controls is there, whole and in the same place, on
    /// every page.
    #[test]
    fn the_controls_work_on_every_page() {
        for (screen, ..) in SCREENS {
            let mut places = vec![];
            for page in Page::ALL {
                let mut b = Bench::new(screen, page);
                b.frame(vec![]);
                let drawn = b.frame(vec![]);
                let bar = b.parts().controls;
                places.push(b.parts());
                let t = theme(b.screen);
                for text in drawn.texts.iter().filter(|t| t.clip == bar) {
                    assert!(bar.contains_rect(text.rect), "{screen:?} {}", text.text);
                }
                assert!(drawn
                    .texts
                    .iter()
                    .any(|t| t.clip == bar && t.text == "0:05"));
                let from = |end: Pos2, off: f32| end + Vec2::new(off * t.scale, 0.0);
                let [left, right] = [bar.left_center(), bar.right_center()];
                for (at, command) in [
                    (from(left, 46.0), Command::Previous),
                    (from(left, 102.0), Command::TogglePause),
                    (from(left, 158.0), Command::Next),
                    (from(right, -158.0), Command::ToggleRandom),
                    (from(right, -102.0), Command::ToggleRepeat),
                ] {
                    let choice = Some(Choice::Playback(command));
                    assert_eq!(b.click(at), choice, "{screen:?} {page:?}");
                }
                // The line at the foot of the song's tile, and the wheel over the volume.
                let seek = Pos2::new(bar.center().x, bar.bottom() - t.px(10.0));
                let choice = b.click(seek);
                let Some(Choice::Playback(Command::SeekTo(to))) = choice else {
                    panic!("{screen:?} {page:?} {choice:?}");
                };
                assert!(to.abs_diff(Duration::from_secs(100)) < Duration::from_secs(2));
                let volume = b.scroll(from(right, -46.0), 1.0);
                assert_eq!(volume, Some(Choice::Volume(45)), "{screen:?} {page:?}");
                assert_eq!(b.window.page(), Some(page));
                assert_eq!(b.through, 0);
            }
            places.dedup();
            assert_eq!(places.len(), 1, "{screen:?} {places:?}");
        }
    }

    #[test]
    fn the_slider_of_the_volume_takes_its_clicks_from_the_page() {
        for (screen, ..) in SCREENS {
            for page in Page::ALL {
                let mut b = Bench::new(screen, page);
                let on_it = b.open_slider();
                assert!(b.parts().page.contains(on_it), "{screen:?}");
                let choice = b.click(on_it);
                let Some(Choice::Volume(percent)) = choice else {
                    panic!("{screen:?} {page:?} {choice:?}");
                };
                assert!((40..75).contains(&percent), "{percent}");
                assert!(strip::slider_open(&b.ctx), "{screen:?} {page:?}");
                // The number at its top does nothing, and neither lets go of the slider.
                let t = theme(b.screen);
                let number = on_it - Vec2::new(0.0, t.px(74.0));
                assert_eq!(b.click(number), None, "{screen:?} {page:?}");
                assert!(strip::slider_open(&b.ctx), "{screen:?} {page:?}");
                // The wheel turns the volume there and leaves the page where it is.
                let texts = |b: &mut Bench| -> Vec<(String, Rect)> {
                    let areas = [b.parts().page, above_the_line(b)];
                    let drawn = b.frame(vec![]).texts.into_iter();
                    let drawn = drawn.filter(|t| areas.contains(&t.clip));
                    drawn.map(|t| (t.text, t.rect)).collect()
                };
                let before = texts(&mut b);
                assert_eq!(b.scroll(on_it, -2.0), Some(Choice::Volume(30)));
                for _ in 0..10 {
                    b.frame(vec![]);
                }
                assert_eq!(texts(&mut b).len(), before.len());
                let places = |texts: &[(String, Rect)]| -> Vec<Pos2> {
                    texts.iter().map(|(_, rect)| rect.left_top()).collect()
                };
                assert_eq!(places(&texts(&mut b)), places(&before), "{screen:?}");
                assert_eq!((b.window.page(), b.through), (Some(page), 0));
            }
        }
    }

    #[test]
    fn a_click_elsewhere_closes_the_slider_and_not_the_window() {
        for (screen, ..) in SCREENS {
            let mut b = Bench::new(screen, Page::About);
            let Placement {
                sidebar,
                page,
                controls,
                ..
            } = b.parts();
            for elsewhere in [
                // Beside the window, and what is beside the controls.
                Pos2::new(5.0, 5.0),
                Pos2::new(sidebar.center().x, controls.center().y),
                page.left_bottom() + Vec2::new(8.0, -8.0),
                controls.left_center() + Vec2::new(4.0, 0.0),
                b.volume(),
            ] {
                b.open_slider();
                assert_eq!(b.click(elsewhere), None, "{screen:?} {elsewhere}");
                assert!(!strip::slider_open(&b.ctx), "{screen:?} {elsewhere}");
            }
            // What else is there works at once.
            b.open_slider();
            let play = controls.left_center() + Vec2::new(theme(b.screen).px(102.0), 0.0);
            let pause = Some(Choice::Playback(Command::TogglePause));
            assert_eq!(b.click(play), pause);
            assert!(!strip::slider_open(&b.ctx));
            // The next click beside the window closes that.
            assert_eq!(b.click(Pos2::new(5.0, 5.0)), Some(Choice::Close));
            assert_eq!(b.through, 0);
        }
    }

    #[test]
    fn a_drag_on_the_page_leaves_the_slider_above_it() {
        for (screen, ..) in SCREENS {
            let mut b = Bench::new(screen, Page::About);
            let on_it = b.open_slider();
            let from = b.parts().page.left_top() + Vec2::splat(40.0);
            let to = from + Vec2::new(60.0, 60.0);
            let button = |pos, pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            for event in [
                Event::PointerMoved(from),
                button(from, true),
                Event::PointerMoved(to),
                button(to, false),
            ] {
                assert_eq!(b.frame(vec![event]).choice, None);
            }
            assert!(strip::slider_open(&b.ctx), "{screen:?}");
            let choice = b.click(on_it);
            assert!(matches!(choice, Some(Choice::Volume(_))), "{choice:?}");
        }
    }

    #[test]
    fn the_slider_goes_with_the_window_and_the_volume() {
        let mut b = Bench::new([1920.0, 1080.0], Page::About);
        b.open_slider();
        b.window.close();
        b.frame(vec![]);
        assert!(!strip::slider_open(&b.ctx));
        b.window.open(Page::About);
        for _ in 0..5 {
            b.frame(vec![]);
        }
        b.open_slider();
        b.player.volume = None;
        for _ in 0..2 {
            b.frame(vec![]);
        }
        assert!(!strip::slider_open(&b.ctx));
    }

    #[test]
    fn no_page_draws_its_own_name_or_a_close_button() {
        for (screen, ..) in SCREENS {
            for page in Page::ALL {
                let mut b = Bench::new(screen, page);
                b.frame(vec![]);
                let drawn = b.frame(vec![]);
                let Placement { page: area, .. } = b.parts();
                let on_page = |t: &&Text| area.contains_rect(t.clip);
                let texts: Vec<&Text> = drawn.texts.iter().filter(on_page).collect();
                // The Shortcuts page names the others, but not itself.
                let named = texts.iter().any(|t| t.text == page.title());
                assert!(!named, "{screen:?} {page:?}");
                // What it has begins at its padding.
                let t = theme(b.screen);
                let sections = matches!(page, Page::Display | Page::About);
                let top = area.top() + t.px(if sections { PAGE_PAD } else { GAP_XL });
                let areas = [area, above_the_line(&b)];
                let boxes = drawn.solid.iter();
                let boxes = boxes.filter(|(_, clip)| areas.contains(clip));
                let boxes = boxes.map(|(rect, _)| rect.top());
                let tops = texts.iter().map(|t| t.rect.top()).chain(boxes);
                let first = tops.fold(f32::INFINITY, f32::min);
                if matches!(page, Page::Export | Page::Lyrics) {
                    // The area for the lyrics reaches into it.
                    let begins = top - t.px(GAP_L)..top + t.px(PAGE_PAD);
                    assert!(begins.contains(&first), "{screen:?} {first} {top}");
                    continue;
                }
                // Home and the keyboard are in the middle of theirs.
                let middle = matches!(page, Page::Home | Page::Shortcuts);
                assert!(
                    (first - top).abs() < 1.5 || (middle && first > top - 1.5),
                    "{screen:?} {page:?} {first} {top}"
                );
                // Where such a button would be.
                let corner = area.right_top() + Vec2::new(-t.px(31.0), t.px(32.0));
                assert_ne!(b.click(corner), Some(Choice::Close), "{screen:?}");
            }
        }
    }

    #[test]
    fn a_window_at_rest_asks_for_no_frames() {
        for (screen, ..) in SCREENS {
            for page in Page::ALL {
                let mut b = Bench::new(screen, page);
                for _ in 0..10 {
                    b.frame(vec![]);
                }
                let rest = b.frame(vec![]);
                assert!(!rest.texts.is_empty());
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
        let quit = b.entry(0, true);
        b.window.close();
        // It fades out over a few frames.
        let fading = b.frame(vec![]);
        assert!(fading.find("Encore").is_some());
        assert_eq!(b.click(quit), None);
        for _ in 0..5 {
            b.frame(vec![]);
        }
        let closed = b.frame(vec![]);
        assert!(closed.texts.is_empty() && closed.boxes.is_empty());
        assert!(closed.repaint > Duration::from_secs(60));
        let before = b.through;
        assert_eq!(b.click(quit), None);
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
        let mut texts = drawn.texts.iter();
        let end = texts
            .find(|t| t.text == last && on_page(&t.clip))
            .unwrap_or_else(|| panic!("{screen}: no {last}"));
        assert!(page.contains_rect(end.rect), "{screen} {:?}", end.rect);
    }

    #[test]
    fn about_fits_its_area_at_every_size() {
        for (screen, ..) in SCREENS {
            for folded in [true, false] {
                let mut b = Bench::folded(screen, Page::About, folded);
                assert_page_fits(&mut b, "Online lyrics");
            }
        }
    }

    #[test]
    fn shortcuts_fit_their_area_at_every_size() {
        for (screen, ..) in SCREENS {
            for folded in [true, false] {
                let mut b = Bench::folded(screen, Page::Shortcuts, folded);
                assert_page_fits(&mut b, "Quit");
            }
        }
    }

    #[test]
    fn export_fits_its_area_at_every_size() {
        for (screen, ..) in SCREENS {
            for folded in [true, false] {
                let mut b = Bench::folded(screen, Page::Export, folded);
                b.known.lyrics = lines(40, &endless());
                b.window.export = ExportPage::default();
                b.known.marks = Marks {
                    start: Some(Duration::ZERO),
                    end: Some(Duration::from_secs(190)),
                };
                b.player.current.as_mut().expect("a song").title = endless();
                b.progress = Some(Progress {
                    title: endless(),
                    ..progress()
                });
                for layout in Layout::all() {
                    b.settings.layout = layout;
                    // What exports is there from the first moment and does not scroll away.
                    for _ in 0..2 {
                        let drawn = b.frame(vec![]);
                        let page = b.parts().page;
                        let button = drawn.texts.iter().find(|t| t.text.starts_with("Export 1"));
                        let button = button.unwrap_or_else(|| panic!("{screen:?} {layout:?}"));
                        assert!(page.contains_rect(button.rect), "{screen:?}");
                        // Nothing else is where it says why it cannot.
                        for foot in ["Clips are limited to 3 minutes.", "Cancel"] {
                            let place = text_at(&b, &drawn, foot).shrink(1.0);
                            let seen = |t: &&Text| t.clip.intersect(t.rect).intersects(place);
                            assert_eq!(drawn.texts.iter().filter(seen).count(), 1, "{foot}");
                        }
                        assert_page_fits(&mut b, "Quality");
                    }
                }
            }
        }
    }

    #[test]
    fn export_shows_everything_at_once_in_two_columns() {
        for screen in [[1280.0, 720.0], [1920.0, 1080.0], [3840.0, 2160.0]] {
            for layout in Layout::all() {
                let mut b = Bench::new(screen, Page::Export);
                b.settings.layout = layout;
                settle(&mut b);
                let drawn = b.frame(vec![]);
                let t = theme(b.screen);
                assert_eq!(columns(&t, Page::Export, b.parts().page), 2);
                for text in ["Set to now", "Style", "Size", "Picture", "Quality"] {
                    let text = drawn.find(text).expect(text);
                    assert!(
                        text.clip.contains_rect(text.rect),
                        "{screen:?} {}",
                        text.text
                    );
                }
                let of = |text| text_at(&b, &drawn, text);
                let level = of("Quality").bottom() + t.px(GAP_M) < of("Export 1 clip").top();
                assert!(level, "{screen:?}");
            }
        }
    }

    fn progress() -> Progress {
        Progress {
            title: "Exporting".into(),
            fraction: 0.4,
            queued: 0,
        }
    }

    #[test]
    fn a_running_export_is_in_one_place() {
        for (screen, ..) in SCREENS {
            let mut b = Bench::new(screen, Page::Export);
            b.progress = Some(progress());
            // On the page, which has a clip, or beside it, and what cancels it there.
            let check = |b: &mut Bench, on_page: bool, what: &str| {
                settle(b);
                let drawn = b.frame(vec![]);
                let place = b.window.place(&b.ctx, &theme(b.screen));
                let shown = drawn.texts.iter().filter(|t| t.text == "Exporting");
                let shown: Vec<_> = shown.collect();
                assert_eq!(shown.len(), 1, "{screen:?} {what}");
                let page = place.map(|place| place.page);
                let own = page.is_some_and(|page| page.contains_rect(shown[0].clip));
                assert_eq!(own, on_page, "{screen:?} {what}");
                let line = shown[0].rect;
                let hit = if on_page {
                    let cancel = drawn.find("Cancel").expect("a button").rect;
                    b.click_any(cancel.center())
                } else {
                    let t = theme(b.screen);
                    let right = line.left() + t.px(320.0 - 2.0 * GAP_L);
                    b.click_any(Pos2::new(right - line.height() / 2.0, line.center().y))
                };
                let expected = if on_page {
                    (Some(Choice::CancelExport), None)
                } else {
                    (None, Some(Clicked::Cancel))
                };
                assert_eq!(hit, expected, "{screen:?} {what}");
            };
            check(&mut b, true, "with a clip");
            b.player.current = None;
            check(&mut b, true, "with a clip that was kept");
            b.window.open(Page::About);
            check(&mut b, false, "on another page");
            b.window.close();
            check(&mut b, false, "with the window closed");
            b.window.open(Page::Export);
            check(&mut b, true, "back on the page");
            let mut b = Bench::new(screen, Page::About);
            b.player.current = None;
            b.progress = Some(progress());
            b.window.open(Page::Export);
            check(&mut b, false, "without a song");
        }
    }

    #[test]
    fn a_clip_outlasts_other_pages_and_a_closed_window() {
        let mut b = Bench::new([1920.0, 1080.0], Page::Export);
        b.settings.layout = layout("blend");
        let shows = |b: &mut Bench, text: &str| {
            settle(b);
            b.frame(vec![]).has(text)
        };
        b.known.marks.end = Some(Duration::from_secs(9));
        click_on(&mut b, "Lanterns 3");
        click_on(&mut b, "Lanterns 5");
        click_on(&mut b, "1:1");
        let kept = |b: &mut Bench| {
            assert!(shows(b, "0:11.5") && shows(b, "0:24.0") && shows(b, "Export 2 clips"));
        };
        kept(&mut b);
        for page in [Page::About, Page::Display] {
            b.window.open(page);
            settle(&mut b);
            b.window.open(Page::Export);
            kept(&mut b);
        }
        // However it closes.
        for action in [Action::CloseWindow, Action::ToggleWindow] {
            steer(&mut b.window, action);
            settle(&mut b);
            steer(&mut b.window, Action::ToggleWindow);
            kept(&mut b);
        }
        assert_eq!(click_on(&mut b, "Export 2 clips"), Some(Choice::Export));
        let request = b.window.take_export().expect("a request");
        assert_eq!(request.end, Duration::from_secs(24));
        steer(&mut b.window, Action::Export);
        // It leaves as it was.
        assert!(b.frame(vec![]).has("0:11.5"));
        settle(&mut b);
        b.window.open(Page::Export);
        assert!(!shows(&mut b, "0:11.5"));
        // The sizes are kept for the next one.
        assert!(shows(&mut b, "Export 2 clips"));
    }

    #[test]
    fn marks_on_a_new_song_are_what_the_page_opens_with() {
        for changed in [false, true] {
            let mut b = Bench::new([1920.0, 1080.0], Page::Export);
            settle(&mut b);
            if changed {
                click_on(&mut b, "Lanterns 5");
            }
            b.window.close();
            settle(&mut b);
            // The next song starts, which clears the marks.
            let new = queued(7, "Second song");
            let at = Duration::from_secs(60);
            b.player = PlayerState::snapshot(new.clone(), at, PlayState::Playing);
            b.known.marks = Marks::default();
            settle(&mut b);
            let (from, to) = (Duration::from_secs(61), Duration::from_secs(73));
            b.known.marks.start = Some(from);
            assert!(!b.window.mark(Grab::Start, from, &new, b.known.marks));
            b.known.marks.end = Some(to);
            assert!(!b.window.mark(Grab::End, to, &new, b.known.marks));
            settle(&mut b);
            steer(&mut b.window, Action::OpenPage(Page::Export));
            settle(&mut b);
            let drawn = b.frame(vec![]);
            assert!(drawn.has("1:01.0") && drawn.has("1:13.0"), "{changed}");
            assert!(!drawn.has("Use the playing song"));
            assert_eq!(click_on(&mut b, "Export 1 clip"), Some(Choice::Export));
            let request = b.window.take_export().expect("a request");
            assert_eq!((request.start, request.end), (from, to));
            assert_eq!(request.song.title, "Second song");
        }
    }

    #[test]
    fn a_mark_is_on_the_page_or_in_a_notification() {
        let mut b = Bench::new([1920.0, 1080.0], Page::Export);
        settle(&mut b);
        let (at, own) = (Duration::from_millis(2_500), b.player.current.clone());
        let own = own.expect("a song");
        let marks = Marks {
            start: Some(at),
            end: None,
        };
        assert!(b.window.mark(Grab::Start, at, &own, marks));
        settle(&mut b);
        assert!(b.frame(vec![]).has("0:02.5"));
        assert!(!b.window.mark(Grab::Start, at, &queued(7, "Other"), marks));
        for page in [Page::About, Page::Home] {
            b.window.open(page);
            assert!(!b.window.mark(Grab::Start, at, &own, marks));
        }
        b.window.open(Page::Export);
        b.window.close();
        assert!(!b.window.mark(Grab::Start, at, &own, marks));
    }

    #[test]
    fn a_song_is_looked_up_for_its_notes_only_while_the_page_shows() {
        let mut b = Bench::new([1920.0, 1080.0], Page::Export);
        b.window.export = ExportPage::default();
        b.settings.layout = layout("handwritten");
        b.known.notes = export::SongNotes::Page(Arc::new(encore::genius::Page {
            id: 1,
            url: None,
            about: vec![vec!["The harbour was drawn from memory.".into()]],
            notes: vec![],
        }));
        settle(&mut b);
        // Notes are for 16:9 alone.
        assert_eq!(b.window.song_to_look_up(), None);
        click_on(&mut b, "16:9");
        let song = b.player.current.as_ref().map(SongInfo::lyrics_key);
        assert!(song.is_some());
        assert_eq!(b.window.song_to_look_up(), song);
        for page in [Page::Home, Page::Display, Page::Shortcuts, Page::About] {
            b.window.open(page);
            assert_eq!(b.window.song_to_look_up(), None, "{page:?}");
        }
        b.window.open(Page::Export);
        assert_eq!(b.window.song_to_look_up(), song);
        b.window.close();
        assert_eq!(b.window.song_to_look_up(), None);
        b.window.open(Page::Export);
        click_on(&mut b, "Genius notes");
        assert_eq!(b.window.song_to_look_up(), None);
    }

    #[test]
    fn export_without_a_song_says_what_to_do() {
        for (screen, ..) in SCREENS {
            let mut b = Bench::new(screen, Page::About);
            b.player.current = None;
            b.window.open(Page::Export);
            settle(&mut b);
            let drawn = b.frame(vec![]);
            assert!(drawn.has("Nothing to export yet"), "{screen:?}");
            assert!(!drawn.has("Style"));
            // It begins as soon as there is one.
            b.player.current = Some(song());
            settle(&mut b);
            assert!(b.frame(vec![]).has("Set to now"), "{screen:?}");
        }
    }

    /// More than any page shows of it.
    fn endless() -> String {
        "Unaligned harbours and tides ".repeat(9).trim().to_owned()
    }

    /// The song `id` of a queue, called `title`.
    fn queued(id: u32, title: &str) -> SongInfo {
        SongInfo {
            id,
            file: format!("{id}.flac"),
            title: title.to_owned(),
            artist: format!("Artist {id}"),
            ..song()
        }
    }

    /// Has `b` play song 10 of a queue with `before` songs before it and `after` after it, whose
    /// ids count on from it on both sides, all called `title`.
    fn play(b: &mut Bench, title: &str, [before, after]: [u32; 2]) {
        b.player.current = Some(queued(10, title));
        b.player.neighbours = Arc::new(Neighbours {
            before: Some((1..=before).map(|i| queued(10 - i, title)).collect()),
            after: (1..=after).map(|i| queued(10 + i, title)).collect(),
            played: vec![],
        });
        settle(b);
    }

    /// Lets the cards of Home come to rest.
    fn settle(b: &mut Bench) {
        for _ in 0..10 {
            b.frame(vec![]);
        }
    }

    /// The cards of Home, from the left to the right: how many places each is from the middle, and
    /// what it covers.
    fn cards(b: &Bench) -> Vec<(i32, Rect)> {
        let t = theme(b.screen);
        let page = b.parts().page;
        let room = page.shrink(t.px(GAP_XL));
        home::cards(&t, room, columns(&t, Page::Home, page))
    }

    #[test]
    fn home_fits_its_area_at_every_size() {
        for (screen, ..) in SCREENS {
            for title in ["Lanterns Over Water", &endless()] {
                let both = [[2, 2], [2, 0], [0, 1], [0, 0]]
                    .into_iter()
                    .flat_map(|beside| [(beside, true), (beside, false)]);
                for (beside, folded) in both {
                    let mut b = Bench::folded(screen, Page::Home, folded);
                    play(&mut b, title, beside);
                    assert_page_fits(&mut b, "Artist 10");
                    // All of it shows at once.
                    let page = b.parts().page;
                    let shown = cards(&b);
                    assert!(shown.iter().all(|(_, card)| page.contains_rect(*card)));
                }
            }
        }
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
                "Show lyrics",
            ] {
                let text = drawn.find(label).expect(label);
                assert!(page.contains_rect(text.rect), "{id} {label}");
            }
            // Down to the last of its switches.
            for (switch, _) in drawn.solid.iter().filter(|(_, clip)| *clip == page) {
                assert!(switch.bottom() <= page.bottom(), "{id} {switch:?}");
            }
        }
    }

    #[test]
    fn display_has_two_columns_in_less_width_than_other_pages() {
        // Of the width, 48 are beside the window, 12 are the gap between the panels and 64 or, in
        // the wider ones, 200 are the sidebar.
        for (width, page, two) in [
            (904.0, Page::Display, true),
            (903.0, Page::Display, false),
            (1120.0, Page::About, true),
            (1119.0, Page::About, false),
        ] {
            let mut b = Bench::new([width, 998.0], page);
            let drawn = b.frame(vec![]);
            let [first, second] = match page {
                Page::Display => ["Layout", "Window theme"],
                _ => ["Window", "Now playing"],
            };
            let left = |text| drawn.find(text).expect(text).rect.left();
            assert_eq!(left(second) > left(first) + 100.0, two, "{width} {page:?}");
        }
    }

    #[test]
    fn display_fits_its_area_at_every_size() {
        for (screen, ..) in SCREENS {
            for folded in [true, false] {
                let mut b = Bench::folded(screen, Page::Display, folded);
                b.settings.fonts = fonts(&["Figtree", "/nonexistent/A Font With a Name So Long That No Chip Can Take It All In-Regular.ttf", "/nonexistent/B.ttf"]);
                assert_page_fits(&mut b, "Mouse cursor");
            }
        }
    }

    /// The place of `text` on the page.
    fn text_at(b: &Bench, drawn: &Drawn, text: &str) -> Rect {
        let page = b.parts().page;
        let shown = drawn.on(page, text);
        shown
            .unwrap_or_else(|| panic!("{} no {text}", b.screen))
            .rect
    }

    #[test]
    fn display_has_two_edges_and_no_boxes() {
        for (screen, ..) in SCREENS {
            let mut b = Bench::new(screen, Page::Display);
            b.settings.fonts = fonts(&["Figtree", "/nonexistent/One.ttf", "/nonexistent/Two.ttf"]);
            for _ in 0..4 {
                b.frame(vec![]);
            }
            let drawn = b.frame(vec![]);
            let (t, page) = (theme(b.screen), b.parts().page);
            let left = |text| text_at(&b, &drawn, text).left();
            let two = columns(&t, Page::Display, page) == 2;
            let first = page.left() + t.px(PAGE_PAD) + t.px(30.0);
            let second = if two {
                first + (page.width() - 2.0 * t.px(PAGE_PAD) + t.px(COLUMN_GAP)) / 2.0
            } else {
                first
            };
            for (edge, texts) in [
                (
                    first,
                    &[
                        "Layout",
                        "Encore Classic",
                        "Show lyrics",
                        "Left",
                        "Display font",
                        "Figtree",
                    ][..],
                ),
                (
                    second,
                    &[
                        "Window theme",
                        "Dark",
                        "Picture",
                        "Album colours",
                        "Moving backdrop",
                        "Artist background",
                        "On the display",
                        "Date and clock",
                        "Skip buttons",
                        "Mouse cursor",
                    ],
                ),
            ] {
                for text in texts {
                    let off = left(text) - edge;
                    assert!(off.abs() < 1.0, "{screen:?} {text} {off}");
                }
            }
            if two {
                let top = |text| text_at(&b, &drawn, text).top();
                assert_eq!(top("Layout"), top("Window theme"), "{screen:?}");
            }
            // Only switches and what is chosen are filled, and the button.
            let button = save_button(&b, &drawn);
            let mut buttons = 0;
            for (rect, clip) in drawn
                .solid
                .iter()
                .filter(|(_, clip)| page.contains_rect(*clip))
            {
                if *rect == button {
                    buttons += 1;
                    continue;
                }
                assert!(
                    rect.height() <= t.px(36.0) + 0.1,
                    "{screen:?} {rect:?} {clip:?}"
                );
                assert!(rect.width() < t.px(170.0), "{screen:?} {rect:?}");
                let right = second + (page.right() - t.px(PAGE_PAD) - second);
                assert!(rect.right() <= right + 0.6, "{screen:?} {rect:?}");
            }
            assert_eq!(buttons, 1, "{screen:?}");
        }
    }

    /// The place of the button that saves the settings: at the foot of the Display page, as wide as
    /// a column, without the room for icons.
    fn save_button(b: &Bench, drawn: &Drawn) -> Rect {
        let text = text_at(b, drawn, "Save as default");
        let around = |(rect, _): &&(Rect, Rect)| rect.contains_rect(text.shrink(1.0));
        let page = b.parts().page;
        let on_page = drawn.solid.iter().filter(|(rect, _)| *rect != page);
        let button = on_page
            .filter(around)
            .min_by(|a, b| a.0.area().total_cmp(&b.0.area()));
        button.expect("a button").0
    }

    #[test]
    fn the_button_that_saves_is_always_in_view_and_covers_nothing() {
        let low = [[1366.0, 768.0], [1280.0, 560.0], [909.0, 600.0]];
        for screen in SCREENS.into_iter().map(|(screen, ..)| screen).chain(low) {
            for id in ["encore-classic", "vibrant"] {
                let mut b = Bench::new(screen, Page::Display);
                b.settings.layout = layout(id);
                settle(&mut b);
                let (t, page) = (theme(b.screen), b.parts().page);
                let inner = page.shrink2(Vec2::new(t.px(PAGE_PAD), 0.0));
                let two = columns(&t, Page::Display, page) == 2;
                let width = if two {
                    (inner.width() - t.px(COLUMN_GAP)) / 2.0
                } else {
                    inner.width()
                };
                let over = Event::PointerMoved(page.center());
                let wheel = Event::MouseWheel {
                    source: egui::MouseWheelSource::Wheel,
                    unit: MouseWheelUnit::Page,
                    delta: Vec2::new(0.0, -10.0),
                    phase: TouchPhase::Move,
                    modifiers: Modifiers::NONE,
                };
                let mut place = None;
                for events in [vec![], vec![over, wheel]] {
                    b.frame(events);
                    settle(&mut b);
                    let drawn = b.frame(vec![]);
                    let button = save_button(&b, &drawn);
                    assert_eq!(*place.get_or_insert(button), button);
                    let off = [
                        button.right() - inner.right(),
                        button.width() - width,
                        button.height() - t.px(MAIN_HEIGHT),
                    ];
                    assert!(off.iter().all(|off| off.abs() < 1.0), "{screen:?} {off:?}");
                    let foot = page.bottom() - button.bottom();
                    let pads = t.px(GAP_XL) - 1.0..t.px(PAGE_PAD) + 1.0;
                    assert!(pads.contains(&foot), "{screen:?} {foot}");
                    let texts = drawn.texts.iter().filter(|t| page.contains_rect(t.clip));
                    for text in texts.filter(|t| t.text != "Save as default") {
                        let seen = text.rect.intersect(text.clip);
                        let over = seen.is_positive() && seen.intersects(button);
                        assert!(!over, "{screen:?} {id} {}", text.text);
                    }
                }
                // The last of what scrolls gets out from under it.
                let drawn = b.frame(vec![]);
                let last = drawn.on(page, "Mouse cursor").expect("the last switch");
                assert!(last.clip.contains_rect(last.rect), "{screen:?} {id}");
            }
        }
    }

    #[test]
    fn only_a_change_can_be_saved_and_only_once() {
        for screen in [[1920.0, 1080.0], [640.0, 480.0]] {
            let mut b = Bench::new(screen, Page::Display);
            let save = |b: &mut Bench| click_on(b, "Save as default");
            assert_eq!(save(&mut b), None);
            // The cursor is not a setting of the file.
            b.settings.apply(Change::Cursor);
            assert_eq!(save(&mut b), None);
            b.settings.apply(Change::Tint);
            assert_eq!(save(&mut b), Some(Choice::SaveDefault));
            assert_eq!(chosen(Choice::SaveDefault), Action::SaveDefault);
            // After a failure it can be tried again.
            let failed = b.settings.save(|_| Err(SaveError::ReadOnly));
            assert!(failed.is_err());
            assert_eq!(save(&mut b), Some(Choice::SaveDefault));
            assert!(b.settings.save(|_| Ok(vec![])).is_ok());
            assert_eq!(save(&mut b), None);
            b.settings.apply(Change::Tint);
            assert_eq!(save(&mut b), Some(Choice::SaveDefault));
            b.settings.apply(Change::Tint);
            assert_eq!(save(&mut b), None);
        }
    }

    #[test]
    fn the_button_that_saves_tells_what_is_for_all_layouts() {
        let tip = "Alignment and artist background are saved for all layouts";
        for change in [None, Some(Change::Tint)] {
            let mut b = Bench::new([1920.0, 1080.0], Page::Display);
            if let Some(change) = change {
                b.settings.apply(change);
            }
            let drawn = b.frame(vec![]);
            assert!(!drawn.has(tip));
            let at = save_button(&b, &drawn).center();
            b.frame(vec![Event::PointerMoved(at)]);
            assert!((0..30).any(|_| b.frame(vec![]).has(tip)), "{change:?}");
        }
    }

    #[test]
    fn about_has_an_edge_for_names_and_one_for_values() {
        for (screen, ..) in SCREENS {
            let mut b = Bench::new(screen, Page::About);
            b.frame(vec![]);
            let drawn = b.frame(vec![]);
            let page = b.parts().page;
            let left = |text| drawn.on(page, text).map(|text| text.rect.left());
            for (title, names, value) in [
                ("Window", ["Size", "Layout"], "On"),
                ("Now playing", ["Following", "Lyrics"], "Playing"),
                ("Setup", ["Source", "Online lyrics"], "Automatic"),
            ] {
                // What is below the page's edge is not drawn.
                let Some(edge) = left(title) else { continue };
                for name in names.into_iter().filter_map(left) {
                    assert!((name - edge).abs() < 1.0, "{screen:?} {title}");
                }
                if let Some(value) = left(value) {
                    let t = theme(b.screen);
                    assert!(
                        (value - edge - t.px(124.0)).abs() < 1.0,
                        "{screen:?} {title}"
                    );
                }
            }
        }
    }

    /// The Shortcuts page with room for words on its keys, for icons alone and the list, and for
    /// the list alone.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Keys {
        Words,
        Icons,
        List,
    }

    /// The Shortcuts page at rest at every size, with the sidebar folded and unfolded.
    fn keyboards() -> impl Iterator<Item = (Bench, Keys)> {
        let forms = [
            [Keys::List; 2],
            [Keys::Icons; 2],
            [Keys::Words; 2],
            [Keys::Words; 2],
            [Keys::Icons; 2],
            [Keys::Words; 2],
        ];
        let screens = SCREENS.into_iter().zip(forms);
        screens.flat_map(|((screen, ..), forms)| {
            let both = [true, false].into_iter().zip(forms);
            both.map(move |(folded, form)| (Bench::folded(screen, Page::Shortcuts, folded), form))
        })
    }

    /// Where the contents of Shortcuts and About show: the page down to the line that says that
    /// there is more below.
    fn above_the_line(b: &Bench) -> Rect {
        let page = b.parts().page;
        page.with_max_y(page.bottom() - theme(b.screen).px(GAP_L))
    }

    /// The faces of the raised keys on the page, each with its name, the texts and the icon on it.
    fn raised_keys<'a>(b: &Bench, drawn: &'a Drawn) -> Vec<(Rect, Vec<&'a Text>, Vec<Rect>)> {
        let area = above_the_line(b);
        let mut keys: Vec<(Rect, Vec<&Text>, Vec<Rect>)> = vec![];
        for (rect, clip) in &drawn.solid {
            let on = |inner: Rect| rect.expand(0.6).contains_rect(inner);
            let texts = drawn.texts.iter().filter(|t| t.clip == area && on(t.rect));
            let texts: Vec<&Text> = texts.collect();
            let marks = drawn.marks.iter().map(|(mark, _)| *mark);
            let marks: Vec<Rect> = marks.filter(|mark| on(*mark)).collect();
            // The foot and the edge of a key are below its face.
            let high = rect.height() > 26.0 * theme(b.screen).scale;
            let pill = Group::ALL
                .iter()
                .any(|g| texts.iter().any(|t| t.text == g.title()));
            let pill = pill && marks.is_empty();
            if *clip == area && high && !pill && !texts.is_empty() {
                keys.retain(|(_, others, _)| others[0].rect != texts[0].rect);
                keys.push((*rect, texts, marks));
            }
        }
        keys
    }

    /// The names of the keys that are lit up in full.
    fn lit(b: &Bench, drawn: &Drawn) -> Vec<String> {
        let accent = theme(b.screen).accent;
        let area = above_the_line(b);
        let boxes = drawn.boxes.iter().zip(&drawn.fills);
        let boxes = boxes.filter(|((_, clip), fill)| *clip == area && **fill == accent);
        let names = boxes.map(|((rect, _), _)| {
            let mut texts = drawn.texts.iter();
            let on = |t: &&Text| rect.contains_rect(t.rect);
            texts.find(on).expect("a name").text.clone()
        });
        let mut names: Vec<String> = names.collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// Puts the pointer at `pos` and returns what shows 0.15 s later.
    fn hover(b: &mut Bench, pos: Pos2) -> Drawn {
        b.frame(vec![Event::PointerMoved(pos)]);
        b.frame(vec![]);
        b.frame(vec![]);
        b.frame(vec![])
    }

    /// The middle of the first text on the page that reads `text`.
    fn on_page(b: &mut Bench, text: &str) -> Pos2 {
        let page = b.parts().page;
        let drawn = b.frame(vec![]);
        let shown = drawn.on(page, text);
        shown.unwrap_or_else(|| panic!("no {text}")).rect.center()
    }

    #[test]
    fn every_shortcut_is_on_a_key_or_in_the_list() {
        for (mut b, form) in keyboards() {
            let screen = b.screen;
            let page = b.parts().page;
            let drawn = b.frame(vec![]);
            let has = |text: &str| drawn.on(page, text).is_some();
            let mut wanted: Vec<&str> = Group::ALL.into_iter().flat_map(shortcuts::names).collect();
            wanted.sort_unstable();
            let keys = raised_keys(&b, &drawn);
            let mut names: Vec<&str> = keys.iter().map(|(_, t, _)| t[0].text.as_str()).collect();
            names.sort_unstable();
            if form == Keys::List {
                assert_eq!(names, [""; 0], "{screen}");
            } else {
                assert_eq!(names, wanted, "{screen}");
            }
            for shortcut in shortcuts::SHORTCUTS {
                let listed = has(shortcut.description);
                assert_eq!(
                    listed && has("Click"),
                    form != Keys::Words,
                    "{screen} {}",
                    shortcut.description
                );
            }
            assert_eq!(has("Colours"), form == Keys::Words, "{screen}");
            assert_eq!(lit(&b, &drawn), [""; 0], "{screen}");
        }
    }

    #[test]
    fn words_and_icons_are_on_their_keys() {
        for (mut b, form) in keyboards() {
            let screen = b.screen;
            let t = theme(screen);
            let drawn = b.frame(vec![]);
            for (face, texts, icons) in raised_keys(&b, &drawn) {
                let name = &texts[0].text;
                // Low keys have no word, and narrow ones of them no icon.
                let low = matches!(name.as_str(), "Esc" | "F11");
                let words = if form == Keys::Words && !low { 2 } else { 1 };
                assert_eq!(texts.len(), words, "{screen} {name}");
                assert!(icons.len() == 1 || (low && icons.is_empty()), "{screen}");
                let inner = face.shrink2(Vec2::new(t.px(2.0), 0.0));
                for text in &texts {
                    assert!(inner.contains_rect(text.rect), "{screen} {name}");
                }
                for icon in icons {
                    assert!(inner.contains_rect(icon), "{screen} {name}");
                    for text in &texts {
                        // Letters take the middle of their line.
                        let ink = text.rect.shrink2(Vec2::new(0.0, 0.28 * text.rect.height()));
                        assert!(!ink.intersects(icon), "{screen} {name} {ink:?} {icon:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_keyboard_is_in_the_middle_of_the_page() {
        for (mut b, form) in keyboards() {
            // The list alone scrolls.
            if form == Keys::List {
                continue;
            }
            let screen = b.screen;
            let t = theme(screen);
            let page = b.parts().page;
            let drawn = b.frame(vec![]);
            let area = above_the_line(&b);
            let boxes = drawn.boxes.iter();
            let boxes = boxes.filter(|(rect, clip)| *clip == area && !rect.contains_rect(area));
            let texts = drawn.texts.iter().filter(|t| t.clip == area);
            let all = boxes.map(|(rect, _)| *rect).chain(texts.map(|t| t.rect));
            let all = all.fold(Rect::NOTHING, Rect::union);
            let off = all.center() - page.center();
            assert!(off.x.abs() <= t.px(1.5), "{screen} {off}");
            assert!(off.y.abs() <= t.px(5.0), "{screen} {off}");
            // All of it shows at once.
            let inner = page.shrink(t.px(GAP_XL) - 1.0);
            assert!(inner.contains_rect(all), "{screen} {form:?} {all:?}");
        }
    }

    #[test]
    fn a_group_lights_its_keys_and_no_others() {
        for (mut b, form) in keyboards() {
            if form == Keys::List {
                continue;
            }
            let screen = b.screen;
            for group in Group::ALL {
                let pill = on_page(&mut b, group.title());
                let wanted = shortcuts::names(group);
                let drawn = hover(&mut b, pill);
                assert_eq!(lit(&b, &drawn), wanted, "{screen} {group:?}");
                let rest = b.frame(vec![]).repaint;
                assert!(rest > Duration::from_secs(60), "{screen} {rest:?}");
                // Without a click it goes out with the pointer.
                let away = Pos2::new(1.0, 1.0);
                let drawn = hover(&mut b, away);
                assert_eq!(lit(&b, &drawn), [""; 0], "{screen}");
                for on in [true, false] {
                    assert_eq!(b.click(pill), None, "{screen}");
                    let drawn = hover(&mut b, away);
                    let wanted = if on { wanted.clone() } else { vec![] };
                    assert_eq!(lit(&b, &drawn), wanted, "{screen} {group:?}");
                }
            }
        }
    }

    #[test]
    fn a_chosen_group_is_let_go_with_the_page() {
        let mut b = Bench::folded([1920.0, 1080.0], Page::Shortcuts, false);
        let away = Pos2::new(1.0, 1.0);
        for close in [false, true] {
            let pill = on_page(&mut b, "Export");
            b.click(pill);
            let drawn = hover(&mut b, away);
            assert_eq!(lit(&b, &drawn), ["E", "[", "]"]);
            if close {
                b.window.close();
            } else {
                b.window.open(Page::About);
            }
            settle(&mut b);
            b.window.open(Page::Shortcuts);
            settle(&mut b);
            let drawn = b.frame(vec![]);
            assert_eq!(lit(&b, &drawn), [""; 0], "{close}");
        }
    }

    #[test]
    fn a_key_under_the_pointer_lights_up_and_the_line_says_what_it_does() {
        for (mut b, form) in keyboards() {
            if form == Keys::List {
                continue;
            }
            let screen = b.screen;
            let rest = "With Shift: U goes back one font, Y opens the Lyrics page";
            for (key, line) in [
                (
                    "U",
                    "U shows the next display font, with Shift it goes back one font",
                ),
                ("T", "T shows or hides the date and clock"),
                ("<", "< goes to the previous song"),
                // Keys without a use.
                ("W", rest),
                ("Caps", rest),
            ] {
                let at = on_page(&mut b, key);
                let drawn = hover(&mut b, at);
                let wanted = if line == rest { vec![] } else { vec![key] };
                assert_eq!(lit(&b, &drawn), wanted, "{screen}");
                let rest = b.frame(vec![]).repaint;
                assert!(rest > Duration::from_secs(60), "{screen} {rest:?}");
                // Below keys without words the list says it.
                assert_eq!(drawn.has(line), form == Keys::Words, "{screen} {key}");
            }
        }
    }

    #[test]
    fn a_pressed_key_lights_up() {
        let mut b = Bench::folded([1920.0, 1080.0], Page::Shortcuts, false);
        let event = |key, pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        for (key, names) in [
            (Key::K, vec!["K"]),
            (Key::Comma, vec!["<"]),
            // One without a use.
            (Key::W, vec![]),
        ] {
            for down in [true, false] {
                let drawn = b.frame(vec![event(key, down)]);
                assert_eq!(drawn.choice, None);
                b.frame(vec![]);
                b.frame(vec![]);
                let drawn = b.frame(vec![]);
                // Pressed, the accent is darker.
                let t = theme(b.screen);
                let dark = drawn.fills.contains(&t.lit_accent(-1.0));
                assert_eq!(dark, down && !names.is_empty(), "{key:?}");
                if dark {
                    let boxes = drawn.boxes.iter().zip(&drawn.fills);
                    let mut faces = boxes.filter(|(_, fill)| **fill == t.lit_accent(-1.0));
                    let face = faces.next().expect("a face").0 .0;
                    let mut texts = drawn.texts.iter();
                    let on = texts.find(|text| face.contains_rect(text.rect));
                    assert_eq!(on.expect("a name").text, names[0]);
                }
            }
        }
    }

    /// A line near the lower edge of the page says that there is more below it, and nothing of the
    /// page is under that.
    #[test]
    fn a_line_says_that_shortcuts_and_about_go_on() {
        for (page, pad) in [(Page::Shortcuts, GAP_XL), (Page::About, PAGE_PAD)] {
            let lines = |b: &Bench, drawn: &Drawn| {
                let panel = b.parts().page;
                let across = panel.x_range().shrink(theme(b.screen).px(pad));
                let end = panel.bottom() - theme(b.screen).px(GAP_L);
                let texts = drawn.texts.iter().filter(|t| panel.contains_rect(t.clip));
                let below = |t: &Text| t.rect.intersect(t.clip).bottom() > end;
                assert!(!texts.into_iter().any(below), "{page:?}");
                let line = Rect::from_x_y_ranges(across, end..=end);
                let rules = drawn.rules.iter();
                let there = rules.filter(|(rect, clip)| *rect == line && clip.contains_rect(line));
                there.count()
            };
            let mut b = Bench::new([640.0, 480.0], page);
            settle(&mut b);
            let drawn = b.frame(vec![]);
            assert_eq!(lines(&b, &drawn), 1, "{page:?}");
            let middle = b.parts().page.center();
            b.scroll(middle, -1.0);
            settle(&mut b);
            let drawn = b.frame(vec![]);
            assert_eq!(lines(&b, &drawn), 1, "{page:?}");
            b.scroll(middle, -1000.0);
            for _ in 0..3 {
                settle(&mut b);
            }
            let drawn = b.frame(vec![]);
            assert_eq!(lines(&b, &drawn), 0, "{page:?}");

            let mut b = Bench::new([1920.0, 1080.0], page);
            settle(&mut b);
            let drawn = b.frame(vec![]);
            assert_eq!(lines(&b, &drawn), 0, "{page:?}");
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
            for page in Page::ALL {
                let mut b = Bench::new(screen, page);
                let folder = std::path::PathBuf::from("/srv/media/clips");
                b.toasts.push(Toast::new("Plain", long));
                b.toasts
                    .push(Toast::new("Saved", long).opens(folder.clone()));
                b.progress = Some(progress());
                if page == Page::Export {
                    // With a clip the page has it.
                    b.player.current = None;
                    b.window.export = ExportPage::default();
                }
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
    fn the_lyrics_are_set_as_far_as_the_layout_has_a_choice() {
        let aligns: Vec<_> = LyricsAlign::ALL.map(|a| a.display_name()).into();
        let flows: Vec<_> = LyricsFlow::ALL.map(|f| f.display_name()).into();
        let writings: Vec<_> = LyricsWriting::ALL.map(|w| w.display_name()).into();
        for layout in Layout::all() {
            let mut b = Bench::new([1920.0, 1080.0], Page::Display);
            b.settings.layout = layout;
            settle(&mut b);
            // Between the heading of the lyrics and that of the next section.
            let options = |b: &mut Bench| -> Vec<(String, Pos2)> {
                let drawn = b.frame(vec![]);
                // Its name is on the sidebar too, further left.
                let from = text_at(b, &drawn, "Show lyrics");
                let to = text_at(b, &drawn, "Display font");
                let there = |t: &&Text| {
                    let y = t.rect.center().y;
                    (from.left() - 1.0..from.left() + 420.0).contains(&t.rect.left())
                        && (from.bottom()..to.top()).contains(&y)
                };
                let shown = drawn.texts.iter().filter(there);
                shown.map(|t| (t.text.clone(), t.rect.center())).collect()
            };
            let mut expected: Vec<&str> = vec![];
            for (has, names) in [
                (layout.aligns_lyrics, &aligns),
                (layout.flows_lyrics, &flows),
                (layout.writes_lyrics, &writings),
            ] {
                if has {
                    expected.extend(names);
                }
            }
            let shown = options(&mut b);
            let names: Vec<&str> = shown.iter().map(|(name, _)| &name[..]).collect();
            assert_eq!(names, expected, "{}", layout.name);

            // The switch is the key, both ways.
            for _ in 0..2 {
                let choice = click_on(&mut b, "Show lyrics").expect("a choice");
                assert_eq!(Some(chosen(choice)), key(Key::Y));
                b.settings.apply(Change::Lyrics);
            }
            // Each option is what a key steps to, and the one that is chosen takes no click.
            for (pressed, names) in [(Key::J, &aligns), (Key::O, &flows), (Key::O, &writings)] {
                if !names.iter().all(|name| expected.contains(name)) {
                    continue;
                }
                let mut keyed = settings(&["Figtree"]);
                keyed.layout = layout;
                for _ in names {
                    let Some(Action::Set(step)) = key(pressed) else {
                        panic!("no key");
                    };
                    keyed.apply(step);
                    let name = if pressed == Key::J {
                        keyed.lyrics_align().display_name()
                    } else if layout.writes_lyrics {
                        keyed.lyrics_writing.display_name()
                    } else {
                        keyed.lyrics_flow.display_name()
                    };
                    let shown = options(&mut b);
                    let (_, at) = shown.iter().find(|(shown, _)| shown == name).expect(name);
                    let Some(Choice::Set(change)) = b.click(*at) else {
                        panic!("{} {name}", layout.name);
                    };
                    assert_eq!(b.settings.apply(change).notice, None);
                    let of = |s: &Settings| (s.lyrics_align(), s.lyrics_flow, s.lyrics_writing);
                    assert_eq!(of(&b.settings), of(&keyed), "{} {name}", layout.name);
                    assert_eq!(b.click(*at), None, "{} {name}", layout.name);
                }
            }
        }
    }

    #[test]
    fn the_columns_of_display_end_level_where_the_lyrics_have_choices() {
        let mut b = Bench::new([1920.0, 1080.0], Page::Display);
        for (id, level) in [("encore-classic", true), ("blend", true)] {
            b.settings.layout = layout(id);
            settle(&mut b);
            let drawn = b.frame(vec![]);
            let end = |text| text_at(&b, &drawn, text).center().y;
            // The last line on the left is the note below a single font.
            let note = drawn.texts.iter().find(|t| t.text.starts_with("List more"));
            let left = note.expect("the note").rect.bottom();
            let right = end("Mouse cursor") + 21.0;
            assert_eq!((left - right).abs() < 3.0, level, "{id} {left} {right}");
        }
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
                    Some("Blend shows the album cover"),
                    Some("Only Encore Classic has them"),
                ],
            ),
            (
                "handwritten",
                [
                    None,
                    Some("Handwritten shows the album cover"),
                    Some("Only Encore Classic has them"),
                ],
            ),
        ] {
            // With the reason on the row, whether the page is low or high.
            for screen in [[1920.0, 1080.0], [1280.0, 720.0], [909.0, 998.0]] {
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
                        let expected = whys.contains(&Some(reason));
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
                    provider: lyrics::samples::nothing(),
                    layout: settings.layout,
                    font: "Figtree",
                    fullscreen: true,
                    art_file: None,
                    art: ArtView::default(),
                    around: &Around::default(),
                    covers: &[],
                    progress: None,
                };
                let playing = Playing {
                    position: Duration::from_secs(5),
                    volume: Some(40),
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
    fn home_shows_the_songs_that_there_is_room_for() {
        for (screen, ..) in SCREENS {
            for beside in [[2, 2], [1, 2], [2, 0], [0, 0]] {
                let mut b = Bench::new(screen, Page::Home);
                play(&mut b, "Lanterns", beside);
                let page = b.parts().page;
                let drawn = b.frame(vec![]);
                let on_page = drawn.texts.iter().filter(|t| page.contains_rect(t.clip));
                let mut shown: Vec<String> = on_page.map(|t| t.text.clone()).collect();
                shown.retain(|text| text != "Lanterns");
                shown.sort();
                let room = cards(&b).len() as u32 / 2;
                assert!(room >= 1, "{screen:?}");
                let ids = 10 - beside[0].min(room)..=10 + beside[1].min(room);
                let mut expected: Vec<_> = ids.map(|id| format!("Artist {id}")).collect();
                expected.sort();
                assert_eq!(shown, expected, "{screen:?} {beside:?}");
                // The current one is in the middle, whatever is beside it.
                let artist = drawn.on(page, "Artist 10");
                let off = artist.expect("artist").rect.center().x - page.center().x;
                assert!(off.abs() <= 1.0, "{screen:?} {off}");
            }
        }
    }

    #[test]
    fn a_click_on_what_shows_of_a_card_plays_its_song() {
        for (screen, ..) in SCREENS {
            let mut b = Bench::new(screen, Page::Home);
            play(&mut b, "Lanterns", [2, 2]);
            b.frame(vec![]);
            let cards = cards(&b);
            let middle = cards.len() / 2;
            for (i, (place, card)) in cards.iter().enumerate() {
                // From its outer edge to the card before it.
                let shows = match i.cmp(&middle) {
                    std::cmp::Ordering::Less => card.with_max_x(cards[i + 1].1.left()),
                    std::cmp::Ordering::Greater => card.with_min_x(cards[i - 1].1.right()),
                    std::cmp::Ordering::Equal => *card,
                };
                let song = Choice::PlaySong(10u32.saturating_add_signed(*place));
                let expected = (*place != 0).then_some(song);
                for across in [0.06, 0.5, 0.94] {
                    for down in [0.1, 0.5, 0.9] {
                        let at = shows.lerp_inside(Vec2::new(across, down));
                        assert_eq!(b.click(at), expected, "{screen:?} {place} {across} {down}");
                    }
                }
            }
            // Beside the cards there is nothing to click.
            let page = b.parts().page;
            assert_eq!(b.click(page.center_top() + Vec2::new(0.0, 6.0)), None);
        }
    }

    #[test]
    fn a_song_that_has_left_the_queue_takes_no_click() {
        let mut b = Bench::new([1920.0, 1080.0], Page::Home);
        let left = cards(&b)[1].1;
        let at = left.left_center() + Vec2::new(20.0, 0.0);
        let mut mpd = Neighbours::default();
        for id in [8, 9, 10] {
            b.player.current = Some(queued(id, "Lanterns"));
            b.player.neighbours = Arc::new(mpd.clone());
            b.played.follow(&b.player);
        }
        settle(&mut b);
        assert!(b.frame(vec![]).has("Artist 9"));
        assert_eq!(b.click(at), None);
        mpd.played = vec![9];
        b.player.neighbours = Arc::new(mpd);
        assert_eq!(b.click(at), Some(Choice::PlaySong(9)));
        assert_eq!(chosen(Choice::PlaySong(9)), Action::PlaySong(9));
    }

    #[test]
    fn the_cards_move_on_and_come_to_rest() {
        let mut b = Bench::new([1920.0, 1080.0], Page::Home);
        b.player.state = PlayState::Paused;
        play(&mut b, "Lanterns", [2, 2]);
        let rest = Duration::from_secs(60);
        assert!(b.frame(vec![]).repaint > rest);
        let page = b.parts().page;
        let middle = |drawn: &Drawn, id: u32| {
            let artist = drawn.on(page, &format!("Artist {id}"));
            artist.map(|text| text.rect.center().x)
        };
        let at = page.center().x;
        // The next song, one that is two further on, and one from elsewhere.
        for (from, to) in [(10, 11), (11, 13), (13, 40)] {
            let ids = |to: u32| [[to - 1, to - 2], [to + 1, to + 2]];
            let songs = |ids: [u32; 2]| ids.map(|id| queued(id, "Lanterns")).to_vec();
            b.player.current = Some(queued(to, "Lanterns"));
            b.player.neighbours = Arc::new(Neighbours {
                before: Some(songs(ids(to)[0])),
                after: songs(ids(to)[1]),
                played: vec![],
            });
            let drawn = b.frame(vec![]);
            // It begins where the cards are.
            assert!((middle(&drawn, from).expect("the song before") - at).abs() < 2.0);
            assert!(drawn.repaint < rest);
            let mut last = f32::MAX;
            // 50 ms each.
            for _ in 0..6 {
                let drawn = b.frame(vec![]);
                assert!(drawn.repaint < rest, "{to}");
                let now = middle(&drawn, to).expect("the new song");
                assert!(now <= last && now >= at - 1.0, "{to} {now} {last} {at}");
                last = now;
            }
            b.frame(vec![]);
            b.frame(vec![]);
            let drawn = b.frame(vec![]);
            assert!(drawn.repaint > rest, "{to} {:?}", drawn.repaint);
            assert!((middle(&drawn, to).expect("the new song") - at).abs() < 1.0);
            assert_eq!(middle(&drawn, from.min(to - 3)), None);
        }
    }

    #[test]
    fn covers_are_wanted_at_the_size_of_their_cards_while_the_window_shows() {
        for (screen, ..) in SCREENS {
            let mut b = Bench::new(screen, Page::Home);
            let t = theme(b.screen);
            // Beside the middle a card has its cover and the room at both sides of that. The size
            // is that of the larger card, so that folding the sidebar loads nothing.
            let sides = [true, false].map(|folded| {
                b.window.folded = Some(folded);
                settle(&mut b);
                let cards = cards(&b);
                let card = cards[cards.len() / 2 + 1].1;
                let side = b.window.cover_side(&b.ctx, &t).expect("a size") as f32;
                (side, card.width() / 0.753 - 2.0 * t.px(GAP_M))
            });
            assert_eq!(sides[0].0, sides[1].0, "{screen:?}");
            let largest = sides[0].1.max(sides[1].1);
            assert!((sides[0].0 - largest).abs() < 2.0, "{screen:?} {sides:?}");
            b.window.close();
            settle(&mut b);
            assert_eq!(b.window.cover_side(&b.ctx, &t), None);
        }
    }

    #[test]
    fn each_card_has_the_cover_of_its_own_song() {
        let mut b = Bench::new([1920.0, 1080.0], Page::Home);
        let ctx = b.ctx.clone();
        let picture = |side| image::DynamicImage::new_rgb8(side, side);
        play(&mut b, "Lanterns", [2, 2]);
        let cover = |id: u32, side| {
            let song = queued(id, "");
            art::cover_beside(&ctx, &song, picture(side), 40)
        };
        // Two covers, a song without one, and one that is no longer there.
        b.covers = vec![cover(11, 8), cover(9, 8), cover(12, 1), cover(40, 8)];
        let ids: Vec<TextureId> = b.covers.iter().map(|c| c.texture.id()).collect();
        let art = |file: &str| art::upload(&ctx, file, art::cover_images(picture(8), None));
        b.art = Some(art("10.flac"));
        let main = |b: &Bench| b.art.as_ref().expect("art").cover.id();
        let drawn = b.frame(vec![]);
        let has = |id: &TextureId| drawn.pictures.contains(id);
        assert_eq!(
            [0, 1, 2, 3].map(|i| has(&ids[i])),
            [true, true, false, false]
        );
        assert!(has(&main(&b)));
        // The art of the song before is not taken for that of this one.
        b.art = Some(art("9.flac"));
        b.covers.clear();
        let drawn = b.frame(vec![]);
        let shown = drawn.pictures.iter().filter(|id| **id == main(&b));
        assert_eq!(shown.count(), 1);
    }

    #[test]
    fn without_a_song_home_says_what_encore_waits_for() {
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
                let mut b = Bench::new(screen, Page::Home);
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
                assert!(!drawn.has("Up next"));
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

    /// The Lyrics page in the window.
    mod lyrics_page {
        use encore::lyrics::search::SearchOutcome;

        use super::*;
        use crate::app::playback::Playback;
        use crate::ui::pages::lyrics::draft::Kind;
        use crate::ui::pages::lyrics::samples::{found, results, sung};

        const LRC: &str = "[00:01.00]Lanterns over water\n[00:02.00]Paper boats are leaving\n\
            [00:03.00]Sing the harbour home\n[00:04.00]Every window burning\n";
        const PASTED: &str = "[Verse 1: Ana]\nLanterns over water\nPaper boats are leaving\n\
            [Chorus: Bo]\nSing the harbour home\nEvery window burning\n";
        const NO_CLIPBOARD_TEXT: &str = "There is no text on the clipboard";

        fn other_song() -> SongInfo {
            SongInfo {
                title: "Slow Harbour".into(),
                ..song()
            }
        }

        /// The page on a song whose lyrics are `text`, which another song has as well.
        fn bench(screen: impl Into<Vec2>, text: &str) -> Bench {
            let mut b = Bench::new(screen, Page::About);
            let store = Store::new();
            if !text.is_empty() {
                for song in [song(), other_song()] {
                    store.cache(&song.lyrics_key(), text);
                }
            }
            for song in [song(), other_song()] {
                store.wait(&song.lyrics_key());
            }
            b.store = Some(store);
            b.steered = true;
            b.window.open(Page::Lyrics);
            settle(&mut b);
            b
        }

        fn wide(text: &str) -> Bench {
            bench([1920.0, 1080.0], text)
        }

        fn text(b: &mut Bench) -> String {
            b.window.lyrics.draft().text().to_owned()
        }

        fn edit(b: &mut Bench, text: &str) {
            b.window.lyrics.draft().edit(text.into());
        }

        fn press_with(key: Key, modifiers: Modifiers) -> Vec<Event> {
            let event = |pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            };
            vec![event(true), event(false)]
        }

        fn press(key: Key) -> Vec<Event> {
            press_with(key, Modifiers::NONE)
        }

        /// The pass of the sync view.
        fn pass(b: &mut Bench) -> encore::lyrics::sync_edit::SyncSession {
            let sync = b.window.lyrics.draft().sync.as_ref();
            sync.expect("a pass").session.clone()
        }

        /// Gives the search field (0) or the editor (1) the keyboard.
        fn focus(b: &mut Bench, field: usize) {
            let id = b.window.lyrics.fields()[field];
            b.ctx.memory_mut(|m| m.request_focus(id));
            b.frame(vec![]);
            b.frame(vec![]);
        }

        fn play_song(b: &mut Bench, song: SongInfo) {
            b.player = PlayerState::snapshot(song, Duration::from_secs(5), PlayState::Playing);
        }

        fn paste(text: &str) -> Vec<Event> {
            vec![Event::Paste(text.into())]
        }

        #[derive(Debug)]
        struct OnDisk(std::path::PathBuf);

        impl egui::DroppedFile for OnDisk {
            fn path(&self) -> &std::path::Path {
                &self.0
            }

            fn bytes(&self) -> Result<Vec<u8>, String> {
                Ok(vec![])
            }
        }

        fn drop_file(b: &mut Bench, path: &std::path::Path) {
            b.time += 0.05;
            let file = std::sync::Arc::new(OnDisk(path.to_owned()));
            b.frame_of(RawInput {
                screen_rect: Some(whole(b.screen)),
                time: Some(b.time),
                dropped_files: vec![file],
                ..Default::default()
            });
            b.frame(vec![]);
        }

        /// A lyrics file `name` with `text` in it.
        fn file(b: &Bench, name: &str, text: &str) -> std::path::PathBuf {
            let path = b.store.as_ref().expect("a store").dir.join(name);
            std::fs::write(&path, text).expect("a file");
            path
        }

        fn singers(b: &Bench, song: &SongInfo) -> Vec<String> {
            let provider = &b.store.as_ref().expect("a store").provider;
            let info = provider.info(&song.lyrics_key()).expect("lyrics");
            let names = info.singers.as_ref().map(|singers| {
                let names = singers.names().into_iter();
                names.map(str::to_owned).collect()
            });
            names.unwrap_or_default()
        }

        #[test]
        fn the_page_fits_its_area_at_every_size() {
            for (screen, ..) in SCREENS {
                for folded in [true, false] {
                    let mut b = bench(screen, &sung());
                    b.window.folded = Some(folded);
                    let draft = b.window.lyrics.draft();
                    let mut many = results();
                    many.candidates[0].title = endless();
                    many.candidates[1].artist = endless();
                    found(draft, many);
                    draft.add_file(&endless(), format!("{}\nTwo", endless()), true);
                    draft.error = Some(endless());
                    settle(&mut b);
                    // Save is there from the first moment and does not scroll away.
                    let page = b.parts().page;
                    let save = |b: &mut Bench| {
                        let drawn = b.frame(vec![]);
                        text_at(b, &drawn, "Save")
                    };
                    let before = save(&mut b);
                    assert!(page.contains_rect(before), "{screen:?}");
                    assert_page_fits(&mut b, "Save");
                    assert_eq!(save(&mut b), before, "{screen:?}");
                }
            }
        }

        #[test]
        fn every_view_is_on_the_layout_grid_at_every_size() {
            for screen in every_screen().step_by(3) {
                for view in ["editor", "performers", "timing", "syncing"] {
                    let mut b = Bench::new(screen, Page::Lyrics);
                    edit(&mut b, LRC);
                    b.window.lyrics.pose(view);
                    for _ in 0..3 {
                        // What egui writes over a widget that is off its grid.
                        assert!(!b.frame(vec![]).has("Unaligned"), "{view} {screen}");
                    }
                }
            }
        }

        #[test]
        fn the_search_line_is_as_wide_as_the_list() {
            for screen in every_screen() {
                let mut b = Bench::new(screen, Page::Lyrics);
                edit(&mut b, LRC);
                settle(&mut b);
                let drawn = b.frame(vec![]);
                let (t, page) = (theme(screen), b.parts().page);
                if page.height() < t.px(200.0) || page.width() < t.px(300.0) {
                    continue;
                }
                // The selected row reaches beyond the column at both sides.
                let filled = |inside: Pos2, height: f32| {
                    let mut boxes = drawn.solid.iter().map(|(rect, _)| *rect);
                    boxes.find(|rect| {
                        rect.contains(inside) && (rect.height() - t.px(height)).abs() < 1.5
                    })
                };
                let of = |text| text_at(&b, &drawn, text);
                let search = filled(of("Search").center(), 38.0).expect("Search");
                let row = filled(of("Copy").center(), 112.0).expect("the row");
                let reach = t.px(GAP_L);
                assert!(
                    (search.right() + reach - row.right()).abs() < 1.5,
                    "{screen}"
                );
                assert_eq!(row.left() + reach, page.left() + t.px(PAGE_PAD), "{screen}");
                let field = filled(Pos2::new(row.left() + 2.0 * reach, search.center().y), 38.0);
                let field = field.expect("the field");
                assert!((field.left() - row.left() - reach).abs() < 1.0, "{screen}");
                let fill = of("Fill");
                assert!(field.right() < fill.left() && fill.right() < search.left());
                assert!(
                    (fill.center().y - search.center().y).abs() < 1.5,
                    "{screen}"
                );
                let columns = columns(&t, Page::Lyrics, page);
                let half = row.right() < page.center().x;
                assert_eq!(half, columns == 2, "{screen}");
            }
        }

        #[test]
        fn the_line_below_the_editor_holds_together() {
            for screen in every_screen() {
                let mut b = Bench::new(screen, Page::Lyrics);
                edit(&mut b, LRC);
                settle(&mut b);
                let drawn = b.frame(vec![]);
                let (t, page) = (theme(screen), b.parts().page);
                // Less than any screen has.
                if page.width() < t.px(380.0) {
                    continue;
                }
                let [insert, add, save] =
                    ["Insert time", "Add LRC file", "Save"].map(|text| text_at(&b, &drawn, text));
                let time = text_at(&b, &drawn, "00:05.00");
                let level = |a: Rect, b: Rect| (a.center().y - b.center().y).abs() < 2.0;
                assert!(level(time, insert) && level(insert, add), "{screen}");
                assert!(time.right() < insert.left() && insert.right() < add.left());
                assert!(add.right() < page.right() - t.px(GAP_L), "{screen}");
                let mut boxes = drawn.solid.iter().map(|(rect, _)| *rect);
                let button = boxes.find(|rect| {
                    rect.contains(save.center()) && (rect.height() - t.px(48.0)).abs() < 1.5
                });
                let button = button.expect("Save");
                let end = page.right() - t.px(PAGE_PAD);
                assert!((button.right() - end).abs() < 1.5, "{screen}");
                if level(add, save) {
                    assert!(add.right() < button.left(), "{screen}");
                } else {
                    assert!(add.bottom() <= button.top(), "{screen}");
                }
            }
        }

        #[test]
        fn a_click_selects_a_row_and_selects_it_again() {
            let mut b = wide(LRC);
            found(b.window.lyrics.draft(), results());
            for _ in 0..2 {
                for (say, begins) in [
                    ("KuGou, synced, 3:25", "[00:06.40]Lanterns"),
                    ("LRCLIB, plain, 3:25", "Lanterns over water"),
                    ("LRCLIB, synced, 4 lines", "[00:01.00]Lanterns"),
                ] {
                    b.frame(vec![]);
                    let drawn = b.frame(vec![]);
                    // The same is above the editor while that shows the row.
                    let at = drawn.find(say).expect(say).rect.center();
                    b.click(at);
                    assert!(text(&mut b).starts_with(begins), "{say}");
                }
            }
            assert!(b.frame(vec![]).has("In use"));
        }

        #[test]
        fn a_search_is_asked_for_and_only_then() {
            for enter in [true, false] {
                let mut b = wide(LRC);
                assert!(b.window.lyrics.asked.is_empty());
                b.config.lyrics_online = true;
                click_on(&mut b, "Fill");
                focus(&mut b, 0);
                b.frame(vec![Event::Text(" live".into())]);
                assert!(b.window.lyrics.asked.is_empty());
                if enter {
                    b.frame(press(Key::Enter));
                } else {
                    click_on(&mut b, "Search");
                }
                let asked = &b.window.lyrics.asked;
                assert_eq!(asked.len(), 1);
                let query = asked[0].query.as_deref();
                assert_eq!(query, Some("Marlow Fern - Lanterns Over Water live"));
                assert!(b.frame(vec![]).has("Searching LRCLIB and KuGou…"));
            }
        }

        #[test]
        fn save_keeps_what_the_editor_shows_and_begins_afresh() {
            let mut b = wide(LRC);
            found(b.window.lyrics.draft(), results());
            edit(&mut b, "Not this");
            let second = b.window.lyrics.draft().rows()[2].id;
            b.window.lyrics.draft().select(second);
            edit(&mut b, "[00:01.00]Mine");
            assert_eq!(click_on(&mut b, "Save"), Some(Choice::Close));
            let key = song().lyrics_key();
            let info = b.store.as_ref().expect("a store").provider.info(&key);
            assert_eq!(&*info.expect("lyrics").text, "[00:01.00]Mine");
            assert!(b.frame(vec![]).has("Lyrics saved"));
            steer(&mut b.window, Action::CloseWindow);
            settle(&mut b);
            b.window.open(Page::Lyrics);
            settle(&mut b);
            let draft = b.window.lyrics.draft();
            assert_eq!(draft.rows().len(), 1);
            assert_eq!(draft.text(), "[00:01.00]Mine");
            assert!(!draft.edited() && draft.query.is_empty());
            assert!(b.frame(vec![]).has("Saved lyrics, synced, 1 line"));
        }

        const DISCARDS: &str = "Saving discards the edits of other versions";

        /// Selects the row `index` of the list.
        fn select(b: &mut Bench, index: usize) {
            let id = b.window.lyrics.draft().rows()[index].id;
            b.window.lyrics.draft().select(id);
        }

        #[test]
        fn the_page_says_that_save_discards_other_edits_and_moves_nothing() {
            for screen in every_screen() {
                let mut b = bench(screen, LRC);
                found(b.window.lyrics.draft(), results());
                // With the second row in the editor after the first had this text.
                let with = |b: &mut Bench, first: &str| {
                    select(b, 0);
                    edit(b, first);
                    settle(b);
                    assert!(!b.frame(vec![]).has(DISCARDS), "{screen}");
                    select(b, 1);
                    settle(b);
                    b.frame(vec![])
                };
                with(&mut b, LRC);
                let before = with(&mut b, LRC);
                assert!(!before.has(DISCARDS), "{screen}");
                let after = with(&mut b, "[00:01.00]Mine");
                let place = |drawn: &Drawn, text: &str| drawn.find(text).map(|t| t.rect);
                for text in [
                    "Search",
                    "Sync",
                    "00:05.00",
                    "Insert time",
                    "Add LRC file",
                    "Save",
                ] {
                    assert_eq!(place(&before, text), place(&after, text), "{screen} {text}");
                }
                // The list comes to rest within a pixel of where it was.
                assert_eq!(before.solid.len(), after.solid.len(), "{screen}");
                for ((old, _), (new, _)) in before.solid.iter().zip(&after.solid) {
                    let moved = (old.min - new.min).abs().max((old.max - new.max).abs());
                    assert!(moved.max_elem() < 1.5, "{screen} {old} {new}");
                }
                let line = after.texts.iter().find(|t| t.text == DISCARDS);
                let line = line.unwrap_or_else(|| panic!("no line at {screen}"));
                let page = b.parts().page;
                assert!(page.contains_rect(line.rect), "{screen}");
                // It ends where Save does, or is cut off in a narrow column.
                let ends = page.x_range().shrink(theme(screen).px(PAGE_PAD));
                let at = line.rect.x_range();
                assert!(at.max < ends.max + 1.5, "{screen}");
                let cut = at.min < ends.min + 1.5;
                assert!(cut || at.max > ends.max - 1.5, "{screen}");
                // An error comes first.
                b.window.lyrics.draft().error = Some("Couldn't save: no room".into());
                let drawn = b.frame(vec![]);
                assert!(drawn.has("Couldn't save: no room") && !drawn.has(DISCARDS));
            }
        }

        #[test]
        fn the_tooltip_of_save_says_what_it_discards() {
            let tip = "Show these lyrics for the song from now on";
            let both = format!("{tip}. {DISCARDS}");
            let mut b = wide(LRC);
            found(b.window.lyrics.draft(), results());
            let tips = |b: &mut Bench| {
                let drawn = b.frame(vec![]);
                let save = text_at(b, &drawn, "Save").center();
                hover(b, Pos2::new(4.0, 4.0));
                b.frame(vec![Event::PointerMoved(save)]);
                let mut said = [false; 2];
                for _ in 0..30 {
                    let drawn = b.frame(vec![]);
                    said = [said[0] || drawn.has(tip), said[1] || drawn.has(&both)];
                }
                said
            };
            // The button has its plain tooltip also while there is nothing to save.
            assert_eq!(tips(&mut b), [true, false]);
            edit(&mut b, "[00:01.00]Mine");
            assert_eq!(tips(&mut b), [true, false]);
            select(&mut b, 1);
            assert_eq!(tips(&mut b), [false, true]);
            // Both of them have edits.
            edit(&mut b, "[00:01.00]Another");
            assert_eq!(tips(&mut b), [false, true]);
            edit(&mut b, "");
            assert_eq!(tips(&mut b), [true, false]);
            assert!(!b.frame(vec![]).has(DISCARDS));
        }

        #[test]
        fn save_closes_the_window_also_with_the_slider_open() {
            let mut b = wide(LRC);
            edit(&mut b, "[00:01.00]Mine");
            // A click beside the panels only closes the slider.
            for pos in [Pos2::new(4.0, 4.0), beside_controls(&b)] {
                b.open_slider();
                assert_eq!(b.click(pos), None);
                assert!(!strip::slider_open(&b.ctx));
            }
            b.open_slider();
            assert_eq!(click_on(&mut b, "Save"), Some(Choice::Close));
            let provider = &b.store.as_ref().expect("a store").provider;
            let info = provider.info(&song().lyrics_key()).expect("lyrics");
            assert_eq!(&*info.text, "[00:01.00]Mine");
        }

        /// A spot beside the controls, below the sidebar.
        fn beside_controls(b: &Bench) -> Pos2 {
            let place = b.parts();
            Pos2::new(place.sidebar.center().x, place.controls.center().y)
        }

        #[test]
        fn a_file_that_comes_after_save_goes_into_the_fresh_draft() {
            let mut b = wide(LRC);
            edit(&mut b, "[00:01.00]Mine");
            let one = file(&b, "one.lrc", "one.lrc");
            // As in the app, the choice closes the window in the frame that makes it.
            let drawn = b.frame(vec![]);
            let pos = text_at(&b, &drawn, "Save").center();
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            b.frame(vec![Event::PointerMoved(pos)]);
            b.frame(vec![button(true)]);
            assert_eq!(b.frame(vec![button(false)]).choice, Some(Choice::Close));
            b.window.close();
            settle(&mut b);
            b.window.lyrics.pick(&one, false);
            settle(&mut b);
            b.window.open(Page::Lyrics);
            settle(&mut b);
            assert!(b.frame(vec![]).has("one.lrc"));
            // The one saved is in use and in the editor, without the draft that it came from.
            let draft = b.window.lyrics.draft();
            let kinds: Vec<Kind> = draft.rows().iter().map(|row| row.kind).collect();
            assert_eq!(kinds, [Kind::Used, Kind::File]);
            assert_eq!(draft.text(), "[00:01.00]Mine");
            assert!(!draft.edited());
        }

        #[test]
        fn a_song_with_the_same_title_is_another_one() {
            let by_other = SongInfo {
                artist: "Ada Quill".into(),
                ..song()
            };
            let in_other_file = SongInfo {
                file: "Other/01.flac".into(),
                ..song()
            };
            for other in [by_other, in_other_file] {
                let mut b = wide(LRC);
                edit(&mut b, "Mine");
                play_song(&mut b, other.clone());
                b.frame(vec![]);
                assert_ne!(text(&mut b), "Mine", "{other:?}");
                assert!(b.window.lyrics.draft().is_for(&other));
                assert!(b.frame(vec![]).has("00:05.00"));
            }
        }

        #[test]
        fn a_failed_save_keeps_everything() {
            let mut b = wide(LRC);
            // A file where the folder for saved lyrics would be.
            file(&b, "manual", "");
            edit(&mut b, "[00:01.00]Mine");
            assert_eq!(click_on(&mut b, "Save"), None);
            let error = b.window.lyrics.draft().error.clone().expect("an error");
            assert!(error.starts_with("Couldn't save: "), "{error}");
            assert!(b.frame(vec![]).texts.iter().any(|t| t.text == error));
            b.window.close();
            settle(&mut b);
            b.window.open(Page::Lyrics);
            settle(&mut b);
            assert_eq!(text(&mut b), "[00:01.00]Mine");
            assert!(b.window.lyrics.draft().edited());
        }

        #[test]
        fn a_draft_outlasts_other_pages_a_closed_window_and_the_song() {
            let mut b = wide(LRC);
            b.window.lyrics.draft().query = "live".into();
            edit(&mut b, "Mine");
            let kept = |b: &mut Bench| {
                settle(b);
                b.window.open(Page::Lyrics);
                settle(b);
                assert_eq!(text(b), "Mine");
                assert_eq!(b.window.lyrics.draft().query, "live");
            };
            b.window.open(Page::Home);
            kept(&mut b);
            for close in [Key::Escape, Key::Tab] {
                b.frame(press(close));
                assert_eq!(b.window.page(), None);
                kept(&mut b);
            }
            let outside = Pos2::new(4.0, 4.0);
            assert_eq!(b.click(outside), Some(Choice::Close));
            b.window.close();
            // What the player knows of the song comes in parts.
            for album in ["", "Another"] {
                play_song(
                    &mut b,
                    SongInfo {
                        album: album.into(),
                        duration: None,
                        ..song()
                    },
                );
                kept(&mut b);
            }
            // The playback ends.
            b.player = PlayerState::default();
            kept(&mut b);
            let drawn = b.frame(vec![]);
            assert!(drawn.has("--:--.--"));
            let [mut arrow, pause] = [Key::ArrowRight, Key::P].map(|key| b.frame(press(key)));
            arrow.commands.extend(pause.commands);
            assert_eq!(arrow.commands, []);
            assert_eq!(click_on(&mut b, "Save"), Some(Choice::Close));
        }

        #[test]
        fn another_song_drops_the_draft_also_while_hidden() {
            for hidden in [true, false] {
                let mut b = wide(LRC);
                edit(&mut b, "Mine");
                if hidden {
                    b.window.close();
                }
                play_song(&mut b, other_song());
                b.frame(vec![]);
                play_song(&mut b, song());
                b.frame(vec![]);
                b.window.open(Page::Lyrics);
                settle(&mut b);
                assert_eq!(text(&mut b), LRC, "{hidden}");
                assert!(!b.window.lyrics.draft().edited());
            }
        }

        #[test]
        fn another_song_keeps_the_timing_view() {
            let mut b = wide(LRC);
            click_on(&mut b, "Timing");
            play_song(&mut b, other_song());
            settle(&mut b);
            let drawn = b.frame(vec![]);
            text_at(&b, &drawn, "Slow Harbour");
            text_at(&b, &drawn, "Stretch to song length");
            click_on(&mut b, "Back");
            assert!(b.frame(vec![]).has("Save"));
        }

        #[test]
        fn a_pass_and_its_preview_count_only_while_the_page_shows() {
            let mut b = wide("One\nTwo\nThree");
            let key = song().lyrics_key();
            click_on(&mut b, "Sync");
            assert!(b.window.is_syncing());
            assert!(b.window.lyrics_preview(&key).is_none());
            b.frame(press(Key::Space));
            let preview = b.window.lyrics_preview(&key).expect("a preview");
            assert_eq!(b.window.lyrics_preview(&other_song().lyrics_key()), None);
            for hide in [
                |w: &mut AppWindow| w.close(),
                |w: &mut AppWindow| w.open(Page::Home),
            ] {
                hide(&mut b.window);
                settle(&mut b);
                assert!(!b.window.is_syncing());
                assert!(b.window.lyrics_preview(&key).is_none());
                // Its keys are those of the app again.
                let drawn = b.frame(press(Key::Space));
                assert_eq!(drawn.actions, [Action::TogglePause]);
                b.window.open(Page::Lyrics);
                settle(&mut b);
                assert!(b.window.is_syncing());
                assert_eq!(b.window.lyrics_preview(&key), Some(preview.clone()));
            }
            // It goes on at the line where it was, with the line before as it was.
            let first = pass(&mut b).doc.lines[0].time;
            assert_eq!(pass(&mut b).next, Some(1));
            assert!(first.is_some());
            b.frame(press(Key::Space));
            let lines = pass(&mut b).doc.lines;
            let times: Vec<_> = lines.iter().map(|line| line.time).collect();
            assert_eq!(times[0], first);
            assert_eq!([times[1].is_some(), times[2].is_some()], [true, false]);
        }

        #[test]
        fn nothing_but_its_own_ends_a_sync_pass() {
            let mut b = wide("One\nTwo\nThree");
            click_on(&mut b, "Sync");
            b.frame(press(Key::Space));
            // Neither a click that misses the window, nor a file, nor other lyrics.
            assert_eq!(b.click(Pos2::new(4.0, 4.0)), None);
            let dropped = file(&b, "a.lrc", "Dropped");
            drop_file(&mut b, &dropped);
            let provider = &b.store.as_ref().expect("a store").provider;
            let saved = provider.save_override(&song().lyrics_key(), "Another");
            saved.expect("saved");
            settle(&mut b);
            assert!(b.window.is_syncing());
            assert_eq!(text(&mut b), "One\nTwo\nThree\n");
            click_on(&mut b, "Apply");
            assert!(!b.window.is_syncing());
            let applied = text(&mut b);
            assert!(applied.contains("One\nTwo\nThree"), "{applied}");
            assert!(applied.contains("[00:0"), "{applied}");
            let rows = b.window.lyrics.draft().rows();
            assert_eq!((rows.len(), rows[1].kind), (2, Kind::File));
            // Escape leaves the editor as it is, and then closes the window.
            click_on(&mut b, "Sync");
            b.frame(press(Key::Backspace));
            assert_eq!(b.frame(press(Key::Escape)).actions, []);
            assert!(!b.window.is_syncing());
            assert_eq!(text(&mut b), applied);
            let drawn = b.frame(press(Key::Escape));
            assert_eq!(drawn.actions, [Action::CloseWindow]);
        }

        #[test]
        fn no_key_acts_twice() {
            let states = ["editor", "timing", "typing", "syncing"];
            for (state, modifiers) in states
                .into_iter()
                .flat_map(|state| [Modifiers::NONE, Modifiers::ALT].map(|m| (state, m)))
            {
                let mut b = wide(LRC);
                b.steered = false;
                for &key in Key::ALL {
                    // Editing goes on in the field, whatever is typed.
                    b.window.lyrics.draft().timing = state == "timing";
                    if state == "syncing" && !b.window.is_syncing() {
                        b.window.lyrics.draft().start_sync();
                    }
                    if state == "typing" {
                        focus(&mut b, 0);
                    }
                    b.frame(vec![]);
                    let drawn = b.frame(press_with(key, modifiers));
                    let acts = drawn.actions.len() + drawn.commands.len();
                    assert!(acts <= 1, "{state} {modifiers:?} {key:?}");
                    let own = matches!(key, Key::ArrowLeft | Key::ArrowRight | Key::P);
                    let own = own
                        && match state {
                            "typing" => modifiers.alt,
                            "syncing" => !modifiers.alt,
                            _ => true,
                        };
                    assert_eq!(drawn.commands.len(), usize::from(own), "{state} {key:?}");
                }
            }
        }

        #[test]
        fn the_page_takes_its_keys_only_while_it_shows() {
            let mut b = wide(LRC);
            let at = |s| Command::SeekTo(Duration::from_secs(s));
            b.position = Some(Duration::from_secs(20));
            assert_eq!(b.frame(press(Key::ArrowRight)).commands, [at(25)]);
            assert_eq!(b.frame(press(Key::P)).commands, [Command::TogglePause]);
            b.window.lyrics.draft().start_sync();
            assert_eq!(b.frame(press(Key::ArrowLeft)).commands, [at(17)]);
            // In the sync view these are still the app's.
            for (key, action) in [
                (Key::F11, Action::Fullscreen),
                (Key::Tab, Action::ToggleWindow),
            ] {
                assert_eq!(b.frame(press(key)).actions, [action]);
            }
            // The window fades out now, and the pass waits.
            let fading = b.frame(press(Key::ArrowLeft));
            assert!(fading.commands.is_empty() && !fading.texts.is_empty());
            assert_eq!(fading.actions, [Action::SeekBack]);
            let shift_y = press_with(Key::Y, Modifiers::SHIFT);
            assert_eq!(
                b.frame(shift_y.clone()).actions,
                [Action::OpenPage(Page::Lyrics)]
            );
            assert!(b.window.is_syncing());
            assert_eq!(b.frame(shift_y).actions, [Action::CloseWindow]);
            b.window.open(Page::Home);
            settle(&mut b);
            let home = b.frame(press(Key::ArrowRight));
            assert_eq!(home.actions, [Action::SeekForward]);
            assert_eq!(home.commands, []);
        }

        #[test]
        fn the_keyboard_is_not_left_to_a_field_that_is_gone() {
            for hide in [
                |w: &mut AppWindow| w.close(),
                |w: &mut AppWindow| w.open(Page::Home),
            ] {
                let mut b = wide(LRC);
                focus(&mut b, 1);
                assert!(b.ctx.text_edit_focused());
                hide(&mut b.window);
                b.frame(vec![]);
                b.frame(vec![Event::Text("x".into())]);
                assert!(!b.ctx.text_edit_focused());
                assert_eq!(text(&mut b), LRC);
            }
        }

        #[test]
        fn escape_leaves_a_text_field_before_it_closes_the_window() {
            for field in [0, 1] {
                let mut b = wide(LRC);
                focus(&mut b, field);
                assert!(b.ctx.text_edit_focused(), "{field}");
                assert_eq!(b.frame(press(Key::Escape)).actions, [], "{field}");
                assert!(!b.ctx.text_edit_focused(), "{field}");
                let actions = b.frame(press(Key::Escape)).actions;
                assert_eq!(actions, [Action::CloseWindow], "{field}");
            }
        }

        #[test]
        fn tab_stays_out_of_the_text_fields_and_fullscreen_works_in_them() {
            for field in [0, 1] {
                let mut b = wide(LRC);
                focus(&mut b, field);
                assert_eq!(b.frame(press(Key::Tab)).actions, [], "{field}");
                b.frame(vec![]);
                let focused = b.ctx.memory(|m| m.focused());
                assert_eq!(focused, Some(b.window.lyrics.fields()[field]));
                assert_eq!(text(&mut b), LRC);
                assert!(b.window.lyrics.draft().query.is_empty());
                let actions = b.frame(press(Key::F11)).actions;
                assert_eq!(actions, [Action::Fullscreen], "{field}");
            }
        }

        #[test]
        fn undo_brings_back_no_other_text() {
            let mut b = wide(LRC);
            found(b.window.lyrics.draft(), results());
            focus(&mut b, 1);
            b.frame(vec![Event::Text("x".into())]);
            for _ in 0..30 {
                b.frame(vec![]);
            }
            let second = b.window.lyrics.draft().rows()[1].id;
            b.window.lyrics.draft().select(second);
            focus(&mut b, 1);
            let before = text(&mut b);
            for _ in 0..3 {
                b.frame(press_with(Key::Z, Modifiers::COMMAND));
            }
            assert_eq!(text(&mut b), before);
        }

        #[test]
        fn insert_time_puts_the_position_at_the_cursor() {
            let mut b = wide("One\nTwo");
            b.position = Some(Duration::from_millis(12_340));
            click_on(&mut b, "Insert time");
            let now = text(&mut b);
            assert!(now.contains("[00:12.34]"), "{now}");
            b.frame(vec![]);
            assert!(b.ctx.text_edit_focused());
            b.window.lyrics.draft().reset();
            assert_eq!(text(&mut b), "One\nTwo\n");
        }

        #[test]
        fn copy_copies_the_text_as_it_is_edited() {
            let mut b = wide(LRC);
            edit(&mut b, "Mine");
            settle(&mut b);
            let drawn = b.frame(vec![]);
            let pos = text_at(&b, &drawn, "Copy").center();
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            b.frame(vec![Event::PointerMoved(pos)]);
            b.frame(vec![button(true)]);
            let copied = b.frame(vec![button(false)]).copied;
            assert_eq!(copied.as_deref(), Some("Mine"));
        }

        #[test]
        fn delete_asks_and_keeps_edits() {
            let mut b = wide("");
            let provider = &b.store.as_ref().expect("a store").provider;
            let saved = provider.save_override(&song().lyrics_key(), LRC);
            saved.expect("saved");
            settle(&mut b);
            click_on(&mut b, "Delete");
            assert!(b.frame(vec![]).has("Delete the saved lyrics?"));
            click_on(&mut b, "Keep");
            assert_eq!(text(&mut b), LRC);
            edit(&mut b, "Mine");
            click_on(&mut b, "Delete");
            click_on(&mut b, "Delete");
            settle(&mut b);
            let drawn = b.frame(vec![]);
            assert!(!drawn.has("In use") && drawn.has("Edited"));
            assert_eq!(text(&mut b), "Mine");
            let provider = &b.store.as_ref().expect("a store").provider;
            assert!(!provider.has_override(&song().lyrics_key()));
        }

        #[test]
        fn a_file_that_comes_while_hidden_waits_in_the_list() {
            let mut b = wide(LRC);
            edit(&mut b, "Mine");
            let [one, two] = ["one.lrc", "two.lrc"].map(|name| file(&b, name, name));
            b.window.close();
            settle(&mut b);
            b.window.lyrics.pick(&one, false);
            // Files that are dropped on another page are not for this one.
            b.window.open(Page::About);
            settle(&mut b);
            drop_file(&mut b, &two);
            b.window.open(Page::Lyrics);
            settle(&mut b);
            assert_eq!(text(&mut b), "Mine");
            let drawn = b.frame(vec![]);
            assert!(drawn.has("one.lrc") && !drawn.has("two.lrc"));
            // While it shows they go to the editor.
            b.window.lyrics.pick(&one, true);
            assert_eq!(text(&mut b), "one.lrc");
            drop_file(&mut b, &two);
            assert_eq!(text(&mut b), "two.lrc");
            let used = b.window.lyrics.draft().rows()[0].text().to_owned();
            assert_eq!(used, "Mine");
            // One that cannot be read says so and changes nothing.
            b.window.lyrics.pick(&one.with_extension("txt"), true);
            assert_eq!(text(&mut b), "two.lrc");
            assert!(b.window.lyrics.draft().error.is_some());
        }

        #[test]
        fn without_a_song_the_page_says_what_to_do() {
            for (screen, ..) in SCREENS {
                let mut b = Bench::new(screen, Page::About);
                b.player = PlayerState::default();
                b.window = AppWindow::default();
                b.window.open(Page::Lyrics);
                settle(&mut b);
                assert_page_fits(
                    &mut b,
                    "Play a song, then find, write and time its lyrics here.",
                );
                let drawn = b.frame(press(Key::ArrowRight));
                assert!(drawn.commands.is_empty() && !drawn.has("Save"));
                play_song(&mut b, song());
                settle(&mut b);
                assert!(b.frame(vec![]).has("Save"), "{screen:?}");
            }
        }

        #[test]
        fn what_a_search_came_to_ends_the_list() {
            let mut b = wide(LRC);
            b.config.lyrics_online = true;
            let says = |b: &mut Bench, text: &str| {
                b.frame(vec![]);
                assert!(b.frame(vec![]).has(text), "{text}");
            };
            says(
                &mut b,
                "Search LRCLIB and KuGou for other lyrics, or add an LRC file.",
            );
            b.window.lyrics.pose("searching");
            says(&mut b, "Searching LRCLIB and KuGou…");
            b.window.lyrics.pose("nothing");
            says(
                &mut b,
                "No lyrics found. Try another spelling, or add an LRC file.",
            );
            let instrumental = SearchOutcome {
                instrumental: true,
                ..SearchOutcome::default()
            };
            found(b.window.lyrics.draft(), instrumental);
            says(&mut b, "LRCLIB lists this song as an instrumental.");
            b.config.lyrics_online = false;
            says(&mut b, "Online lyrics are off. Add an LRC file instead.");
        }

        #[test]
        fn seeks_of_the_page_and_of_the_app_are_one() {
            let s = Duration::from_secs;
            let now = std::time::Instant::now();
            let paused = |at| PlayerState::snapshot(song(), at, PlayState::Paused);
            let mut playback = Playback::default();
            let mut b = wide(LRC);
            // The app has a seek on its way.
            let mut state = paused(s(10));
            playback.record(Command::SeekTo(s(20)), &state, now);
            let mut frame = |state: &PlayerState, playback: &mut Playback, events| {
                b.position = Some(playback.position(state, now));
                let drawn = b.frame(events);
                for command in &drawn.commands {
                    playback.record(*command, state, now);
                }
                drawn
            };
            assert!(frame(&state, &mut playback, vec![]).has("00:20.00"));
            // Steps of the page go on from there, and each from the one before.
            for to in [25, 30, 35] {
                let drawn = frame(&state, &mut playback, press(Key::ArrowRight));
                assert_eq!(drawn.commands, [Command::SeekTo(s(to))]);
            }
            assert!(frame(&state, &mut playback, vec![]).has("00:35.00"));
            // So does one of the app in between.
            playback.record(Command::SeekTo(s(70)), &state, now);
            let drawn = frame(&state, &mut playback, press(Key::ArrowLeft));
            assert_eq!(drawn.commands, [Command::SeekTo(s(65))]);
            // Two in one frame are two steps.
            let twice = [press(Key::ArrowLeft), press(Key::ArrowLeft)].concat();
            let drawn = frame(&state, &mut playback, twice);
            let steps = [60, 55].map(|to| Command::SeekTo(s(to)));
            assert_eq!(drawn.commands, steps);
            // Once the player has caught up, the page shows where the player is.
            for at in [55, 56, 40] {
                state = paused(s(at));
                let drawn = frame(&state, &mut playback, vec![]);
                assert!(drawn.has(&format!("00:{at}.00")), "{at}");
            }
        }

        /// The page with the performers of its row open.
        fn asking() -> Bench {
            let mut b = wide(LRC);
            click_on(&mut b, "Performers");
            b
        }

        /// Clicks on `label`, which asks for the clipboard's text.
        fn ask(b: &mut Bench, label: &str) {
            click_on(b, label);
            let now = b.time;
            let wait = b.window.lyrics.draft().paste_wait(now);
            assert!(wait.is_some(), "{label}");
        }

        #[test]
        fn the_answer_is_saved_and_other_pastes_reach_the_text_fields() {
            let mut b = asking();
            // Before any request.
            focus(&mut b, 0);
            b.frame(paste("one "));
            assert_eq!(b.window.lyrics.draft().query, "one ");
            focus(&mut b, 1);
            b.frame(paste("two "));
            assert!(text(&mut b).contains("two "));
            assert!(singers(&b, &song()).is_empty());
            // The answer is saved and reaches neither field, even one that has the keyboard.
            let before = text(&mut b);
            ask(&mut b, "Paste");
            focus(&mut b, 1);
            b.window.lyrics.draft().error = Some("An earlier error".into());
            b.frame(paste(PASTED));
            assert_eq!(text(&mut b), before);
            assert_eq!(singers(&b, &song()), ["Ana", "Bo"]);
            assert!(b.window.lyrics.draft().error.is_none());
            settle(&mut b);
            let drawn = b.frame(vec![]);
            for text in [
                "Performers saved",
                "2 sections: Ana, Bo",
                "Performers: Ana, Bo",
            ] {
                assert!(drawn.has(text), "{text}");
            }
            // After it, and after a request that nothing answered, pastes are the fields' again.
            b.frame(paste("three "));
            assert!(text(&mut b).contains("three "));
            ask(&mut b, "Paste again");
            focus(&mut b, 1);
            b.time += 2.0;
            b.frame(paste("four "));
            assert!(text(&mut b).contains("four "));
            assert_eq!(singers(&b, &song()), ["Ana", "Bo"]);
        }

        #[test]
        fn an_unanswered_request_wakes_the_page_for_its_error() {
            let mut b = asking();
            for _ in 0..30 {
                b.frame(vec![]);
            }
            ask(&mut b, "Paste");
            for _ in 0..12 {
                b.frame(vec![]);
            }
            let idle = b.frame(vec![]);
            assert!(!idle.has(NO_CLIPBOARD_TEXT));
            let wait = idle.repaint.as_secs_f64();
            assert!((0.5..=2.0).contains(&wait), "{wait}");
            b.time += wait;
            assert!(b.frame(vec![]).has(NO_CLIPBOARD_TEXT));
        }

        #[test]
        fn leaving_drops_the_request_without_an_error() {
            for hide in [
                |w: &mut AppWindow| w.close(),
                |w: &mut AppWindow| w.open(Page::Home),
            ] {
                let mut b = asking();
                ask(&mut b, "Paste");
                hide(&mut b.window);
                b.frame(vec![]);
                b.window.open(Page::Lyrics);
                b.frame(paste(PASTED));
                b.time += 5.0;
                assert!(!b.frame(vec![]).has(NO_CLIPBOARD_TEXT));
                assert!(b.window.lyrics.draft().error.is_none());
                assert!(singers(&b, &song()).is_empty());
            }
        }

        #[test]
        fn a_refused_text_keeps_the_saved_performers() {
            let mut b = asking();
            ask(&mut b, "Paste");
            b.frame(paste(PASTED));
            ask(&mut b, "Paste again");
            let drawn = b.frame(paste("Lanterns over water"));
            let error = "No headings like [Verse 1: Name] in the pasted text";
            assert!(drawn.has(error));
            assert_eq!(singers(&b, &song()), ["Ana", "Bo"]);
            // Removing them leaves the lyrics, and the row offers to paste.
            click_on(&mut b, "Remove");
            assert!(singers(&b, &song()).is_empty());
            settle(&mut b);
            let drawn = b.frame(vec![]);
            for text in ["Performers removed", "Signed by the song's artist", "Paste"] {
                assert!(drawn.has(text), "{text}");
            }
            assert!(!drawn.has(error) && !drawn.has("Remove"));
            assert_eq!(text(&mut b), LRC);
        }

        #[test]
        fn an_answer_is_never_saved_for_another_song() {
            let mut b = asking();
            ask(&mut b, "Paste");
            play_song(&mut b, other_song());
            b.frame(paste(PASTED));
            for song in [song(), other_song()] {
                assert!(singers(&b, &song).is_empty());
            }
            b.time += 3.0;
            assert!(!b.frame(vec![]).has(NO_CLIPBOARD_TEXT));
        }

        #[test]
        fn an_answer_is_saved_in_every_view() {
            for sync in [false, true] {
                let mut b = asking();
                ask(&mut b, "Paste");
                if sync {
                    b.window.lyrics.draft().start_sync();
                } else {
                    b.window.lyrics.draft().timing = true;
                }
                b.frame(paste(PASTED));
                assert_eq!(singers(&b, &song()), ["Ana", "Bo"]);
                assert_eq!(b.window.is_syncing(), sync);
            }
        }

        #[test]
        fn a_screen_twice_as_large_has_everything_twice_as_large() {
            for view in ["editor", "timing", "syncing"] {
                let texts = |screen: [f32; 2]| {
                    let mut b = bench(screen, LRC);
                    b.window.lyrics.pose(view);
                    settle(&mut b);
                    b.frame(vec![]).texts
                };
                let small = texts([1920.0, 1080.0]);
                let large = texts([3840.0, 2160.0]);
                assert_eq!(small.len(), large.len(), "{view}");
                for (a, b) in small.iter().zip(&large) {
                    // Laid out off the screen first, only for its size.
                    if a.rect.left() < 0.0 {
                        continue;
                    }
                    // Whole pixels and the hinting of the font leave small differences.
                    let off = b.rect.center() - 2.0 * a.rect.center().to_vec2();
                    let text = &a.text;
                    assert!(off.to_vec2().length() < 6.0, "{view} {text} {off:?}");
                }
            }
        }

        #[test]
        fn a_step_of_the_timing_shows_beside_the_way_back() {
            for (screen, ..) in SCREENS {
                let mut b = bench(screen, LRC);
                b.window.lyrics.pose("timing");
                settle(&mut b);
                let offset = |b: &Bench| {
                    let provider = &b.store.as_ref().expect("a store").provider;
                    provider.adjustments(&song().lyrics_key()).offset_ms
                };
                assert!(!b.frame(vec![]).has("Reset"), "{screen:?}");
                click_on(&mut b, "+0.5 s");
                click_on(&mut b, "−0.1 s");
                assert_eq!(offset(&b), 400, "{screen:?}");
                let drawn = b.frame(vec![]);
                let of = |text| text_at(&b, &drawn, text);
                let (reset, value) = (of("Reset"), of("+0.4 s"));
                assert!((reset.center().y - value.center().y).abs() < 1.5);
                assert!(reset.right() < value.left(), "{screen:?}");
                // The value ends where the steps do.
                let mut steps = drawn.solid.iter().map(|(rect, _)| *rect);
                let last = steps
                    .find(|rect| rect.contains(of("+0.5 s").center()) && rect.height() < 100.0);
                let last = last.expect("a step");
                assert!((last.right() - value.right()).abs() < 1.5, "{screen:?}");
                click_on(&mut b, "Reset");
                assert_eq!(offset(&b), 0, "{screen:?}");
            }
        }

        #[test]
        fn the_lyrics_run_along_with_the_song() {
            let mut b = wide(&sung());
            click_on(&mut b, "Timing");
            let sung_at = |b: &mut Bench, at: u64| {
                b.position = Some(Duration::from_millis(at));
                settle(b);
                let drawn = b.frame(vec![]);
                let page = b.parts().page;
                let times = drawn.texts.iter().filter(|t| {
                    t.text.len() == 8 && t.text.contains(':') && page.contains_rect(t.clip)
                });
                let times: Vec<(String, f32)> =
                    times.map(|t| (t.text.clone(), t.rect.center().y)).collect();
                times
            };
            let at = |times: &[(String, f32)], time: &str| {
                times.iter().find(|(text, _)| text == time).map(|(_, y)| *y)
            };
            let early = sung_at(&mut b, 6_500);
            assert_eq!(early[0].0, "00:06.40");
            // In the middle once there are enough lines before it, wherever the song is.
            let (one, two) = (sung_at(&mut b, 60_000), sung_at(&mut b, 100_000));
            let (one, two) = (at(&one, "00:59.96"), at(&two, "01:37.04"));
            assert!((one.expect("a line") - two.expect("a line")).abs() < 1.0);
            assert!(at(&sung_at(&mut b, 100_000), "00:06.40").is_none());
            // Nothing runs without the song.
            play_song(&mut b, song());
            b.player.current = None;
            assert!(sung_at(&mut b, 100_000).is_empty());
            assert!(b.frame(vec![]).has("The song isn't playing"));
        }

        #[test]
        fn the_timing_view_says_why_lyrics_cannot_be_stretched() {
            let hint = "For a sped-up or slowed version of the song";
            let why = "The lyrics have no [length:] tag";
            for tagged in [true, false] {
                let tag = if tagged { "[length:3:20]\n" } else { "" };
                let mut b = wide(&format!("{tag}{LRC}"));
                click_on(&mut b, "Timing");
                let drawn = b.frame(vec![]);
                assert_eq!((drawn.has(hint), drawn.has(why)), (tagged, !tagged));
                // The whole row is the switch, but only when there is something to stretch.
                click_on(&mut b, "Stretch to song length");
                let provider = &b.store.as_ref().expect("a store").provider;
                let adjustments = provider.adjustments(&song().lyrics_key());
                assert_eq!(adjustments.stretch, tagged);
            }
        }

        #[test]
        fn the_sync_view_fits_with_three_lines_at_every_size() {
            for (screen, ..) in SCREENS {
                for folded in [true, false] {
                    let mut b = bench(screen, &sung());
                    b.window.folded = Some(folded);
                    b.window.lyrics.pose("syncing");
                    settle(&mut b);
                    let drawn = b.frame(vec![]);
                    let (t, page) = (theme(b.screen), b.parts().page);
                    let of = |text| text_at(&b, &drawn, text);
                    let column = page.shrink(t.px(GAP_XL)).expand(0.6);
                    for text in drawn.texts.iter().filter(|t| page.contains_rect(t.clip)) {
                        let across = text.rect.x_range();
                        assert!(column.x_range().contains(across.min), "{:?}", text.text);
                        assert!(column.x_range().contains(across.max), "{:?}", text.text);
                    }
                    let [stamp, apply] = ["Stamp", "Apply"].map(of);
                    for text in ["Back", "Gap", "Clear", "Cancel", "9 of 50 lines timed"] {
                        assert!(column.contains_rect(of(text)), "{screen:?} {text}");
                    }
                    assert!(column.contains_rect(stamp) && column.contains_rect(apply));
                    let said = of("41 lines without a time will not show");
                    // A time in each line of the list.
                    let time = |t: &&Text| {
                        t.text.len() == 8 && (t.text.contains(":--.--") || t.text.contains(':'))
                    };
                    let lines = drawn.texts.iter().filter(time).filter(|t| {
                        page.contains_rect(t.clip) && t.clip != page && t.clip.contains_rect(t.rect)
                    });
                    let lines: Vec<&Text> = lines.collect();
                    assert!(lines.len() >= 3, "{screen:?} {folded} {}", lines.len());
                    let one = columns(&t, Page::Lyrics, page) == 1;
                    for line in lines {
                        assert!(line.clip.bottom() <= said.top() + 1.0, "{screen:?}");
                        assert!(said.bottom() <= apply.top(), "{screen:?}");
                        // Below what stamps them, or beside it.
                        let apart = if one {
                            line.clip.top() > stamp.bottom()
                        } else {
                            line.clip.left() > of("Back").right()
                        };
                        assert!(apart, "{screen:?} {folded}");
                    }
                    let low = page.height() < t.px(420.0);
                    assert_eq!(drawn.on(page, "Bksp").is_some(), !low, "{screen:?}");
                }
            }
        }

        #[test]
        fn the_keys_of_the_sync_view_go_on_a_low_page() {
            for (height, shown) in [(495.0, false), (497.0, true)] {
                for width in [900.0, 1280.0] {
                    let mut b = bench([width, 48.0 + height], &sung());
                    b.window.lyrics.pose("syncing");
                    settle(&mut b);
                    let page = b.parts().page;
                    assert_eq!(page.height() >= 420.0, shown, "{page:?}");
                    let drawn = b.frame(vec![]);
                    for cap in ["Space", "Bksp", "J", "G", "P", "Esc"] {
                        let there = drawn.on(page, cap);
                        assert_eq!(there.is_some(), shown, "{width} {height} {cap}");
                        let lines = |t: &&Text| t.text == "--:--.--";
                        let list = drawn.texts.iter().find(lines).expect("a line").clip;
                        if let Some(cap) = there {
                            assert!(!list.intersects(cap.rect), "{width} {height}");
                            assert!(page.contains_rect(cap.rect), "{width} {height}");
                        }
                        assert!(list.height() >= 102.0, "{width} {height} {list:?}");
                    }
                }
            }
        }

        #[test]
        fn the_timing_view_fits_at_every_size() {
            for (screen, ..) in SCREENS {
                for folded in [true, false] {
                    let mut b = bench(screen, &sung());
                    b.window.folded = Some(folded);
                    b.settings.lyrics_enabled = false;
                    b.window.lyrics.pose("timing");
                    let provider = &b.store.as_ref().expect("a store").provider;
                    let adjustments = encore::lyrics::Adjustments {
                        offset_ms: -59_900,
                        stretch: false,
                    };
                    let key = song().lyrics_key();
                    provider.set_adjustments(&key, adjustments).expect("saved");
                    settle(&mut b);
                    let page = b.parts().page;
                    let back = |b: &mut Bench| {
                        let drawn = b.frame(vec![]);
                        text_at(b, &drawn, "Back")
                    };
                    let before = back(&mut b);
                    assert!(page.contains_rect(before), "{screen:?}");
                    assert_page_fits(&mut b, "Back");
                    assert_eq!(back(&mut b), before, "{screen:?}");
                }
            }
        }

        #[test]
        fn sync_and_timing_have_the_frame_of_the_editor() {
            for screen in [[1280.0, 720.0], [1920.0, 1080.0], [3840.0, 2160.0]] {
                let mut b = bench(screen, &sung());
                let t = theme(b.screen);
                let page = b.parts().page;
                let frame = |b: &mut Bench, view: &str, main: &str| {
                    b.window.lyrics.draft().timing = view == "timing";
                    if view == "syncing" {
                        b.window.lyrics.draft().start_sync();
                    }
                    settle(b);
                    let drawn = b.frame(vec![]);
                    let right = page.center().x - t.px(60.0);
                    let mut name = drawn.texts.iter().filter(|t| {
                        page.contains_rect(t.clip)
                            && t.rect.left() > right
                            && t.text == song().title
                    });
                    let name = name.next().expect("the name").rect;
                    // The area for the lyrics, and the main button.
                    let mut boxes = drawn.solid.iter().map(|(rect, _)| *rect);
                    let well = boxes.clone().find(|rect| {
                        page.contains_rect(*rect) && *rect != page && rect.height() > t.px(200.0)
                    });
                    let main = text_at(b, &drawn, main);
                    let button = boxes.find(|rect| {
                        rect.contains(main.center()) && (rect.height() - t.px(48.0)).abs() < 1.5
                    });
                    (name, well.expect("the lyrics"), button.expect("a button"))
                };
                // An edit, so that there is something to save.
                edit(&mut b, &format!("{}One more", sung()));
                let editor = frame(&mut b, "editor", "Save");
                assert_eq!(frame(&mut b, "timing", "Back"), editor, "{screen:?}");
                assert_eq!(frame(&mut b, "syncing", "Apply"), editor, "{screen:?}");
            }
        }

        #[test]
        fn only_the_next_line_is_filled() {
            let mut b = wide(&sung());
            b.window.lyrics.pose("syncing");
            b.position = Some(Duration::from_secs(36));
            settle(&mut b);
            let drawn = b.frame(vec![]);
            // The line that is sung was stamped at 35.24, and the next one has no time.
            let list = drawn.texts.iter().find(|t| t.text == "00:35.24");
            let (list, sung) = {
                let line = list.expect("the line that is sung");
                (line.clip, line.rect.center().y)
            };
            let t = theme(b.screen);
            let rows = drawn.solid.iter().map(|(rect, _)| *rect);
            let rows = rows.filter(|rect| {
                list.contains_rect(*rect) && *rect != list && rect.width() > t.px(300.0)
            });
            let rows: Vec<Rect> = rows.collect();
            assert_eq!(rows.len(), 1, "{rows:?}");
            assert!((rows[0].height() - t.px(34.0)).abs() < 0.6);
            assert!(!rows[0].y_range().contains(sung));
            let next = pass(&mut b).next.expect("a next line");
            let words = pass(&mut b).doc.lines[next].text.clone();
            let inside = drawn.texts.iter().filter(|t| rows[0].contains_rect(t.rect));
            assert!(inside.into_iter().any(|t| t.text == words));
            // Nothing stands at its side.
            let bars = drawn
                .solid
                .iter()
                .filter(|(rect, _)| list.contains_rect(*rect) && rect.width() < t.px(8.0));
            assert_eq!(bars.count(), 0);
        }

        #[test]
        fn the_buttons_of_the_sync_view_do_what_its_keys_do() {
            for play in [PlayState::Playing, PlayState::Paused] {
                let [mut clicked, mut pressed] = [(); 2].map(|()| {
                    let mut b = wide("One\nTwo\n\nThree\nFour");
                    b.player.state = play;
                    click_on(&mut b, "Sync");
                    b
                });
                for (i, (button, key)) in [
                    ("Stamp", Key::Space),
                    ("Stamp", Key::Space),
                    ("Gap", Key::G),
                    ("Back", Key::Backspace),
                    ("Stamp", Key::Enter),
                    ("Stamp", Key::Space),
                    ("Stamp", Key::Space),
                    // There is no line left to stamp.
                    ("Stamp", Key::Space),
                    ("Back", Key::Backspace),
                ]
                .into_iter()
                .enumerate()
                {
                    let at = Some(Duration::from_millis(5_000 + 1_370 * i as u64));
                    (clicked.position, pressed.position) = (at, at);
                    let before = pass(&mut clicked);
                    assert_eq!(click_on(&mut clicked, button), None);
                    pressed.frame(press(key));
                    let after = pass(&mut clicked);
                    assert_eq!(after, pass(&mut pressed), "{play:?} {i} {button}");
                    assert_eq!(after == before, i == 7, "{play:?} {i} {button}");
                }
                // A tap counts from when it was meant while the song plays.
                let first = pass(&mut clicked).doc.lines[0].time;
                let tap = if play == PlayState::Playing {
                    4_880
                } else {
                    5_000
                };
                assert_eq!(first, Some(Duration::from_millis(tap)));
            }
        }

        #[test]
        fn a_tap_with_the_mouse_counts_from_when_it_goes_down() {
            for button in ["Stamp", "Gap"] {
                let mut b = wide("One\nTwo\nThree");
                b.player.state = PlayState::Paused;
                click_on(&mut b, "Sync");
                let drawn = b.frame(vec![]);
                let pos = text_at(&b, &drawn, button).center();
                b.frame(vec![Event::PointerMoved(pos)]);
                for (at, pressed) in [(5, true), (6, false), (7, false)] {
                    b.position = Some(Duration::from_secs(at));
                    b.frame(vec![Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    }]);
                }
                let pass = pass(&mut b);
                let time = pass.doc.lines[0].time;
                assert_eq!(time, Some(Duration::from_secs(5)), "{button}");
                assert_eq!(pass.doc.stamped(), 1, "{button}");
            }
        }

        #[test]
        fn the_button_of_a_line_sets_the_time_that_is_shown() {
            let mut b = wide("One\nTwo\nThree");
            click_on(&mut b, "Sync");
            b.position = Some(Duration::from_secs(9));
            settle(&mut b);
            let drawn = b.frame(vec![]);
            let line = text_at(&b, &drawn, "One");
            // At the end of the next line, which keeps being the next.
            let t = theme(b.screen);
            let end = b.parts().page.right() - t.px(PAGE_PAD) - t.px(3.0);
            b.click(Pos2::new(end, line.center().y));
            let pass = pass(&mut b);
            assert_eq!(pass.doc.lines[0].time, Some(Duration::from_secs(9)));
            assert_eq!(pass.next, Some(0));
        }

        #[test]
        fn cancel_drops_the_pass_and_keeps_the_text() {
            let mut b = wide("One\nTwo\nThree");
            edit(&mut b, "One\nTwo\nThree\nFour");
            click_on(&mut b, "Sync");
            click_on(&mut b, "Stamp");
            assert_eq!(pass(&mut b).doc.stamped(), 1);
            click_on(&mut b, "Cancel");
            assert!(!b.window.is_syncing());
            assert_eq!(text(&mut b), "One\nTwo\nThree\nFour");
            assert!(b.window.lyrics.draft().edited());
            assert!(b.window.lyrics_preview(&song().lyrics_key()).is_none());
            // The next pass begins with the first line again.
            click_on(&mut b, "Sync");
            assert_eq!(
                (pass(&mut b).next, pass(&mut b).doc.stamped()),
                (Some(0), 0)
            );
        }
    }
}
