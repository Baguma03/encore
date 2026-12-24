pub mod keys;
pub mod playback;

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::Vec2;
use encore::genius::Genius;
use encore::lyrics::{Lyrics, LyricsConfig, LyricsProvider, LyricsState, SongKey};

use crate::art::ArtLoader;
use crate::config::{Config, LyricsAlign, LyricsFlow, LyricsWriting};
use crate::export::{self, Aspect, ExportJob, ExportRequest, ExportStatus, Quality};
use crate::layout::Layout;
use crate::player::{Command, PlayState, Player, PlayerState, SongInfo};
use crate::ui::export_panel::{ExportPanel, LiveLook, Marks, PanelResult, SongNotes};
use crate::ui::fonts::{self, DisplayFonts, TextLook};
use crate::ui::handwritten::is_wide;
use crate::ui::kit::Material;
use crate::ui::lyrics_panel::{self, LyricsPanel};
use crate::ui::pages;
use crate::ui::panel_theme::{is_light, PanelTheme, ThemeSwitch};
use crate::ui::toasts::{self, Clicked, Progress, Toast, Toasts};
use crate::ui::window::{AppWindow, Choice, MenuButton, Playing};
use crate::ui::{self, seek_target, ArtView, ColourSource, SongLyrics, View, SEEK_STEP};
use keys::{Action, Keys, Open};
use playback::Playback;

const PLAYING_FRAME: Duration = Duration::from_millis(33);
const IDLE_TICK: Duration = Duration::from_secs(1);

const MARK_TOAST: Duration = Duration::from_secs(2);
const SAVED_TOAST: Duration = Duration::from_secs(8);
const FAILED_TOAST: Duration = Duration::from_secs(10);
const CANCELLED_TOAST: Duration = Duration::from_secs(3);
const NOTICE_TOAST: Duration = Duration::from_secs(3);
const FONT_TOAST: Duration = Duration::from_secs(3);

/// How long until the next frame while nothing else asks for one, in a layout whose backdrop moves
/// if `motion` is on; `busy` tells whether a fade or a notification is under way. The lyrics
/// manager and the export panel show what is going on behind them. The app window does not count:
/// it asks for the frames of its own animations.
fn next_frame(play: PlayState, layout: Layout, motion: bool, busy: bool, open: Open) -> Duration {
    // The moving backdrop keeps flowing while paused.
    let moving = busy || (motion && layout.animated_backdrop);
    if play == PlayState::Playing || moving || open.export || open.lyrics {
        PLAYING_FRAME
    } else {
        IDLE_TICK
    }
}

/// What is asked of [`Genius`] for a frame.
#[derive(Debug, Default)]
struct NotesQuery {
    /// The songs to request, in this order; Genius serves the last one first. Any other that still
    /// waits for its turn is withdrawn, so Genius learns of no others; only a lookup under way is
    /// finished.
    songs: Vec<SongKey>,
    /// The song whose page the display wants and the lyrics to place its notes on; without lyrics
    /// the page has the About text alone. Getting a page sends nothing.
    page: Option<(SongKey, Option<Arc<Lyrics>>)>,
}

/// Decides which songs Genius hears about and which page is shown when `layout` draws `view` in
/// an area of the size `area`. `previewing` tells that the lyrics of `view` are the lyrics
/// manager's preview, `for_export` is the song whose notes an open export panel wants, and
/// `settled` tells whether the answer about a song is known.
///
/// - No lookup is begun for notes that could not show: in a layout without them, in a window that
///   is not wide, or while no song is playing or paused. Songs passed by are not looked up either.
/// - Otherwise the current song is looked up, and the next one once the current one is settled.
/// - The export panel's song is looked up whatever the display shows, before the others.
/// - The page is the one for the lyrics on screen. Without lyrics, or with them switched off, it
///   is the one without notes. While the lyrics are loading, or a preview of unsaved timing takes
///   their place, there is none.
fn notes_query(
    layout: Layout,
    area: Vec2,
    view: &View,
    previewing: bool,
    for_export: Option<SongKey>,
    settled: impl Fn(&SongKey) -> bool,
) -> NotesQuery {
    let playing = view.player.state != PlayState::Stopped;
    let song = view.player.current.as_ref().filter(|_| playing);
    let Some(song) = song.filter(|_| layout.shows_notes && is_wide(area)) else {
        return NotesQuery {
            songs: for_export.into_iter().collect(),
            page: None,
        };
    };
    let current = song.lyrics_key();
    let mut songs = vec![current.clone()];
    if settled(&current) {
        songs.extend(view.player.next.as_ref().map(SongInfo::lyrics_key));
    }
    // The song requested last goes first.
    let for_export = for_export.filter(|song| !songs.contains(song));
    songs.extend(for_export);
    let page = match &view.lyrics {
        _ if !view.lyrics_enabled => Some((current, None)),
        _ if previewing => None,
        LyricsState::Loading => None,
        LyricsState::NotFound => Some((current, None)),
        LyricsState::Found(lyrics) => Some((current, Some(Arc::clone(lyrics)))),
    };
    NotesQuery { songs, page }
}

/// What `genius` has for a clip of `song` that draws `lyrics`. This looks nothing up.
fn song_notes(genius: &Genius, song: &SongInfo, lyrics: &LyricsState) -> SongNotes {
    if genius.is_off() {
        return SongNotes::NoToken;
    }
    let lyrics = match lyrics {
        LyricsState::Loading => return SongNotes::Awaited,
        LyricsState::NotFound => None,
        LyricsState::Found(lyrics) => Some(lyrics),
    };
    let song = song.lyrics_key();
    match genius.page(&song, lyrics) {
        Some(page) => SongNotes::Page(page),
        None if genius.has_nothing(&song, lyrics) => SongNotes::Nothing,
        None => SongNotes::Awaited,
    }
}

/// The art to draw, with its cross-fade and the source of its colours.
fn art_view<'a>(art: &'a ArtLoader, source: &ColourSource) -> ArtView<'a> {
    ArtView {
        current: art.current(),
        previous: art.previous(),
        fade: art.fade(),
        artist_colours: source.artist(),
        switch: source.switch(Instant::now()),
    }
}

pub struct App {
    config: Config,
    player: Player,
    art: ArtLoader,
    lyrics: LyricsProvider,
    genius: Genius,
    layout: Layout,
    fullscreen: bool,
    /// The mouse cursor is turned on. Turned off, it still shows when it is needed; see
    /// [`MenuButton::show_cursor`].
    cursor_on: bool,
    lyrics_enabled: bool,
    show_clock: bool,
    motion: bool,
    /// Whether each layout uses the artist image as its background, kept for the session.
    artist_bg: HashMap<Layout, bool>,
    /// Whether the album colours come from the artist image, following `artist_bg` for the
    /// current layout, with the cross-fade after it changes.
    colour_source: ColourSource,
    tint: bool,
    skip_buttons: bool,
    /// Alignment of each layout's lyrics, kept for the session.
    lyrics_align: HashMap<Layout, LyricsAlign>,
    lyrics_flow: LyricsFlow,
    lyrics_writing: LyricsWriting,
    /// The display fonts `u` cycles through.
    display_fonts: DisplayFonts,
    /// The installed fonts with their text sizes, which exports also use.
    text: TextLook,
    export_panel: Option<ExportPanel>,
    /// Formats ticked in the export panel, kept for the session.
    export_formats: Vec<Aspect>,
    export_quality: Quality,
    /// In and out points for the song in `marks_song`.
    marks: Marks,
    marks_song: Option<String>,
    export_job: Option<ExportJob>,
    export_queue: VecDeque<ExportRequest>,
    toasts: Toasts,
    /// Whether the panels are light or dark, with the blend after that changes.
    theme_switch: ThemeSwitch,
    keys: Keys,
    window: AppWindow,
    menu_button: MenuButton,
    lyrics_panel: Option<LyricsPanel>,
    playback: Playback,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, config: Config) -> Self {
        // The startup font is loaded before the first frame; the rest of the list is looked up
        // in the background.
        let ctx = cc.egui_ctx.clone();
        let display_fonts = DisplayFonts::new(
            &config.display_fonts,
            config.display_font_index(),
            dirs::home_dir().as_deref(),
            move || ctx.request_repaint(),
        );
        let text = TextLook {
            font: display_fonts.current(),
            sizes: display_fonts.sizes(),
            up_next_font: fonts::load_up_next(
                config.up_next_font.as_deref(),
                dirs::home_dir().as_deref(),
            ),
            up_next_size: config.up_next_size,
        };
        text.install(&cc.egui_ctx);

        let ctx = cc.egui_ctx.clone();
        let player = Player::spawn(&config, Box::new(move || ctx.request_repaint()));
        let ctx = cc.egui_ctx.clone();
        let art = ArtLoader::new(&config, Box::new(move || ctx.request_repaint()));
        let ctx = cc.egui_ctx.clone();
        let lyrics = LyricsProvider::new(
            LyricsConfig {
                music_dir: config.music_dir.clone(),
                local_dir: encore::paths::lyrics_dir(),
                manual_dir: encore::paths::manual_lyrics_dir(),
                cache_dir: LyricsConfig::default_cache_dir(),
                online: config.lyrics_online,
            },
            Box::new(move || ctx.request_repaint()),
        );

        let ctx = cc.egui_ctx.clone();
        let genius = Genius::new(
            config.genius_token.clone(),
            encore::paths::genius_cache_dir(),
            Box::new(move || ctx.request_repaint()),
        );

        let toasts = Toasts::default();
        let light = is_light(config.window_theme, &ArtView::default());

        Self {
            colour_source: ColourSource::new(config.artist_bg(config.layout)),
            layout: config.layout,
            lyrics_enabled: config.lyrics_enabled,
            motion: config.motion,
            artist_bg: Layout::all().map(|l| (l, config.artist_bg(l))).collect(),
            tint: config.tint,
            skip_buttons: config.skip_buttons,
            lyrics_align: Layout::all().map(|l| (l, config.lyrics_align(l))).collect(),
            lyrics_flow: config.lyrics_flow,
            lyrics_writing: config.lyrics_writing,
            display_fonts,
            text,
            show_clock: config.clock,
            config,
            player,
            art,
            lyrics,
            genius,
            fullscreen: true,
            cursor_on: true,
            export_panel: None,
            export_formats: vec![Aspect::Portrait],
            export_quality: Quality::default(),
            marks: Marks::default(),
            marks_song: None,
            export_job: None,
            export_queue: VecDeque::new(),
            toasts,
            theme_switch: ThemeSwitch::new(light),
            keys: Keys::default(),
            window: AppWindow::default(),
            menu_button: MenuButton::default(),
            lyrics_panel: None,
            playback: Playback::default(),
        }
    }

    /// What is open over the layout.
    fn open(&self, state: &PlayerState) -> Open {
        let lyrics = self.lyrics_panel.as_ref();
        Open {
            export: self.export_panel.is_some(),
            lyrics: lyrics.is_some(),
            page: self.window.page(),
            syncing: lyrics.is_some_and(LyricsPanel::is_syncing),
            typing: self.keys.typing(),
            song: state.current.is_some(),
        }
    }

    /// Sends `command` to the player, whose state is `state`.
    fn send(&mut self, command: Command, state: &PlayerState) {
        self.playback.record(command, state, Instant::now());
        self.player.send(command);
    }

    /// Where the current song is, with a seek still on its way to the player.
    fn position(&mut self, state: &PlayerState) -> Duration {
        self.playback.position(state, Instant::now())
    }

    fn handle_keys(&mut self, ctx: &egui::Context, state: &PlayerState) {
        let presses = ctx.input(|i| self.keys.presses(&i.events));
        for press in presses {
            if let Some(action) = keys::key_action(press, self.open(state)) {
                self.run_action(ctx, action, state);
            }
        }
    }

    fn run_action(&mut self, ctx: &egui::Context, action: Action, state: &PlayerState) {
        keys::steer(&mut self.window, action);
        if let Some(command) = keys::viewport_command(action, self.fullscreen) {
            ctx.send_viewport_cmd(command);
        }
        match action {
            Action::Fullscreen => self.fullscreen = !self.fullscreen,
            Action::Quit | Action::ToggleWindow | Action::OpenPage(_) | Action::CloseWindow => {}
            Action::Cursor => {
                self.cursor_on = !self.cursor_on;
                if !self.cursor_on {
                    // It goes at once, not when the button does.
                    self.menu_button.dismiss();
                }
            }
            Action::TogglePause => self.send(Command::TogglePause, state),
            Action::Playback(command) => self.send(command, state),
            Action::Layout => self.layout = self.layout.next(),
            Action::LayoutBack => self.layout = self.layout.prev(),
            Action::Lyrics => self.lyrics_enabled = !self.lyrics_enabled,
            Action::Clock => self.show_clock = !self.show_clock,
            Action::Motion => self.motion = !self.motion,
            Action::ArtistBackground if !self.layout.artist_image => {
                let text = format!("{} always uses the album cover", self.layout.name);
                self.toasts
                    .replace("Artist background", Toast::new(text, NOTICE_TOAST));
            }
            Action::ArtistBackground => {
                let on = self.artist_bg_for(self.layout);
                self.artist_bg.insert(self.layout, !on);
            }
            Action::Tint => self.tint = !self.tint,
            Action::SkipButtons => self.skip_buttons = !self.skip_buttons,
            Action::LyricsAlign if !self.layout.aligns_lyrics => {}
            Action::LyricsAlign => {
                let align = self.lyrics_align_for(self.layout).next();
                self.lyrics_align.insert(self.layout, align);
            }
            Action::LyricsFlow if self.layout.writes_lyrics => {
                self.lyrics_writing = self.lyrics_writing.next();
                let text = self.lyrics_writing.description();
                self.toasts
                    .replace("Lyrics", Toast::new(text, NOTICE_TOAST));
            }
            Action::LyricsFlow => self.lyrics_flow = self.lyrics_flow.next(),
            Action::DisplayFont | Action::DisplayFontBack => {
                let change = self.display_fonts.step(action == Action::DisplayFont);
                self.apply_font_change(ctx, change);
            }
            Action::SeekBack | Action::SeekForward => {
                if let Some(song) = &state.current {
                    let from = self.position(state);
                    let forward = action == Action::SeekForward;
                    let to = seek_target(from, SEEK_STEP, forward, song.duration);
                    self.send(Command::SeekTo(to), state);
                }
            }
            Action::Previous => self.send(Command::Previous, state),
            Action::Next => self.send(Command::Next, state),
            Action::OpenExport => {
                if let Some(song) = &state.current {
                    let position = self.position(state);
                    self.open_export_panel(song.clone(), state.next.clone(), position);
                }
            }
            Action::CloseExport => self.export_panel = None,
            Action::MarkIn | Action::MarkOut if state.current.is_some() => {
                let at = self.position(state);
                let label = if action == Action::MarkIn {
                    self.marks.start = Some(at);
                    "In"
                } else {
                    self.marks.end = Some(at);
                    "Out"
                };
                let toast = Toast::new(format!("{label} {}", ui::fmt_time(at)), MARK_TOAST)
                    .detail("Press E to export");
                self.toasts.replace(label, toast);
            }
            Action::MarkIn | Action::MarkOut => {}
            Action::OpenLyricsPanel => {
                if let Some(song) = &state.current {
                    self.export_panel = None;
                    let ctx = ctx.clone();
                    self.lyrics_panel = Some(LyricsPanel::new(
                        song.clone(),
                        self.config.lyrics_online,
                        Arc::new(move || ctx.request_repaint()),
                    ));
                }
            }
            Action::CloseLyricsPanel => self.lyrics_panel = None,
        }
    }

    /// Installs a display font switched to, with its text sizes, and says what happened in a
    /// toast.
    fn apply_font_change(&mut self, ctx: &egui::Context, change: fonts::Change) {
        if self.text.follow(&change) {
            self.text.install(ctx);
        }
        let toast = match change {
            fonts::Change::Switched(font, _) => {
                Toast::new(format!("Display font: {}", font.name()), FONT_TOAST)
            }
            fonts::Change::Loading(name) => {
                Toast::new(format!("Display font: {name}"), FONT_TOAST).detail("Loading…")
            }
            fonts::Change::OnlyOne(name) => Toast::new(format!("Display font: {name}"), FONT_TOAST)
                .detail("The only display font; list more under display_fonts in the config"),
            fonts::Change::Failed(name) => {
                Toast::new(format!("Display font: {name} not found"), FONT_TOAST)
                    .detail(format!("Staying with {}", self.text.font.name()))
            }
        };
        self.toasts.replace("Display font", toast);
    }

    /// Takes the album colours from the artist image while the current layout uses it as the
    /// background, cross-fading from the colours shown so far when that changes.
    fn follow_colour_source(&mut self) {
        let artist = self.artist_bg_for(self.layout);
        if artist != self.colour_source.artist() {
            let shown = self.art_view().scheme();
            self.colour_source.set(artist, shown, Instant::now());
        }
    }

    fn artist_bg_for(&self, layout: Layout) -> bool {
        self.artist_bg.get(&layout).copied().unwrap_or(false)
    }

    fn lyrics_align_for(&self, layout: Layout) -> LyricsAlign {
        self.lyrics_align
            .get(&layout)
            .copied()
            .unwrap_or(layout.lyrics_align)
    }

    /// The song's lyrics, looked up even when the lyrics column is turned off.
    fn song_lyrics(&self, song: &SongInfo) -> SongLyrics {
        let key = song.lyrics_key();
        self.lyrics.request(&key);
        self.looked_up(&key)
    }

    /// What the lookup of a song's lyrics has found so far.
    fn looked_up(&self, key: &SongKey) -> SongLyrics {
        SongLyrics {
            state: self.lyrics.get(key),
            singers: self.lyrics.info(key).and_then(|i| i.singers.clone()),
        }
    }

    fn open_export_panel(&mut self, song: SongInfo, next: Option<SongInfo>, position: Duration) {
        let lyrics = self.song_lyrics(&song);
        let audio_found = song
            .local_path(self.config.music_dir.as_deref())
            .is_some_and(|path| path.is_file());
        self.export_panel = Some(ExportPanel::new(
            song,
            next,
            lyrics,
            position,
            self.marks,
            audio_found,
            LiveLook {
                layout: self.layout,
                motion: self.motion,
                artist_bg: self.artist_bg.clone(),
                tint: self.tint,
                skip_buttons: self.skip_buttons,
                lyrics_align: self.lyrics_align.clone(),
                lyrics_flow: self.lyrics_flow,
                lyrics_writing: self.lyrics_writing,
                text: self.text.clone(),
            },
        ));
    }

    fn show_export_panel(&mut self, ctx: &egui::Context, theme: &PanelTheme, position: Duration) {
        let Some(mut panel) = self.export_panel.take() else {
            return;
        };
        let lyrics = self.song_lyrics(panel.song());
        panel.refresh_lyrics(&lyrics, position);
        panel.refresh_notes(song_notes(&self.genius, panel.song(), panel.lyrics()));
        let material = Material::new(art_view(&self.art, &self.colour_source), self.tint);
        match panel.show(
            ctx,
            theme,
            &material,
            &mut self.export_formats,
            &mut self.export_quality,
        ) {
            PanelResult::Open => self.export_panel = Some(panel),
            PanelResult::Close => {}
            PanelResult::Export(req) => self.export_queue.push_back(*req),
        }
    }

    fn show_lyrics_panel(
        &mut self,
        ctx: &egui::Context,
        theme: &PanelTheme,
        state: &PlayerState,
        position: Duration,
    ) {
        let Some(mut panel) = self.lyrics_panel.take() else {
            return;
        };
        if let Some(song) = &state.current {
            panel.follow(song);
        }
        let key = panel.song().lyrics_key();
        self.lyrics.request(&key);
        let playing = state
            .current
            .as_ref()
            .is_some_and(|s| s.lyrics_key() == key);
        // The timing view docks away from the lyrics: right when an aligned layout's lyrics sit
        // on the left, else left.
        let dock_right =
            self.layout.aligns_lyrics && self.lyrics_align_for(self.layout) == LyricsAlign::Left;
        let env = lyrics_panel::Env {
            provider: &self.lyrics,
            elapsed: playing.then_some(position),
            dock_right,
            lyrics_visible: self.lyrics_enabled,
            playing: state.state == PlayState::Playing,
            typing: self.keys.typing(),
        };
        let out = panel.show(ctx, theme, &self.material(), &env);
        for toast in out.toasts {
            self.toasts.push(toast);
        }
        for command in out.commands {
            self.send(command, state);
        }
        if !out.close {
            self.lyrics_panel = Some(panel);
        }
    }

    /// Clears the marks when the song changes.
    fn track_marks(&mut self, state: &PlayerState) {
        let file = state.current.as_ref().map(|s| &s.file);
        if file != self.marks_song.as_ref() {
            self.marks = Marks::default();
            self.marks_song = file.cloned();
        }
    }

    /// Reports a finished export and starts the next queued one.
    fn poll_exports(&mut self, ctx: &egui::Context) {
        if let Some(job) = self.export_job.take_if(|job| job.is_finished()) {
            self.toasts.push(self.finished_toast(job.status()));
            // Joining waits for the GPU device to be torn down; keep that off the UI thread.
            std::thread::spawn(move || drop(job));
        }
        if self.export_job.is_none() {
            if let Some(req) = self.export_queue.pop_front() {
                let ctx = ctx.clone();
                self.export_job = Some(export::spawn(
                    &self.config,
                    req,
                    Box::new(move || ctx.request_repaint()),
                ));
            }
        }
    }

    fn finished_toast(&self, status: ExportStatus) -> Toast {
        match status {
            ExportStatus::Done(paths, warning) => {
                let name = paths
                    .first()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let detail = match paths.len() {
                    0 | 1 => "Click to open the folder".to_owned(),
                    n => format!("and {} more. Click to open the folder", n - 1),
                };
                Toast::new(format!("Saved: {name}"), SAVED_TOAST)
                    .detail(detail)
                    .warning(warning)
                    .opens(self.config.export_dir.clone())
            }
            ExportStatus::Failed(msg) => Toast::new(format!("Export failed: {msg}"), FAILED_TOAST),
            _ => Toast::new("Export cancelled", CANCELLED_TOAST),
        }
    }

    fn export_progress(&self) -> Option<Progress> {
        let job = self.export_job.as_ref()?;
        let fraction = job.progress();
        let title = match job.status() {
            ExportStatus::Rendering { aspect, .. } => {
                let formats = job.formats();
                let step = match formats.iter().position(|&a| a == aspect) {
                    Some(i) if formats.len() > 1 => format!(" ({}/{})", i + 1, formats.len()),
                    _ => String::new(),
                };
                format!(
                    "Exporting {}{step}, {:.0}%",
                    aspect.display_name(),
                    fraction * 100.0
                )
            }
            _ => "Preparing export…".to_owned(),
        };
        Some(Progress {
            title,
            fraction,
            queued: self.export_queue.len(),
        })
    }

    /// Queues lookups for the current and next song and returns the current song's lyrics,
    /// or the lyrics manager's preview of them, without performers, while its sync view has
    /// stamped lines.
    fn update_lyrics(&self, state: &PlayerState) -> SongLyrics {
        let without_singers = |state| SongLyrics {
            state,
            singers: None,
        };
        let Some(song) = state.current.as_ref().filter(|_| self.lyrics_enabled) else {
            return without_singers(LyricsState::NotFound);
        };
        let key = song.lyrics_key();
        self.lyrics.request(&key);
        if let Some(next) = &state.next {
            self.lyrics.prefetch(&next.lyrics_key());
        }
        match self.preview(&key) {
            Some(lyrics) => without_singers(LyricsState::Found(lyrics)),
            None => self.looked_up(&key),
        }
    }

    /// The lyrics manager's preview for the song `key`.
    fn preview(&self, key: &SongKey) -> Option<Arc<Lyrics>> {
        self.lyrics_panel
            .as_ref()
            .filter(|p| p.song().lyrics_key() == *key)
            .and_then(LyricsPanel::preview)
    }

    fn art_view(&self) -> ArtView<'_> {
        art_view(&self.art, &self.colour_source)
    }

    /// What the panels' surfaces are made of.
    fn material(&self) -> Material<'_> {
        Material::new(self.art_view(), self.tint)
    }

    /// Colours and scale of the panels, following the cover's colours with their cross-fade, the
    /// theme setting and the size of the window.
    fn panel_theme(&mut self, ctx: &egui::Context) -> PanelTheme {
        let window = ctx.content_rect().size();
        let scheme = self.material().scheme();
        let light = is_light(self.config.window_theme, &self.art_view());
        self.theme_switch.theme(light, Instant::now(), |light| {
            PanelTheme::new(scheme.as_ref(), light, window)
        })
    }

    /// Everything the layout draws but the notes, which depend on the rest.
    fn view<'a>(&'a self, state: &'a PlayerState, lyrics: &'a SongLyrics) -> View<'a> {
        View {
            player: state,
            art: self.art_view(),
            next_cover: self.art.next_cover(),
            show_clock: self.show_clock,
            lyrics_enabled: self.lyrics_enabled,
            lyrics: lyrics.state.clone(),
            singers: lyrics.singers.as_deref(),
            notes: None,
            notes_missing: false,
            now: chrono::Local::now(),
            capture: false,
            motion: self.motion,
            artist_bg: self.artist_bg_for(self.layout),
            tint: self.tint,
            skip_buttons: self.skip_buttons,
            lyrics_align: self.lyrics_align_for(self.layout),
            lyrics_flow: self.lyrics_flow,
            lyrics_writing: self.lyrics_writing,
            sizes: self.text.sizes,
            up_next_size: self.text.up_next_size,
        }
    }

    /// Draws the layout and returns what a click on it asks of the player.
    fn draw_layout(
        &self,
        ui: &mut egui::Ui,
        state: &PlayerState,
        lyrics: &SongLyrics,
    ) -> Option<Command> {
        let mut view = self.view(state, lyrics);
        let previewing = state
            .current
            .as_ref()
            .is_some_and(|song| self.preview(&song.lyrics_key()).is_some());
        let area = ui.max_rect().size();
        let panel = self.export_panel.as_ref();
        let for_export = panel.and_then(|panel| panel.song_to_look_up(&self.export_formats));
        let query = notes_query(self.layout, area, &view, previewing, for_export, |key| {
            self.genius.settled(key)
        });
        self.genius.keep_waiting(&query.songs);
        for song in &query.songs {
            self.genius.request(song);
        }
        let page = query
            .page
            .as_ref()
            .and_then(|(song, lyrics)| self.genius.page(song, lyrics.as_ref()));
        view.notes = page.as_deref();
        view.notes_missing = query
            .page
            .as_ref()
            .is_some_and(|(song, lyrics)| self.genius.has_nothing(song, lyrics.as_ref()));
        let command = (self.layout.draw)(ui, &view);
        // The backdrops of the app window and the panels block clicks; this guards against any that
        // slip through.
        command.filter(|_| !self.open(state).covers())
    }

    /// Draws the app window and returns what is chosen in it.
    fn show_window(
        &self,
        ctx: &egui::Context,
        theme: &PanelTheme,
        state: &PlayerState,
        lyrics: &LyricsState,
        position: Duration,
    ) -> Option<Choice> {
        let env = pages::Env {
            config: &self.config,
            player: state,
            lyrics: self.lyrics_enabled.then_some(lyrics),
            layout: self.layout,
            font: self.text.font.name(),
            fullscreen: self.fullscreen,
            art_file: self.art.current().map(|art| art.song_file.as_str()),
        };
        let playing = Playing {
            position,
            cover: self.art.current(),
        };
        self.window
            .show(ctx, theme, &self.material(), &env, &playing)
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.keys.hook(ctx, raw_input);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        if let Some(fullscreen) = ctx.input(|i| i.viewport().fullscreen) {
            self.fullscreen = fullscreen;
        }
        let state = self.player.state();
        self.track_marks(&state);
        if let Some(change) = self.display_fonts.poll() {
            self.apply_font_change(&ctx, change);
        }
        self.handle_keys(&ctx, &state);
        if let Some(song) = &state.current {
            self.art.request(song);
            if self.artist_bg_for(self.layout) {
                self.art.want_artist_image(song);
            }
        }
        if let Some(next) = &state.next {
            self.art.request_next(next);
        }
        self.art.poll(&ctx);
        self.follow_colour_source();

        let lyrics = self.update_lyrics(&state);

        let clicked = egui::CentralPanel::no_frame()
            .show(ui, |ui| self.draw_layout(ui, &state, &lyrics))
            .inner;
        if let Some(command) = clicked {
            self.send(command, &state);
        }
        let position = self.position(&state);
        let theme = self.panel_theme(&ctx);
        let covered = self.open(&state).covers();
        if self.menu_button.show(&ctx, &theme, covered) {
            self.run_action(&ctx, Action::ToggleWindow, &state);
        }
        if let Some(choice) = self.show_window(&ctx, &theme, &state, &lyrics.state, position) {
            self.run_action(&ctx, keys::chosen(choice), &state);
        }

        self.show_export_panel(&ctx, &theme, position);
        self.show_lyrics_panel(&ctx, &theme, &state, position);
        self.poll_exports(&ctx);
        let progress = self.export_progress();
        let window = self.window.rect(&ctx, &theme);
        match self.toasts.show(&ctx, &theme, window, progress.as_ref()) {
            Some(Clicked::Cancel) => {
                if let Some(job) = &self.export_job {
                    job.cancel();
                }
            }
            Some(Clicked::Open(folder)) => toasts::open_on_desktop(folder),
            None => {}
        }

        let now = Instant::now();
        let busy = self.art.fade() < 1.0
            || self.colour_source.switch(now).is_some()
            || self.theme_switch.blend(now).is_some()
            || progress.is_some()
            || !self.toasts.is_empty();
        let open = self.open(&state);
        self.menu_button
            .show_cursor(&ctx, self.cursor_on, open.covers());
        let next = next_frame(state.state, self.layout, self.motion, busy, open);
        ctx.request_repaint_after(next);
        if let Some(wait) = self.playback.wait(now) {
            ctx.request_repaint_after(wait);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::slice;

    use super::*;
    use crate::config::TextSizes;
    use crate::player::Origin;
    use crate::ui::pages::Page;

    const WIDE: Vec2 = Vec2::new(1920.0, 1080.0);

    fn handwritten() -> Layout {
        Layout::from_id("handwritten").expect("layout")
    }

    fn song(title: &str) -> SongInfo {
        SongInfo {
            id: 1,
            file: format!("{title}.flac"),
            title: title.into(),
            artist: "The Swimmers".into(),
            album: "Harbour".into(),
            duration: Some(Duration::from_secs(200)),
            origin: Origin::Mpd,
        }
    }

    /// "Now" at `play`, with "Next" after it.
    fn player(play: PlayState) -> PlayerState {
        let mut player = PlayerState::snapshot(song("Now"), Duration::from_secs(5), play);
        player.next = Some(song("Next"));
        player
    }

    fn found() -> LyricsState {
        LyricsState::Found(Arc::new(Lyrics::Plain(vec!["Harbour bells".into()])))
    }

    fn view(player: &PlayerState, lyrics: LyricsState) -> View<'_> {
        View {
            player,
            art: ArtView::default(),
            next_cover: None,
            show_clock: true,
            lyrics_enabled: true,
            lyrics,
            singers: None,
            notes: None,
            notes_missing: false,
            now: Default::default(),
            capture: false,
            motion: true,
            artist_bg: false,
            tint: true,
            skip_buttons: true,
            lyrics_align: LyricsAlign::Left,
            lyrics_flow: LyricsFlow::Stacked,
            lyrics_writing: LyricsWriting::Ahead,
            sizes: TextSizes::default(),
            up_next_size: 1.0,
        }
    }

    /// The titles of the songs looked up.
    fn titles(query: &NotesQuery) -> Vec<&str> {
        query.songs.iter().map(|key| key.title.as_str()).collect()
    }

    /// The query in the Handwritten layout and a wide window, with every answer known.
    fn shown(view: &View, previewing: bool) -> NotesQuery {
        notes_query(handwritten(), WIDE, view, previewing, None, |_| true)
    }

    #[track_caller]
    fn assert_nothing_asked(query: &NotesQuery) {
        assert!(query.songs.is_empty() && query.page.is_none(), "{query:?}");
    }

    #[test]
    fn genius_hears_of_songs_only_in_a_wide_window_of_a_layout_with_notes() {
        let tall = [
            Vec2::new(1080.0, 1920.0),
            Vec2::splat(1080.0),
            Vec2::new(1290.0, 1080.0),
        ];
        for play in [PlayState::Playing, PlayState::Paused] {
            let player = player(play);
            for lyrics in [LyricsState::Loading, LyricsState::NotFound, found()] {
                for enabled in [true, false] {
                    let mut view = view(&player, lyrics.clone());
                    view.lyrics_enabled = enabled;
                    let ask =
                        |layout, area| notes_query(layout, area, &view, false, None, |_| true);
                    for layout in Layout::all().filter(|l| *l != handwritten()) {
                        assert_nothing_asked(&ask(layout, WIDE));
                    }
                    for area in tall {
                        assert_nothing_asked(&ask(handwritten(), area));
                    }
                    for area in [WIDE, Vec2::new(1440.0, 1080.0)] {
                        let query = ask(handwritten(), area);
                        assert_eq!(titles(&query), ["Now", "Next"], "{area}");
                    }
                }
            }
        }
    }

    #[test]
    fn genius_hears_of_the_next_song_once_the_current_one_is_settled() {
        let mut player = player(PlayState::Playing);
        let ask = |player: &PlayerState, known: &[&str]| {
            let settled = |key: &SongKey| known.contains(&key.title.as_str());
            notes_query(
                handwritten(),
                WIDE,
                &view(player, found()),
                false,
                None,
                settled,
            )
            .songs
        };
        let (now, next) = (song("Now").lyrics_key(), song("Next").lyrics_key());
        assert_eq!(ask(&player, &[]), slice::from_ref(&now));
        // The answer about the next song does not matter.
        assert_eq!(ask(&player, &["Next"]), slice::from_ref(&now));
        assert_eq!(ask(&player, &["Now"]), [now.clone(), next.clone()]);
        assert_eq!(ask(&player, &["Now", "Next"]), [now.clone(), next]);
        player.next = None;
        assert_eq!(ask(&player, &["Now"]), [now]);
    }

    #[test]
    fn genius_hears_of_nothing_without_a_song() {
        let mut nothing = player(PlayState::Playing);
        nothing.current = None;
        // A stopped player shows no notes, though it may still name its songs.
        for player in [&nothing, &player(PlayState::Stopped)] {
            for lyrics in [LyricsState::Loading, LyricsState::NotFound, found()] {
                let mut view = view(player, lyrics);
                assert_nothing_asked(&shown(&view, false));
                view.lyrics_enabled = false;
                assert_nothing_asked(&shown(&view, false));
            }
        }
    }

    /// The songs asked for while an export panel wants the notes of the song `for_export`.
    fn asked_with_panel(
        layout: Layout,
        area: Vec2,
        player: &PlayerState,
        for_export: &str,
        settled: bool,
    ) -> Vec<SongKey> {
        let view = view(player, found());
        let key = Some(song(for_export).lyrics_key());
        notes_query(layout, area, &view, false, key, |_| settled).songs
    }

    #[test]
    fn genius_hears_of_the_song_of_the_export_panel_whatever_is_on_screen() {
        let earlier = [song("Earlier").lyrics_key()];
        let tall = Vec2::new(1080.0, 1920.0);
        let mut nothing = player(PlayState::Playing);
        nothing.current = None;
        for player in [player(PlayState::Playing), player(PlayState::Paused)] {
            for layout in Layout::all().filter(|l| *l != handwritten()) {
                let songs = asked_with_panel(layout, WIDE, &player, "Earlier", true);
                assert_eq!(songs, earlier, "{layout:?}");
            }
            let songs = asked_with_panel(handwritten(), tall, &player, "Earlier", true);
            assert_eq!(songs, earlier);
        }
        for player in [&nothing, &player(PlayState::Stopped)] {
            let songs = asked_with_panel(handwritten(), WIDE, player, "Earlier", true);
            assert_eq!(songs, earlier);
        }
    }

    #[test]
    fn the_song_of_the_export_panel_comes_besides_those_of_the_display() {
        let player = player(PlayState::Playing);
        let ask = |for_export: &str, settled| -> Vec<String> {
            let songs = asked_with_panel(handwritten(), WIDE, &player, for_export, settled);
            songs.into_iter().map(|key| key.title).collect()
        };
        assert_eq!(ask("Earlier", false), ["Now", "Earlier"]);
        assert_eq!(ask("Earlier", true), ["Now", "Next", "Earlier"]);
        // No song is asked for twice.
        assert_eq!(ask("Now", false), ["Now"]);
        assert_eq!(ask("Now", true), ["Now", "Next"]);
        assert_eq!(ask("Next", false), ["Now", "Next"]);
        assert_eq!(ask("Next", true), ["Now", "Next"]);

        // The page on the display is its own.
        let view = view(&player, LyricsState::NotFound);
        let earlier = Some(song("Earlier").lyrics_key());
        let query = notes_query(handwritten(), WIDE, &view, false, earlier, |_| true);
        assert_eq!(query.page, Some((song("Now").lyrics_key(), None)));
    }

    #[test]
    fn an_open_window_asks_for_no_steady_frames() {
        let nothing = Open::default();
        let window = Open {
            page: Some(Page::About),
            ..nothing
        };
        let (export, lyrics) = (
            Open {
                export: true,
                ..nothing
            },
            Open {
                lyrics: true,
                ..nothing
            },
        );
        assert!(Layout::all().any(|l| l.animated_backdrop));
        for layout in Layout::all() {
            for motion in [true, false] {
                let next = |play, busy, open| next_frame(play, layout, motion, busy, open);
                let still = if motion && layout.animated_backdrop {
                    PLAYING_FRAME
                } else {
                    IDLE_TICK
                };
                for open in [nothing, window] {
                    assert_eq!(next(PlayState::Paused, false, open), still, "{layout:?}");
                    assert_eq!(next(PlayState::Stopped, false, open), still, "{layout:?}");
                    assert_eq!(next(PlayState::Playing, false, open), PLAYING_FRAME);
                    assert_eq!(next(PlayState::Paused, true, open), PLAYING_FRAME);
                }
                for open in [export, lyrics] {
                    assert_eq!(next(PlayState::Paused, false, open), PLAYING_FRAME);
                }
            }
        }
    }

    #[test]
    fn a_clip_waits_for_no_notes_without_a_token() {
        let (tx, rx) = std::sync::mpsc::channel();
        let genius = Genius::new(None, None, Box::new(move || _ = tx.send(())));
        rx.recv_timeout(Duration::from_secs(60)).expect("no token");
        for lyrics in [LyricsState::Loading, LyricsState::NotFound, found()] {
            let notes = song_notes(&genius, &song("Now"), &lyrics);
            assert_eq!(notes, SongNotes::NoToken);
        }
    }

    #[test]
    fn the_page_follows_the_lyrics_on_screen() {
        let player = player(PlayState::Playing);
        let now = song("Now").lyrics_key();
        let ask = |lyrics: LyricsState, enabled, previewing| {
            let mut view = view(&player, lyrics);
            view.lyrics_enabled = enabled;
            let query = shown(&view, previewing);
            // Whatever page there is, the songs are looked up all the same.
            assert_eq!(titles(&query), ["Now", "Next"]);
            query.page
        };

        let lyrics = found();
        let LyricsState::Found(drawn) = &lyrics else {
            unreachable!()
        };
        let (key, placed_on) = ask(lyrics.clone(), true, false).expect("page");
        assert_eq!(key, now);
        assert!(placed_on.is_some_and(|l| Arc::ptr_eq(&l, drawn)));

        assert_eq!(
            ask(LyricsState::NotFound, true, false),
            Some((now.clone(), None))
        );
        assert_eq!(ask(LyricsState::Loading, true, false), None);
        assert_eq!(ask(lyrics.clone(), true, true), None);

        // With the lyrics switched off neither their state nor a preview shows.
        for lyrics in [lyrics, LyricsState::NotFound, LyricsState::Loading] {
            for previewing in [false, true] {
                let page = ask(lyrics.clone(), false, previewing);
                assert_eq!(page, Some((now.clone(), None)));
            }
        }
    }
}
