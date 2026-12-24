use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Event, Key, Modifiers, Vec2, ViewportCommand};
use encore::genius::Genius;
use encore::lyrics::{Lyrics, LyricsConfig, LyricsProvider, LyricsState, SongKey};

use crate::art::ArtLoader;
use crate::config::{Config, LyricsAlign, LyricsFlow, LyricsWriting, Source};
use crate::export::{self, Aspect, ExportJob, ExportRequest, ExportStatus, Quality};
use crate::layout::Layout;
use crate::player::{Command, PlayState, Player, PlayerState, SongInfo};
use crate::ui::export_panel::{ExportPanel, LiveLook, Marks, PanelResult, SongNotes};
use crate::ui::fonts::{self, DisplayFonts, TextLook};
use crate::ui::handwritten::is_wide;
use crate::ui::kit::Material;
use crate::ui::lyrics_panel::{self, LyricsPanel};
use crate::ui::panel_theme::{is_light, PanelTheme, ThemeSwitch};
use crate::ui::toasts::{Progress, Toast, Toasts};
use crate::ui::{self, ArtView, ColourSource, SongLyrics, View};

const PLAYING_FRAME: Duration = Duration::from_millis(33);
const IDLE_TICK: Duration = Duration::from_secs(1);

const MARK_TOAST: Duration = Duration::from_secs(2);
const SAVED_TOAST: Duration = Duration::from_secs(8);
const FAILED_TOAST: Duration = Duration::from_secs(10);
const CANCELLED_TOAST: Duration = Duration::from_secs(3);
const NOTICE_TOAST: Duration = Duration::from_secs(3);
const FONT_TOAST: Duration = Duration::from_secs(3);
/// How far ← and → seek within the song.
const SEEK_STEP: Duration = Duration::from_secs(5);

/// What a key press does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Fullscreen,
    Cursor,
    Debug,
    TogglePause,
    Quit,
    Layout,
    LayoutBack,
    Lyrics,
    Clock,
    Motion,
    ArtistBackground,
    Tint,
    SkipButtons,
    LyricsAlign,
    LyricsFlow,
    DisplayFont,
    DisplayFontBack,
    SeekBack,
    SeekForward,
    Previous,
    Next,
    OpenExport,
    CloseExport,
    MarkIn,
    MarkOut,
    Shortcuts,
    CloseShortcuts,
    OpenLyricsPanel,
    CloseLyricsPanel,
}

/// A key press: the key and whether Shift was held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Press {
    key: Key,
    shift: bool,
}

#[cfg(test)]
impl Press {
    fn key(key: Key) -> Self {
        Self { key, shift: false }
    }

    fn shift(key: Key) -> Self {
        Self { key, shift: true }
    }
}

/// What is open over the layout when a key is pressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Open {
    export: bool,
    lyrics: bool,
    shortcuts: bool,
    /// The lyrics manager's sync view is open; it takes its own keys, Escape included.
    syncing: bool,
    /// A text field has the keyboard.
    typing: bool,
}

/// Maps a key press to its action. Shift matters only for `y`, `u`, `,` and `.`: Shift+Y opens
/// the lyrics manager, `y` alone toggles the lyrics, Shift+U steps back through the display
/// fonts that `u` cycles forwards, and Shift+, and Shift+. (`<` and `>`) go to the
/// previous and next track while `,` and `.` alone do nothing. While a text field has the keyboard no key acts, so
/// typing never triggers a shortcut; Escape then only leaves the field. While the lyrics
/// manager or the export panel is open only closing it and fullscreen work, so keys meant for
/// the panel never reach playback; the lyrics manager takes ←, → and P (and Alt with them)
/// for its own seeking and play/pause, and in its sync view Escape is left to the view, which
/// goes back to the editor. While the shortcuts overlay is open Escape closes it instead
/// of quitting.
fn key_action(press: Press, open: Open) -> Option<Action> {
    let Press { key, shift } = press;
    if open.typing {
        return None;
    }
    if open.lyrics {
        return match key {
            Key::Escape if !open.syncing => Some(Action::CloseLyricsPanel),
            Key::Y if shift => Some(Action::CloseLyricsPanel),
            Key::F11 => Some(Action::Fullscreen),
            _ => None,
        };
    }
    if open.export {
        return match key {
            Key::E | Key::Escape => Some(Action::CloseExport),
            Key::F11 => Some(Action::Fullscreen),
            _ => None,
        };
    }
    Some(match key {
        Key::Escape if open.shortcuts => Action::CloseShortcuts,
        Key::F | Key::F11 => Action::Fullscreen,
        Key::C => Action::Cursor,
        Key::D => Action::Debug,
        Key::Space => Action::TogglePause,
        Key::Escape | Key::Q => Action::Quit,
        Key::L => Action::Layout,
        Key::H => Action::LayoutBack,
        Key::Y if shift => Action::OpenLyricsPanel,
        Key::Y => Action::Lyrics,
        Key::T => Action::Clock,
        Key::B => Action::Motion,
        Key::A => Action::ArtistBackground,
        Key::K => Action::Tint,
        Key::S => Action::SkipButtons,
        Key::J => Action::LyricsAlign,
        Key::O => Action::LyricsFlow,
        Key::U if shift => Action::DisplayFontBack,
        Key::U => Action::DisplayFont,
        Key::ArrowLeft => Action::SeekBack,
        Key::ArrowRight => Action::SeekForward,
        Key::Comma if shift => Action::Previous,
        Key::Period if shift => Action::Next,
        Key::E => Action::OpenExport,
        Key::OpenBracket => Action::MarkIn,
        Key::CloseBracket => Action::MarkOut,
        Key::Questionmark => Action::Shortcuts,
        _ => return None,
    })
}

/// The key a press stands for. Shift+/ reports as `?` on most systems; this catches the
/// platforms that report the unshifted key instead.
fn pressed_key(key: Key, modifiers: Modifiers) -> Key {
    if key == Key::Slash && modifiers.shift {
        Key::Questionmark
    } else {
        key
    }
}

/// The presses among a frame's `events`. Repeats of a held key are left out. A `<` or `>`
/// typed without a Comma or Period key event in the same frame stands for Shift+, or Shift+.,
/// for keyboard layouts whose `<` and `>` keys egui reports as no key or another one.
fn presses(events: &[Event]) -> Vec<Press> {
    let mut presses: Vec<Press> = events
        .iter()
        .filter_map(|e| match e {
            Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } => Some(Press {
                key: pressed_key(*key, *modifiers),
                shift: modifiers.shift,
            }),
            _ => None,
        })
        .collect();
    // Repeats count here, so holding the key does not repeat the typed character's action.
    let has_key = |wanted: Key| {
        events
            .iter()
            .any(|e| matches!(e, Event::Key { key, pressed: true, .. } if *key == wanted))
    };
    for e in events {
        let key = match e {
            Event::Text(text) if text == "<" => Key::Comma,
            Event::Text(text) if text == ">" => Key::Period,
            _ => continue,
        };
        if !has_key(key) {
            presses.push(Press { key, shift: true });
        }
    }
    presses
}

/// Where the current song is: the target of a keyboard seek still on its way to the player,
/// else the player's elapsed time. Seeks in quick succession thus add up.
fn seek_position(state: &PlayerState, pending: Option<&PendingSeek>) -> Duration {
    let elapsed = state.elapsed();
    let file = state.current.as_ref().map(|s| s.file.as_str());
    pending
        .filter(|p| Some(p.file.as_str()) == file)
        .and_then(|p| {
            lyrics_panel::pending_position(
                elapsed,
                state.state == PlayState::Playing,
                p.to,
                p.at.elapsed(),
            )
        })
        .unwrap_or(elapsed)
}

/// A keyboard seek sent to the player.
struct PendingSeek {
    /// The song it seeks within.
    file: String,
    to: Duration,
    at: std::time::Instant,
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
    cursor_visible: bool,
    show_debug: bool,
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
    show_shortcuts: bool,
    lyrics_panel: Option<LyricsPanel>,
    pending_seek: Option<PendingSeek>,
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
            cursor_visible: true,
            show_debug: false,
            export_panel: None,
            export_formats: vec![Aspect::Portrait],
            export_quality: Quality::default(),
            marks: Marks::default(),
            marks_song: None,
            export_job: None,
            export_queue: VecDeque::new(),
            toasts,
            theme_switch: ThemeSwitch::new(light),
            show_shortcuts: false,
            lyrics_panel: None,
            pending_seek: None,
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context, state: &PlayerState) {
        let presses = ctx.input(|i| presses(&i.events));
        for press in presses {
            let lyrics = self.lyrics_panel.is_some();
            let open = Open {
                export: self.export_panel.is_some(),
                lyrics,
                shortcuts: self.show_shortcuts,
                syncing: self
                    .lyrics_panel
                    .as_ref()
                    .is_some_and(LyricsPanel::is_syncing),
                typing: lyrics && ctx.text_edit_focused(),
            };
            if let Some(action) = key_action(press, open) {
                self.run_action(ctx, action, state);
            }
        }
    }

    fn run_action(&mut self, ctx: &egui::Context, action: Action, state: &PlayerState) {
        match action {
            Action::Fullscreen => {
                self.fullscreen = !self.fullscreen;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
            }
            Action::Cursor => {
                self.cursor_visible = !self.cursor_visible;
                ctx.send_viewport_cmd(ViewportCommand::CursorVisible(self.cursor_visible));
            }
            Action::Debug => self.show_debug = !self.show_debug,
            Action::TogglePause => self.player.send(Command::TogglePause),
            Action::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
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
                    let from = seek_position(state, self.pending_seek.as_ref());
                    let forward = action == Action::SeekForward;
                    let to = lyrics_panel::seek_target(from, SEEK_STEP, forward, song.duration);
                    self.player.send(Command::SeekTo(to));
                    self.pending_seek = Some(PendingSeek {
                        file: song.file.clone(),
                        to,
                        at: std::time::Instant::now(),
                    });
                }
            }
            Action::Previous => self.player.send(Command::Previous),
            Action::Next => self.player.send(Command::Next),
            Action::OpenExport => {
                if let Some(song) = &state.current {
                    self.show_shortcuts = false;
                    self.open_export_panel(song.clone(), state.next.clone(), state.elapsed());
                }
            }
            Action::CloseExport => self.export_panel = None,
            Action::MarkIn | Action::MarkOut if state.current.is_some() => {
                let at = state.elapsed();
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
            Action::Shortcuts => self.show_shortcuts = !self.show_shortcuts,
            Action::CloseShortcuts => self.show_shortcuts = false,
            Action::OpenLyricsPanel => {
                if let Some(song) = &state.current {
                    self.show_shortcuts = false;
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

    fn open_export_panel(&mut self, song: SongInfo, next: Option<SongInfo>, elapsed: Duration) {
        let lyrics = self.song_lyrics(&song);
        let audio_found = song
            .local_path(self.config.music_dir.as_deref())
            .is_some_and(|path| path.is_file());
        self.export_panel = Some(ExportPanel::new(
            song,
            next,
            lyrics,
            elapsed,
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

    fn show_export_panel(&mut self, ctx: &egui::Context, theme: &PanelTheme, elapsed: Duration) {
        let Some(mut panel) = self.export_panel.take() else {
            return;
        };
        let lyrics = self.song_lyrics(panel.song());
        panel.refresh_lyrics(&lyrics, elapsed);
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

    fn show_lyrics_panel(&mut self, ctx: &egui::Context, theme: &PanelTheme, state: &PlayerState) {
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
            elapsed: playing.then(|| state.elapsed()),
            dock_right,
            lyrics_visible: self.lyrics_enabled,
            playing: state.state == PlayState::Playing,
        };
        let out = panel.show(ctx, theme, &self.material(), &env);
        for toast in out.toasts {
            self.toasts.push(toast);
        }
        for cmd in out.commands {
            self.player.send(cmd);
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
                    n => format!("and {} more · click to open the folder", n - 1),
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
                    "Exporting {}{step} · {:.0}%",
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

    fn draw_layout(&self, ui: &mut egui::Ui, state: &PlayerState, lyrics: &SongLyrics) {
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
        let cmd = (self.layout.draw)(ui, &view);
        // The panels' backdrops and the shortcuts overlay block clicks; this guards against any
        // that slip through.
        let covered =
            self.export_panel.is_some() || self.lyrics_panel.is_some() || self.show_shortcuts;
        if let Some(cmd) = cmd.filter(|_| !covered) {
            self.player.send(cmd);
        }
    }

    fn debug_window(&mut self, ctx: &egui::Context, state: &PlayerState, lyrics: &LyricsState) {
        let size = ctx.content_rect().size();
        let fps = ctx.input(|i| {
            if i.stable_dt > 0.0 {
                1.0 / i.stable_dt
            } else {
                0.0
            }
        });
        let mut open = self.show_debug;
        egui::Window::new("Debug").open(&mut open).show(ctx, |ui| {
            ui.heading("Window");
            ui.label(format!("Size: {:.0} x {:.0}", size.x, size.y));
            ui.label(format!("Fullscreen: {}", self.fullscreen));
            ui.label(format!("Frame rate: {fps:.0} fps"));
            ui.label(format!("Layout: {:?}", self.layout));
            ui.label(format!("Display font: {}", self.text.font.name()));
            let found = match lyrics {
                _ if !self.lyrics_enabled => "off".to_owned(),
                LyricsState::Loading => "searching".to_owned(),
                LyricsState::NotFound => "not found".to_owned(),
                LyricsState::Found(l) => match l.as_ref() {
                    Lyrics::Synced(lines) => format!("{} synced lines", lines.len()),
                    Lyrics::Plain(lines) => format!("{} plain lines", lines.len()),
                },
            };
            ui.label(format!("Lyrics: {found}"));

            ui.heading("Player");
            ui.label(format!(
                "Following: {}",
                state.source.as_deref().unwrap_or("nothing")
            ));
            ui.label(format!(
                "Source: {:?}{}",
                self.config.source,
                match (&self.config.mpris_player, self.config.source) {
                    (Some(pin), Source::Auto | Source::Mpris) => format!(", MPRIS player {pin:?}"),
                    _ => String::new(),
                }
            ));
            if self.config.source != Source::Mpris {
                ui.label(format!(
                    "MPD: {}:{}",
                    self.config.mpd_host, self.config.mpd_port
                ));
            }
            if let Some(dir) = &self.config.music_dir {
                ui.label(format!("Music dir: {}", dir.display()));
            }
            ui.label(format!(
                "Online lyrics: {}",
                if self.config.lyrics_online {
                    "on"
                } else {
                    "off"
                }
            ));
            ui.label(format!(
                "State: {:?}, queue: {}",
                state.state, state.queue_len
            ));
            if let Some(song) = &state.current {
                ui.label(format!("Album: {}", song.album));
                ui.label(format!("File: {}", song.file));
            }
            if let Some(art) = self.art.current() {
                ui.label(format!("Art: {}", art.song_file));
            }
            let (mut random, mut repeat) = (state.random, state.repeat);
            if ui.checkbox(&mut random, "Random").changed() {
                self.player.send(Command::ToggleRandom);
            }
            if ui.checkbox(&mut repeat, "Repeat").changed() {
                self.player.send(Command::ToggleRepeat);
            }
        });
        self.show_debug &= open;
    }
}

impl eframe::App for App {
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

        egui::CentralPanel::no_frame().show(ui, |ui| self.draw_layout(ui, &state, &lyrics));
        // Clicking the overlay closes it.
        let theme = self.panel_theme(&ctx);
        if ui::shortcuts::draw(&ctx, self.show_shortcuts, &theme, &self.material()) {
            self.show_shortcuts = false;
        }

        if self.show_debug {
            self.debug_window(&ctx, &state, &lyrics.state);
        }

        self.show_export_panel(&ctx, &theme, state.elapsed());
        self.show_lyrics_panel(&ctx, &theme, &state);
        self.poll_exports(&ctx);
        let progress = self.export_progress();
        if self.toasts.show(&ctx, &theme, progress.as_ref()) {
            if let Some(job) = &self.export_job {
                job.cancel();
            }
        }

        let now = Instant::now();
        let fading = self.art.fade() < 1.0
            || self.colour_source.switch(now).is_some()
            || self.theme_switch.blend(now).is_some();
        let overlays = self.export_panel.is_some()
            || self.lyrics_panel.is_some()
            || self.show_shortcuts
            || progress.is_some()
            || !self.toasts.is_empty();
        // The moving backdrop keeps flowing while paused.
        let moving = self.motion && self.layout.animated_backdrop;
        if state.state == PlayState::Playing || fading || overlays || moving {
            ctx.request_repaint_after(PLAYING_FRAME);
        } else {
            ctx.request_repaint_after(IDLE_TICK);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::slice;

    use super::*;
    use crate::config::TextSizes;
    use crate::player::Origin;
    use crate::ui::shortcuts::Input;

    const NONE: Open = Open {
        export: false,
        lyrics: false,
        shortcuts: false,
        syncing: false,
        typing: false,
    };
    const EXPORT: Open = Open {
        export: true,
        ..NONE
    };
    const SHORTCUTS: Open = Open {
        shortcuts: true,
        ..NONE
    };
    const LYRICS: Open = Open {
        lyrics: true,
        ..NONE
    };

    fn act(key: Key, open: Open) -> Option<Action> {
        key_action(Press::key(key), open)
    }

    #[test]
    fn panel_blocks_app_keys() {
        for key in [
            Key::Space,
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::Q,
            Key::L,
            Key::H,
            Key::Y,
            Key::T,
            Key::B,
            Key::A,
            Key::K,
            Key::S,
            Key::J,
            Key::O,
            Key::U,
            Key::D,
            Key::C,
            Key::F,
            Key::OpenBracket,
            Key::CloseBracket,
        ] {
            assert_eq!(act(key, EXPORT), None, "{key:?}");
            assert_eq!(act(key, LYRICS), None, "{key:?}");
            assert!(act(key, NONE).is_some(), "{key:?}");
        }
        for key in [Key::Comma, Key::Period] {
            let press = Press::shift(key);
            assert_eq!(key_action(press, EXPORT), None, "{key:?}");
            assert_eq!(key_action(press, LYRICS), None, "{key:?}");
            assert!(key_action(press, NONE).is_some(), "{key:?}");
        }
    }

    #[test]
    fn arrows_seek_and_shifted_comma_and_period_change_track() {
        assert_eq!(act(Key::ArrowLeft, NONE), Some(Action::SeekBack));
        assert_eq!(act(Key::ArrowRight, NONE), Some(Action::SeekForward));
        assert_eq!(act(Key::ArrowLeft, SHORTCUTS), Some(Action::SeekBack));
        assert_eq!(
            key_action(Press::shift(Key::Comma), NONE),
            Some(Action::Previous)
        );
        assert_eq!(
            key_action(Press::shift(Key::Period), NONE),
            Some(Action::Next)
        );
        assert_eq!(
            key_action(Press::shift(Key::Period), SHORTCUTS),
            Some(Action::Next)
        );
        // Without Shift, , and . do nothing.
        assert_eq!(act(Key::Comma, NONE), None);
        assert_eq!(act(Key::Period, NONE), None);
    }

    #[test]
    fn typed_angle_brackets_stand_for_shifted_comma_and_period() {
        let key = |key, shift, repeat| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: if shift {
                Modifiers::SHIFT
            } else {
                Modifiers::NONE
            },
        };
        let text = |t: &str| Event::Text(t.into());
        // The key event and the text it types make one press.
        assert_eq!(
            presses(&[key(Key::Comma, true, false), text("<")]),
            [Press::shift(Key::Comma)]
        );
        assert_eq!(
            presses(&[key(Key::Period, true, false), text(">")]),
            [Press::shift(Key::Period)]
        );
        // Text alone, for layouts whose < and > keys egui does not report as Comma or Period.
        assert_eq!(presses(&[text("<")]), [Press::shift(Key::Comma)]);
        assert_eq!(presses(&[text(">")]), [Press::shift(Key::Period)]);
        // A held key repeats neither as a key nor as text.
        assert!(presses(&[key(Key::Comma, true, true), text("<")]).is_empty());
        // Other text is no press.
        assert!(presses(&[text(","), text("a")]).is_empty());
        assert_eq!(
            presses(&[key(Key::Slash, true, false), text("?")]),
            [Press::shift(Key::Questionmark)]
        );
    }

    #[test]
    fn escape_and_e_depend_on_panel() {
        assert_eq!(act(Key::Escape, NONE), Some(Action::Quit));
        assert_eq!(act(Key::Escape, EXPORT), Some(Action::CloseExport));
        assert_eq!(act(Key::E, NONE), Some(Action::OpenExport));
        assert_eq!(act(Key::E, EXPORT), Some(Action::CloseExport));
        assert_eq!(act(Key::F11, EXPORT), Some(Action::Fullscreen));
        assert_eq!(act(Key::A, NONE), Some(Action::ArtistBackground));
        assert_eq!(act(Key::K, NONE), Some(Action::Tint));
        assert_eq!(act(Key::S, NONE), Some(Action::SkipButtons));
        assert_eq!(act(Key::K, EXPORT), None);
        assert_eq!(act(Key::S, EXPORT), None);
        assert_eq!(act(Key::J, NONE), Some(Action::LyricsAlign));
        assert_eq!(act(Key::J, EXPORT), None);
        assert_eq!(act(Key::O, NONE), Some(Action::LyricsFlow));
        assert_eq!(act(Key::O, EXPORT), None);
        assert_eq!(act(Key::Z, NONE), None);
    }

    #[test]
    fn u_cycles_the_display_font() {
        let shift_u = Press::shift(Key::U);
        assert_eq!(act(Key::U, NONE), Some(Action::DisplayFont));
        assert_eq!(key_action(shift_u, NONE), Some(Action::DisplayFontBack));
        // It works over the shortcuts overlay, like the other display keys.
        assert_eq!(act(Key::U, SHORTCUTS), Some(Action::DisplayFont));
        assert_eq!(
            key_action(shift_u, SHORTCUTS),
            Some(Action::DisplayFontBack)
        );
        // The panels keep it from the layout, and typing never triggers it.
        let typing = Open {
            typing: true,
            ..LYRICS
        };
        let syncing = Open {
            syncing: true,
            ..LYRICS
        };
        for open in [EXPORT, LYRICS, typing, syncing] {
            assert_eq!(act(Key::U, open), None, "{open:?}");
            assert_eq!(key_action(shift_u, open), None, "{open:?}");
        }
    }

    #[test]
    fn shift_y_opens_the_lyrics_manager_and_y_toggles_lyrics() {
        let shift_y = Press::shift(Key::Y);
        assert_eq!(act(Key::Y, NONE), Some(Action::Lyrics));
        assert_eq!(key_action(shift_y, NONE), Some(Action::OpenLyricsPanel));
        assert_eq!(
            key_action(shift_y, SHORTCUTS),
            Some(Action::OpenLyricsPanel)
        );
        assert_eq!(key_action(shift_y, EXPORT), None);
        assert_eq!(key_action(shift_y, LYRICS), Some(Action::CloseLyricsPanel));
        assert_eq!(act(Key::Y, LYRICS), None);
        // Shift does not matter for the other letters.
        assert_eq!(key_action(Press::shift(Key::L), NONE), Some(Action::Layout));
        assert_eq!(
            key_action(Press::shift(Key::H), NONE),
            Some(Action::LayoutBack)
        );
    }

    #[test]
    fn lyrics_manager_keys() {
        assert_eq!(act(Key::Escape, LYRICS), Some(Action::CloseLyricsPanel));
        assert_eq!(act(Key::F11, LYRICS), Some(Action::Fullscreen));
        assert_eq!(act(Key::E, LYRICS), None);
        assert_eq!(act(Key::Questionmark, LYRICS), None);
        // Typing in a text field triggers nothing, not even Escape or Shift+Y.
        let typing = Open {
            typing: true,
            ..LYRICS
        };
        for key in [Key::Escape, Key::Space, Key::Q, Key::E, Key::F11, Key::Y] {
            assert_eq!(act(key, typing), None, "{key:?}");
        }
        assert_eq!(key_action(Press::shift(Key::Y), typing), None);
    }

    #[test]
    fn lyrics_manager_takes_its_playback_keys() {
        use egui::Modifiers;
        use lyrics_panel::{playback_key, PlaybackKey};
        let typing = Open {
            typing: true,
            ..LYRICS
        };
        // Neither the app's seeking nor its play / pause act while the panel is open; the
        // panel seeks and plays or pauses instead.
        for key in [Key::ArrowLeft, Key::ArrowRight, Key::P] {
            assert_eq!(act(key, LYRICS), None, "{key:?}");
            assert_eq!(act(key, typing), None, "{key:?}");
            assert!(
                playback_key(key, Modifiers::NONE, false).is_some(),
                "{key:?}"
            );
            assert!(playback_key(key, Modifiers::ALT, true).is_some(), "{key:?}");
            assert_eq!(playback_key(key, Modifiers::NONE, true), None, "{key:?}");
        }
        assert_eq!(
            playback_key(Key::P, Modifiers::NONE, false),
            Some(PlaybackKey::TogglePause)
        );
        assert_eq!(act(Key::Escape, LYRICS), Some(Action::CloseLyricsPanel));
        assert_eq!(act(Key::F11, LYRICS), Some(Action::Fullscreen));
        assert_eq!(
            key_action(Press::shift(Key::Y), LYRICS),
            Some(Action::CloseLyricsPanel)
        );
    }

    #[test]
    fn sync_view_keeps_its_keys() {
        let syncing = Open {
            syncing: true,
            ..LYRICS
        };
        // The view's own keys, Escape included, reach no app action.
        for key in [
            Key::Space,
            Key::Enter,
            Key::Backspace,
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::ArrowUp,
            Key::ArrowDown,
            Key::J,
            Key::K,
            Key::P,
            Key::G,
            Key::Escape,
        ] {
            assert_eq!(act(key, syncing), None, "{key:?}");
            assert!(lyrics_panel::sync_key(key).is_some(), "{key:?}");
        }
        assert_eq!(act(Key::F11, syncing), Some(Action::Fullscreen));
        assert_eq!(
            key_action(Press::shift(Key::Y), syncing),
            Some(Action::CloseLyricsPanel)
        );
        assert_eq!(lyrics_panel::sync_key(Key::Q), None);
    }

    #[test]
    fn shortcuts_overlay_keys() {
        assert_eq!(act(Key::Questionmark, NONE), Some(Action::Shortcuts));
        assert_eq!(act(Key::Questionmark, SHORTCUTS), Some(Action::Shortcuts));
        assert_eq!(act(Key::Questionmark, EXPORT), None);
        assert_eq!(act(Key::Escape, SHORTCUTS), Some(Action::CloseShortcuts));
        assert_eq!(act(Key::Q, SHORTCUTS), Some(Action::Quit));
        let both = Open {
            export: true,
            ..SHORTCUTS
        };
        assert_eq!(act(Key::Escape, both), Some(Action::CloseExport));
        assert_eq!(act(Key::L, SHORTCUTS), Some(Action::Layout));
        assert_eq!(act(Key::H, SHORTCUTS), Some(Action::LayoutBack));
        assert_eq!(act(Key::H, EXPORT), None);
    }

    #[test]
    fn shift_slash_is_a_question_mark() {
        let shift = Modifiers::SHIFT;
        assert_eq!(pressed_key(Key::Slash, shift), Key::Questionmark);
        assert_eq!(pressed_key(Key::Slash, Modifiers::NONE), Key::Slash);
        assert_eq!(pressed_key(Key::Questionmark, shift), Key::Questionmark);
        assert_eq!(pressed_key(Key::H, shift), Key::H);
    }

    #[test]
    fn shortcuts_overlay_lists_every_key() {
        let inputs: Vec<Input> = ui::shortcuts::SHORTCUTS
            .iter()
            .flat_map(|sc| sc.inputs)
            .copied()
            .collect();
        let states = [NONE, SHORTCUTS, EXPORT, LYRICS];
        for &key in Key::ALL {
            let mapped = states.iter().any(|&open| act(key, open).is_some());
            assert_eq!(mapped, inputs.contains(&Input::Key(key)), "{key:?}");
            // A Shift combination is listed when it does something other than the key alone.
            let shifted = states
                .iter()
                .any(|&open| key_action(Press::shift(key), open) != act(key, open));
            assert_eq!(
                shifted,
                inputs.contains(&Input::Shift(key)),
                "Shift+{key:?}"
            );
        }
    }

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
