//! Dialog for choosing a clip range, look and formats to export, plus the range rules behind it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use egui::emath::GuiRounding;
use egui::epaint::CornerRadius;
use egui::text::LayoutJob;
use egui::{
    Align, Align2, Color32, CursorIcon, Frame, Id, Modal, Pos2, Rect, Response, RichText,
    ScrollArea, Sense, Stroke, Ui, Vec2,
};
use encore::genius::Page;
use encore::lyrics::{LyricLine, Lyrics, LyricsState, SongKey};

use super::fonts::TextLook;
use super::kit::{
    self, body_font, button, card, chip, control_font, heading, hit, muted, row_label, segmented,
    segmented_width, setting_row, settings, small_font, switch_row, title_font, Emphasis, Icon,
    Material, Setting, ACTION_HEIGHT, CONTROL_HEIGHT, CONTROL_RADIUS, GAP_L, GAP_M, GAP_S, GAP_XL,
};
use super::panel_theme::PanelTheme;
use super::{with_alpha, SongLyrics};
use crate::art;
use crate::config::{LyricsAlign, LyricsFlow, LyricsWriting};
use crate::export::{Aspect, ExportRequest, Quality};
use crate::layout::{Layout, LayoutSpec};
use crate::player::SongInfo;

/// Longest clip that can be exported.
pub const MAX_CLIP: Duration = Duration::from_secs(180);
/// Clips longer than this get a warning.
pub const LONG_CLIP: Duration = Duration::from_secs(90);
/// Shortest range the range slider and the nudge buttons leave.
pub const MIN_CLIP: Duration = Duration::from_millis(500);
/// Lead-in before the first picked line.
const LEAD_IN: Duration = Duration::from_millis(500);
/// Step of the start and end nudge buttons, and with Shift held.
const NUDGE: Duration = Duration::from_millis(500);
const NUDGE_SHIFT: Duration = Duration::from_secs(5);
/// Clip length after the last line when nothing follows it and the song length is unknown.
const LAST_LINE_TAIL: Duration = Duration::from_secs(5);
/// Clip length when only one end of the range is known.
const DEFAULT_CLIP: Duration = Duration::from_secs(15);
pub const EXPORT_FPS: u32 = 30;

/// Wide enough for the styles to fit on one line.
const PANEL_WIDTH: f32 = 1136.0;
const MIN_WIDTH: f32 = 300.0;
/// Least room between the dialog's contents and both sides of the window together.
const WINDOW_ROOM: f32 = 80.0;
/// Panels narrower than this stack the two columns.
const TWO_COLUMNS: f32 = 800.0;
/// Share of the width taken by the clip column, and the least it needs.
const CLIP_SHARE: f32 = 0.43;
const MIN_CLIP_COLUMN: f32 = 360.0;
const LIST_HEIGHT: f32 = 290.0;
/// Room at both sides together of the message in place of the list.
const MESSAGE_ROOM: f32 = 64.0;
/// Gap between the notes below the output settings.
const NOTE_GAP: f32 = 4.0;
/// Room at the sides of a lyric line, and above and below it.
const LINE_PAD: Vec2 = Vec2::new(12.0, 6.0);
const TIME_COLUMN: f32 = 48.0;
/// Puts a lyric line's time, in smaller type, on the baseline of its text.
const TIME_NUDGE: f32 = 1.0;
/// Width of the start and end times.
const VALUE_WIDTH: f32 = 70.0;
/// The range slider's height, the middle of its bar, the bar's thickness, and the ends of the
/// lyric lines' ticks below its middle.
const SLIDER_HEIGHT: f32 = 34.0;
const SLIDER_MIDDLE: f32 = 13.0;
const SLIDER_TRACK: f32 = 4.0;
const SLIDER_TICKS: [f32; 2] = [8.0, 13.0];
/// Radius of the range slider's handles, and how close a press must be to grab one.
const HANDLE_RADIUS: f32 = 8.0;
const HANDLE_REACH: f32 = 14.0;
/// What the first of a card's settings moves up by, as its row has room above the label.
const ROW_SLACK: f32 = 8.0;
/// Opacity of the scrim over the layout.
const BACKDROP: f32 = 160.0 / 255.0;

const NO_ARTIST_IMAGE: &str = "No artist image for this artist.";

/// Clip range for lyric lines `first..=last`: from just before the first line to the start of
/// the line after the last one, the song end, or a few seconds past the last line.
pub fn range_for_lines(
    lines: &[LyricLine],
    first: usize,
    last: usize,
    song_duration: Option<Duration>,
) -> (Duration, Duration) {
    if lines.is_empty() {
        return (Duration::ZERO, song_duration.unwrap_or(LAST_LINE_TAIL));
    }
    let (first, last) = (first.min(last), first.max(last).min(lines.len() - 1));
    let first = first.min(last);
    let start = lines[first].time.saturating_sub(LEAD_IN);
    let end = match (lines.get(last + 1), song_duration) {
        (Some(next), _) => next.time,
        (None, Some(d)) => d,
        (None, None) => lines[last].time + LAST_LINE_TAIL,
    };
    let end = song_duration.map_or(end, |d| end.min(d));
    (start, end)
}

/// In and out points set while listening.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub start: Option<Duration>,
    pub end: Option<Duration>,
}

impl Marks {
    /// Clip range from the marks; a missing end is filled in with a default length.
    pub fn range(&self, song_duration: Option<Duration>) -> Option<(Duration, Duration)> {
        let clamp = |d: Duration| song_duration.map_or(d, |max| d.min(max));
        let (start, end) = match (self.start, self.end) {
            (Some(a), Some(b)) => (a.min(b), a.max(b)),
            (Some(a), None) => (a, a + DEFAULT_CLIP),
            (None, Some(b)) => (b.saturating_sub(DEFAULT_CLIP), b),
            (None, None) => return None,
        };
        Some((clamp(start), clamp(end)))
    }
}

/// Picked lyric lines: a click sets the anchor, the next click (or a shift-click) the other end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub other: usize,
    pub awaiting_end: bool,
}

impl Selection {
    pub fn bounds(&self) -> (usize, usize) {
        (self.anchor.min(self.other), self.anchor.max(self.other))
    }
}

/// Selection after clicking line `index`, with `extend` when shift is held.
pub fn select(prev: Option<Selection>, index: usize, extend: bool) -> Selection {
    match prev {
        Some(s) if extend || s.awaiting_end => Selection {
            anchor: s.anchor,
            other: index,
            awaiting_end: false,
        },
        _ => Selection {
            anchor: index,
            other: index,
            awaiting_end: true,
        },
    }
}

/// What a drag on the range slider moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grab {
    Start,
    End,
    /// The whole range, keeping its length.
    Middle,
}

/// The part of the range slider under `x`, given the handles' positions `start_x` and `end_x`:
/// a handle within `reach` (the nearer one when both are), the range between them, or nothing.
pub fn grab_at(x: f32, start_x: f32, end_x: f32, reach: f32) -> Option<Grab> {
    let (to_start, to_end) = ((x - start_x).abs(), (x - end_x).abs());
    if to_start <= reach || to_end <= reach {
        // Handles on top of each other: the start takes presses left of it, the end the rest.
        let start = to_start < to_end || (to_start == to_end && x < start_x);
        Some(if start { Grab::Start } else { Grab::End })
    } else if x > start_x && x < end_x {
        Some(Grab::Middle)
    } else {
        None
    }
}

/// What a press at `x` grabs: as [`grab_at`], or the nearer handle on the bare track.
pub fn pick_grab(x: f32, start_x: f32, end_x: f32, reach: f32) -> Grab {
    grab_at(x, start_x, end_x, reach).unwrap_or(if (x - start_x).abs() <= (x - end_x).abs() {
        Grab::Start
    } else {
        Grab::End
    })
}

/// The range `from` with `grab` moved by `delta` seconds, within a song of length `song`. The
/// handles stay at least [`MIN_CLIP`] and at most [`MAX_CLIP`] apart; moving the middle keeps
/// the length and stops at the ends of the song.
pub fn drag_range(
    from: (Duration, Duration),
    grab: Grab,
    delta: f64,
    song: Duration,
) -> (Duration, Duration) {
    let (start, end) = (from.0.as_secs_f64(), from.1.as_secs_f64());
    let (min, max, song) = (
        MIN_CLIP.as_secs_f64(),
        MAX_CLIP.as_secs_f64(),
        song.as_secs_f64(),
    );
    // The lower bound wins when the bounds cross.
    let fit = |v: f64, lo: f64, hi: f64| v.min(hi).max(lo);
    let (start, end) = match grab {
        Grab::Start => (fit(start + delta, (end - max).max(0.0), end - min), end),
        Grab::End => (
            start,
            fit(end + delta, start + min, (start + max).min(song)),
        ),
        Grab::Middle => {
            let len = end - start;
            let start = fit(start + delta, 0.0, song - len);
            (start, start + len)
        }
    };
    let at = |secs: f64| Duration::from_secs_f64(secs.max(0.0));
    (at(start), at(end))
}

/// Step of a nudge button, larger with Shift held.
pub fn nudge_step(shift: bool) -> Duration {
    if shift {
        NUDGE_SHIFT
    } else {
        NUDGE
    }
}

/// Whether a clip can be exported, and what to tell the user about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Ready,
    /// Exportable, but long.
    Long,
    Empty,
    TooLong,
    NoFormat,
}

impl Verdict {
    pub fn of(start: Duration, end: Duration, formats: usize) -> Self {
        let len = end.saturating_sub(start);
        if end <= start {
            Self::Empty
        } else if len > MAX_CLIP {
            Self::TooLong
        } else if formats == 0 {
            Self::NoFormat
        } else if len > LONG_CLIP {
            Self::Long
        } else {
            Self::Ready
        }
    }

    pub fn can_export(self) -> bool {
        matches!(self, Self::Ready | Self::Long)
    }

    fn message(self) -> Option<&'static str> {
        match self {
            Self::Ready => None,
            Self::Long => {
                Some("Long clip — exporting takes a while, and WhatsApp status stops at 90 s.")
            }
            Self::Empty => Some("The end must come after the start."),
            Self::TooLong => Some("Clips are limited to 3 minutes."),
            Self::NoFormat => Some("Pick at least one size."),
        }
    }
}

/// Formats a song position as `m:ss.t`.
pub fn fmt_precise(d: Duration) -> String {
    let tenths = (d.as_millis() + 50) / 100;
    let secs = tenths / 10;
    format!("{}:{:02}.{}", secs / 60, secs % 60, tenths % 10)
}

pub enum PanelResult {
    Open,
    Close,
    Export(Box<ExportRequest>),
}

/// The display's live settings, which the panel starts from.
pub struct LiveLook {
    pub layout: Layout,
    pub motion: bool,
    /// The artist background setting of each layout.
    pub artist_bg: HashMap<Layout, bool>,
    /// The lyric alignment of each layout.
    pub lyrics_align: HashMap<Layout, LyricsAlign>,
    pub tint: bool,
    pub skip_buttons: bool,
    pub lyrics_flow: LyricsFlow,
    pub lyrics_writing: LyricsWriting,
    /// The fonts and text sizes the clip's text is set in.
    pub text: TextLook,
}

/// What is known about the Genius notes for the panel's song and lyrics.
#[derive(Clone, Debug, PartialEq)]
pub enum SongNotes {
    /// The answer, or the page made from it, is still to come.
    Awaited,
    /// The page, which can be without texts.
    Page(Arc<Page>),
    Nothing,
    /// Nothing is looked up without a token.
    NoToken,
}

/// A drag on the range slider: what it holds, the range and the pointer's song position when
/// it started.
#[derive(Clone, Copy, Debug)]
struct Drag {
    grab: Grab,
    from: (Duration, Duration),
    pointer: f64,
}

/// Why a setting cannot be used in the style `layout`: that it has no `what`, and which styles
/// have, e.g. "The Vibrant style has no lyrics flow. Encore Classic and Blend do."
fn lacks(layout: Layout, what: &str, has: fn(&LayoutSpec) -> bool) -> String {
    let names: Vec<_> = Layout::all().filter(|l| has(l)).map(|l| l.name).collect();
    let others = match names.as_slice() {
        [] => String::new(),
        [one] => format!(" {one} does."),
        [first @ .., last] => format!(" {} and {last} do.", first.join(", ")),
    };
    format!("The {} style has no {what}.{others}", layout.name)
}

/// The row of a setting whose `options` exclude each other. Returns the one that is clicked.
fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    t: &PanelTheme,
    setting: &Setting<'_>,
    options: &[(T, &str)],
    chosen: T,
) -> Option<T> {
    let names: Vec<&str> = options.iter().map(|(_, name)| *name).collect();
    let selected = options.iter().position(|(option, _)| *option == chosen);
    let width = segmented_width(ui, t, &names);
    let enabled = setting.blocked.is_none();
    let segments = setting_row(ui, t, setting, width, |ui| {
        segmented(ui, t, &names, selected.unwrap_or(0), enabled)
    });
    let clicked = segments.iter().position(|segment| segment.clicked());
    clicked.map(|i| options[i].0)
}

/// The alignment of `layout` in `live`, else the layout's own default.
fn align_of(live: &HashMap<Layout, LyricsAlign>, layout: Layout) -> LyricsAlign {
    live.get(&layout).copied().unwrap_or(layout.lyrics_align)
}

pub struct ExportPanel {
    song: SongInfo,
    next: Option<SongInfo>,
    lyrics: SongLyrics,
    selection: Option<Selection>,
    start: Duration,
    end: Duration,
    /// Length the range slider spans: the song, or a stretch past the range when unknown.
    span: Duration,
    drag: Option<Drag>,
    with_audio: bool,
    audio_found: bool,
    layout: Layout,
    motion: bool,
    /// The live artist background setting of each layout, applied when a style is picked.
    artist_bg_live: HashMap<Layout, bool>,
    /// The live lyric alignment of each layout, applied when a style is picked.
    lyrics_align_live: HashMap<Layout, LyricsAlign>,
    artist_bg: bool,
    has_artist_image: bool,
    tint: bool,
    skip_buttons: bool,
    lyrics_align: LyricsAlign,
    lyrics_flow: LyricsFlow,
    lyrics_writing: LyricsWriting,
    text: TextLook,
    notes: SongNotes,
    /// Whether the clip is to have the notes when it can.
    notes_on: bool,
    scroll_to: Option<usize>,
    /// Height added to the list of lines so that both columns end together, as the settings
    /// column of the last frame asked for.
    list_extra: f32,
    /// Colours of the frame being drawn.
    theme: PanelTheme,
}

impl ExportPanel {
    /// Opens on the marked range if there is one, else on the active lyric line, else on a
    /// stretch starting at `elapsed`, with the look of `live` and the artist background as it
    /// is for that layout.
    pub fn new(
        song: SongInfo,
        next: Option<SongInfo>,
        lyrics: SongLyrics,
        elapsed: Duration,
        marks: Marks,
        audio_found: bool,
        live: LiveLook,
    ) -> Self {
        let mut panel = Self {
            has_artist_image: art::has_artist_image(&song.artist),
            artist_bg: live.artist_bg.get(&live.layout).copied().unwrap_or(false),
            artist_bg_live: live.artist_bg,
            song,
            next,
            lyrics: SongLyrics {
                state: LyricsState::Loading,
                singers: None,
            },
            selection: None,
            start: Duration::ZERO,
            end: Duration::ZERO,
            span: Duration::ZERO,
            drag: None,
            with_audio: true,
            audio_found,
            layout: live.layout,
            motion: live.motion,
            tint: live.tint,
            skip_buttons: live.skip_buttons,
            lyrics_align: align_of(&live.lyrics_align, live.layout),
            lyrics_align_live: live.lyrics_align,
            lyrics_flow: live.lyrics_flow,
            lyrics_writing: live.lyrics_writing,
            text: live.text,
            notes: SongNotes::Awaited,
            notes_on: true,
            scroll_to: None,
            list_extra: 0.0,
            theme: PanelTheme::default(),
        };
        if let Some((start, end)) = marks.range(panel.song.duration) {
            panel.start = start;
            panel.end = end;
            panel.lyrics = lyrics;
            panel.scroll_to = panel
                .synced()
                .and_then(|lines| lines.partition_point(|l| l.time <= start).checked_sub(1));
        } else {
            let start = Duration::from_millis(elapsed.as_millis() as u64 / 500 * 500);
            panel.start = start;
            panel.end = panel
                .song
                .duration
                .map_or(start + DEFAULT_CLIP, |d| (start + DEFAULT_CLIP).min(d));
            panel.set_lyrics(lyrics, elapsed);
        }
        panel.span = panel
            .song
            .duration
            .filter(|d| !d.is_zero())
            .unwrap_or(panel.end + MAX_CLIP);
        panel
    }

    pub fn song(&self) -> &SongInfo {
        &self.song
    }

    /// Takes lyrics that finished loading after the panel opened, with their performers.
    pub fn refresh_lyrics(&mut self, lyrics: &SongLyrics, elapsed: Duration) {
        let loading = |lyrics: &SongLyrics| matches!(lyrics.state, LyricsState::Loading);
        if loading(&self.lyrics) && !loading(lyrics) {
            self.set_lyrics(lyrics.clone(), elapsed);
        }
    }

    /// The lyrics the clip draws.
    pub fn lyrics(&self) -> &LyricsState {
        &self.lyrics.state
    }

    /// Takes what is known by now about the notes for [`Self::song`] and [`Self::lyrics`]. Once
    /// there are texts, they stay.
    pub fn refresh_notes(&mut self, notes: SongNotes) {
        if self.page().is_none() {
            self.notes = notes;
        }
    }

    /// The song to look up on Genius: the panel's, when its clip in one of `formats` is to have
    /// the notes.
    pub fn song_to_look_up(&self, formats: &[Aspect]) -> Option<SongKey> {
        let wanted = self.notes_on && self.layout.shows_notes && self.has_room_for_notes(formats);
        wanted.then(|| self.song.lyrics_key())
    }

    /// Whether one of the clips has the shape that shows notes.
    fn has_room_for_notes(&self, formats: &[Aspect]) -> bool {
        self.layout.formats(formats).contains(&Aspect::Landscape)
    }

    /// The song's page, if it has any texts.
    fn page(&self) -> Option<&Arc<Page>> {
        match &self.notes {
            SongNotes::Page(page) if !page.is_empty() => Some(page),
            _ => None,
        }
    }

    /// Why the clip cannot have the notes that its style shows, or `None` when it can.
    fn without_notes(&self, formats: &[Aspect]) -> Option<&'static str> {
        let reason = match &self.notes {
            SongNotes::NoToken => "Genius notes need an access token.",
            _ if !self.has_room_for_notes(formats) => "Genius notes: 16:9 only.",
            SongNotes::Awaited => "Genius notes are still being looked up.",
            _ if self.page().is_none() => "Genius has given no notes for this song.",
            _ => return None,
        };
        Some(reason)
    }

    /// Whether the clip can have the notes.
    fn can_have_notes(&self, formats: &[Aspect]) -> bool {
        self.layout.shows_notes && self.without_notes(formats).is_none()
    }

    fn set_lyrics(&mut self, lyrics: SongLyrics, elapsed: Duration) {
        self.lyrics = lyrics;
        if let LyricsState::Found(l) = &self.lyrics.state {
            if let Some(i) = l.current_line(elapsed) {
                self.pick(i, false);
                self.scroll_to = Some(i);
            }
        }
    }

    fn synced(&self) -> Option<&[LyricLine]> {
        match &self.lyrics.state {
            LyricsState::Found(l) => match l.as_ref() {
                Lyrics::Synced(lines) if !lines.is_empty() => Some(lines),
                _ => None,
            },
            _ => None,
        }
    }

    fn pick(&mut self, index: usize, extend: bool) {
        let sel = select(self.selection, index, extend);
        self.selection = Some(sel);
        if let Some(lines) = self.synced() {
            let (a, b) = sel.bounds();
            (self.start, self.end) = range_for_lines(lines, a, b, self.song.duration);
        }
    }

    /// Sets the range from the slider or a nudge; the next line click starts a new selection.
    fn set_range(&mut self, range: (Duration, Duration)) {
        if range != (self.start, self.end) {
            (self.start, self.end) = range;
            self.selection = None;
        }
    }

    fn request(&self, formats: &[Aspect], quality: Quality) -> ExportRequest {
        ExportRequest {
            song: self.song.clone(),
            next: self.next.clone(),
            lyrics: self.lyrics.state.clone(),
            singers: self.lyrics.singers.clone(),
            notes: self
                .page()
                .filter(|_| self.notes_on && self.can_have_notes(formats))
                .cloned(),
            start: self.start,
            end: self.end,
            formats: self.layout.formats(formats),
            with_audio: self.with_audio,
            fps: EXPORT_FPS,
            layout: self.layout,
            motion: self.motion,
            artist_bg: self.artist_bg && self.can_use_artist_image(),
            tint: self.tint,
            skip_buttons: self.skip_buttons,
            lyrics_align: self.lyrics_align,
            lyrics_flow: self.lyrics_flow,
            lyrics_writing: self.lyrics_writing,
            text: self.text.clone(),
            quality,
        }
    }

    /// Whether the chosen style can have the artist image as its background.
    fn can_use_artist_image(&self) -> bool {
        self.layout.artist_image && self.has_artist_image
    }

    /// Rough size of all files the export writes at `quality`.
    fn estimate_bytes(&self, formats: &[Aspect], quality: Quality) -> u64 {
        let secs = self.end.saturating_sub(self.start).as_secs_f64();
        let audio = self.with_audio && self.audio_found;
        self.layout
            .formats(formats)
            .iter()
            .map(|a| quality.estimate_bytes(a.size(), secs, audio))
            .sum()
    }

    /// Draws the dialog over everything else in the colours of `theme`, on a base made of
    /// `material`; `formats` and `quality` are the session's choices.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        theme: &PanelTheme,
        material: &Material<'_>,
        formats: &mut Vec<Aspect>,
        quality: &mut Quality,
    ) -> PanelResult {
        self.theme = *theme;
        theme.scope(ctx, || self.show_modal(ctx, material, formats, quality))
    }

    fn show_modal(
        &mut self,
        ctx: &egui::Context,
        material: &Material<'_>,
        formats: &mut Vec<Aspect>,
        quality: &mut Quality,
    ) -> PanelResult {
        let t = self.theme;
        let modal = Modal::new(Id::unique("export-panel"))
            .frame(Frame::NONE)
            .backdrop_color(with_alpha(t.scrim, BACKDROP))
            .show(ctx, |ui| {
                kit::window(ui, &t, material, |ui| {
                    let width = t
                        .px(PANEL_WIDTH)
                        .min(ctx.content_rect().width() - t.px(WINDOW_ROOM))
                        .max(t.px(MIN_WIDTH))
                        .round_ui();
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing = Vec2::new(t.px(GAP_S), 0.0);
                    self.contents(ui, formats, quality)
                })
            });
        if modal.should_close() {
            return PanelResult::Close;
        }
        modal.inner
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        formats: &mut Vec<Aspect>,
        quality: &mut Quality,
    ) -> PanelResult {
        let t = self.theme;
        self.header(ui);
        ui.add_space(t.px(GAP_L));
        let width = ui.available_width();
        if width < t.px(TWO_COLUMNS) {
            self.list_extra = 0.0;
            self.clip_card(ui);
            ui.add_space(t.px(GAP_M));
            return self.settings_column(ui, formats, quality, None);
        }

        let gap = t.px(GAP_L);
        let clip_width = ((width - gap) * CLIP_SHARE)
            .max(t.px(MIN_CLIP_COLUMN))
            .round();
        let settings_width = width - clip_width - gap;
        let mut result = PanelResult::Open;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let clip = ui
                .vertical(|ui| {
                    ui.set_width(clip_width);
                    self.clip_card(ui);
                })
                .response
                .rect;
            let bottom = clip.bottom() - self.list_extra;
            let settings = ui
                .vertical(|ui| {
                    ui.set_width(settings_width);
                    result = self.settings_column(ui, formats, quality, Some(bottom));
                })
                .response
                .rect;
            self.list_extra = (settings.bottom() - bottom).max(0.0);
        });
        result
    }

    /// "Export clip", then the song's title and artist.
    fn header(&self, ui: &mut Ui) {
        let t = &self.theme;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Export clip")
                    .font(title_font(t))
                    .color(t.heading),
            );
            let name: Vec<&str> = [&self.song.title, &self.song.artist]
                .into_iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            if !name.is_empty() {
                let text = format!("·  {}", name.join("  ·  "));
                ui.add(egui::Label::new(muted(t, &text, body_font(t))).truncate());
            }
        });
    }

    /// The look and output cards and the buttons. With `bottom`, the output card stretches so
    /// the buttons end there.
    fn settings_column(
        &mut self,
        ui: &mut Ui,
        formats: &mut Vec<Aspect>,
        quality: &mut Quality,
        bottom: Option<f32>,
    ) -> PanelResult {
        let t = self.theme;
        let mut result = PanelResult::Open;
        let gap = t.px(GAP_M);
        self.look_card(ui, formats);
        ui.add_space(gap);
        let verdict = Verdict::of(self.start, self.end, self.layout.formats(formats).len());
        let output_bottom = bottom.map(|b| b - t.px(ACTION_HEIGHT) - gap);
        self.output_card(ui, formats, quality, verdict, output_bottom);
        ui.add_space(gap);
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let can = verdict.can_export();
            if button(ui, &t, Emphasis::Primary, None, "Export", can).clicked() {
                result = PanelResult::Export(Box::new(self.request(formats, *quality)));
            }
            if button(ui, &t, Emphasis::Secondary, None, "Cancel", true).clicked() {
                result = PanelResult::Close;
            }
        });
        result
    }

    fn clip_card(&mut self, ui: &mut Ui) {
        let t = self.theme;
        card(ui, &t, None, |ui| {
            heading(ui, &t, "Clip");
            self.line_list(ui);
            self.range_slider(ui);
            self.range_rows(ui);
        });
    }

    fn look_card(&mut self, ui: &mut Ui, formats: &mut Vec<Aspect>) {
        let t = self.theme;
        card(ui, &t, None, |ui| {
            heading(ui, &t, "Look");
            ui.add_space(-t.px(ROW_SLACK));
            settings(ui, |ui| {
                self.choices(ui, formats);
            });
            self.switches(ui, formats);
        });
    }

    /// The style, the sizes, and where the lyrics are and how they come.
    fn choices(&mut self, ui: &mut Ui, formats: &mut Vec<Aspect>) {
        let t = self.theme;
        let styles: Vec<_> = Layout::all().map(|l| (l, l.name)).collect();
        let setting = Setting::compact(Icon::Style, "Style");
        if let Some(layout) = choice(ui, &t, &setting, &styles, self.layout) {
            self.layout = layout;
            self.artist_bg = self.artist_bg_live.get(&layout).copied().unwrap_or(false);
            self.lyrics_align = align_of(&self.lyrics_align_live, layout);
        }

        let widths = Aspect::ALL.map(|a| kit::chip_width(ui, &t, a.display_name()));
        let width = widths.iter().sum::<f32>() + t.px(GAP_S) * (widths.len() - 1) as f32;
        let setting = Setting::compact(Icon::Size, "Size");
        setting_row(ui, &t, &setting, width, |ui| {
            for aspect in Aspect::ALL {
                let enabled = self.layout.supports(aspect);
                let on = if self.layout.sole_aspect().is_some() {
                    enabled
                } else {
                    enabled && formats.contains(&aspect)
                };
                if chip(ui, &t, aspect.display_name(), on, enabled).clicked() {
                    if on {
                        formats.retain(|&a| a != aspect);
                    } else {
                        formats.push(aspect);
                    }
                }
            }
        });

        let blocked = (!self.layout.aligns_lyrics)
            .then(|| lacks(self.layout, "choice of alignment", |l| l.aligns_lyrics));
        let setting = Setting::compact(Icon::Alignment, "Lyrics").blocked(blocked.as_deref());
        let options = LyricsAlign::ALL.map(|a| (a, a.display_name()));
        if let Some(align) = choice(ui, &t, &setting, &options, self.lyrics_align) {
            self.lyrics_align = align;
        }

        // A style whose lyrics are written out has their timing in place of the flow.
        if self.layout.writes_lyrics {
            let setting = Setting::compact(Icon::Writing, "Writing");
            let options = LyricsWriting::ALL.map(|w| (w, w.display_name()));
            if let Some(writing) = choice(ui, &t, &setting, &options, self.lyrics_writing) {
                self.lyrics_writing = writing;
            }
            return;
        }
        let blocked = (!self.layout.flows_lyrics)
            .then(|| lacks(self.layout, "lyrics flow", |l| l.flows_lyrics));
        let setting = Setting::compact(Icon::Flow, "Flow").blocked(blocked.as_deref());
        let options = LyricsFlow::ALL.map(|f| (f, f.display_name()));
        if let Some(flow) = choice(ui, &t, &setting, &options, self.lyrics_flow) {
            self.lyrics_flow = flow;
        }
    }

    /// The parts of the look that are on or off, side by side where there is room.
    fn switches(&mut self, ui: &mut Ui, formats: &[Aspect]) {
        let t = self.theme;
        let no_artist = if !self.layout.artist_image {
            Some(lacks(self.layout, "artist background", |l| l.artist_image))
        } else {
            (!self.has_artist_image).then(|| NO_ARTIST_IMAGE.to_owned())
        };
        let no_notes = if !self.layout.shows_notes {
            Some(lacks(self.layout, "Genius notes", |l| l.shows_notes))
        } else {
            self.without_notes(formats).map(str::to_owned)
        };
        let mut rows = [
            (Setting::compact(Icon::Motion, "Motion"), &mut self.motion),
            (
                Setting::compact(Icon::ArtistBackground, "Artist background")
                    .blocked(no_artist.as_deref()),
                &mut self.artist_bg,
            ),
            (
                Setting::compact(Icon::AlbumColours, "Album colours"),
                &mut self.tint,
            ),
            (
                Setting::compact(Icon::GeniusNotes, "Genius notes").blocked(no_notes.as_deref()),
                &mut self.notes_on,
            ),
        ];
        let gap = t.px(GAP_XL);
        let room = ui.available_width() - gap;
        let least = [0, 1].map(|column| {
            let settings = rows.iter().skip(column).step_by(2);
            let widths = settings.map(|(setting, _)| kit::switch_width(ui, &t, setting));
            widths.fold(0.0, f32::max)
        });
        let half = (room / 2.0).floor();
        let spare = room - least[0] - least[1];
        let widths = if spare < 0.0 {
            vec![ui.available_width()]
        } else if least[0].max(least[1]) <= half {
            vec![half; 2]
        } else {
            least.map(|w| (w + spare / 2.0).floor()).to_vec()
        };
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let columns = widths.len();
            for (column, width) in widths.into_iter().enumerate() {
                settings(ui, |ui| {
                    ui.set_width(width);
                    for (setting, on) in rows.iter_mut().skip(column).step_by(columns) {
                        let shown = **on && setting.blocked.is_none();
                        if switch_row(ui, &t, setting, shown).clicked() {
                            **on = !**on;
                        }
                    }
                });
            }
        });
    }

    fn output_card(
        &mut self,
        ui: &mut Ui,
        formats: &[Aspect],
        quality: &mut Quality,
        verdict: Verdict,
        bottom: Option<f32>,
    ) {
        let t = self.theme;
        card(ui, &t, bottom, |ui| {
            heading(ui, &t, "Output");
            ui.add_space(-t.px(ROW_SLACK));
            settings(ui, |ui| {
                let setting = Setting::compact(Icon::Audio, "Audio");
                if switch_row(ui, &t, &setting, self.with_audio).clicked() {
                    self.with_audio = !self.with_audio;
                }
                self.quality_row(ui, formats, quality);
            });
            let mut notes = Vec::new();
            if let Some(aspect) = self.layout.sole_aspect() {
                notes.push(format!(
                    "{} style is {} only.",
                    self.layout.name,
                    aspect.display_name(),
                ));
            }
            if self.layout.artist_image && !self.has_artist_image {
                notes.push(NO_ARTIST_IMAGE.to_owned());
            }
            if self.layout.shows_notes {
                notes.extend(self.without_notes(formats).map(str::to_owned));
            }
            if self.with_audio && !self.audio_found {
                notes.push("No audio file found — the clip will be silent.".to_owned());
            }
            if !notes.is_empty() || verdict.message().is_some() {
                ui.add_space(t.px(GAP_S - GAP_M));
                ui.spacing_mut().item_spacing.y = t.px(NOTE_GAP);
            }
            for note in notes {
                ui.label(muted(&t, &note, small_font(&t)));
            }
            if let Some(msg) = verdict.message() {
                ui.label(RichText::new(msg).font(small_font(&t)).color(t.warning));
            }
        });
    }

    /// The quality, with the size that the files will have about.
    fn quality_row(&self, ui: &mut Ui, formats: &[Aspect], quality: &mut Quality) {
        let t = self.theme;
        let names = Quality::ALL.map(|q| match q {
            Quality::Share => "Share",
            Quality::High => "High",
        });
        let bytes = self.estimate_bytes(formats, *quality);
        let size = (bytes > 0).then(|| {
            let text = format!("~{}", fmt_size(bytes));
            let painter = ui.painter();
            painter.layout_no_wrap(text, body_font(&t), t.muted)
        });
        let mut width = segmented_width(ui, &t, &names);
        if let Some(size) = &size {
            width += (size.size().x + t.px(GAP_M)).round_ui();
        }
        let setting = Setting::compact(Icon::Quality, "Quality");
        setting_row(ui, &t, &setting, width, |ui| {
            ui.spacing_mut().item_spacing.x = t.px(GAP_M);
            if let Some(size) = size {
                ui.add(egui::Label::new(size).selectable(false));
            }
            let selected = Quality::ALL.iter().position(|q| q == quality);
            let segments = segmented(ui, &t, &names, selected.unwrap_or(0), true);
            for (q, segment) in Quality::ALL.into_iter().zip(segments) {
                if segment.on_hover_text(q.display_name()).clicked() {
                    *quality = q;
                }
            }
        });
    }

    /// The song's lyric lines in a fixed-height box, the lines in the clip highlighted; a
    /// message in their place without synced lyrics.
    fn line_list(&mut self, ui: &mut Ui) {
        let t = self.theme;
        let well = kit::well(&t);
        let list_height = t.px(LIST_HEIGHT) + self.list_extra;
        let Some(lines) = self.synced() else {
            let text = match &self.lyrics.state {
                LyricsState::Loading => "Searching lyrics…",
                LyricsState::Found(_) => {
                    "These lyrics aren't time-synced.\nDrag the handles below, or mark a range \
                     with [ and ] while listening."
                }
                LyricsState::NotFound => {
                    "No lyrics found.\nDrag the handles below, or mark a range with [ and ] \
                     while listening."
                }
            };
            let height = list_height + well.inner_margin.sum().y;
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
            let painter = ui.painter();
            kit::fill_well(painter, &t, rect);
            let mut job = LayoutJob::simple(
                text.to_owned(),
                body_font(&t),
                t.muted,
                rect.width() - t.px(MESSAGE_ROOM),
            );
            job.halign = Align::Center;
            let galley = painter.layout_job(job);
            painter.galley(
                rect.center() - Vec2::new(0.0, galley.size().y / 2.0),
                galley,
                t.heading,
            );
            return;
        };
        let lines = lines.to_vec();
        let (start, end) = (self.start, self.end);
        let in_clip = |t: Duration| t >= start && t < end;
        let first = lines.iter().position(|l| in_clip(l.time));
        let last = lines.iter().rposition(|l| in_clip(l.time));
        let clip = first.zip(last);
        let mut clicked = None;
        let scroll_to = self.scroll_to.take();
        well.show(ui, |ui| {
            ScrollArea::vertical()
                .max_height(list_height)
                .min_scrolled_height(list_height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (i, line) in lines.iter().enumerate() {
                        let response = line_row(ui, &t, i, line, clip);
                        if scroll_to == Some(i) {
                            response.scroll_to_me(Some(Align::Center));
                        }
                        if response.clicked() {
                            clicked = Some(i);
                        }
                    }
                });
        });
        if let Some(i) = clicked {
            let extend = ui.input(|i| i.modifiers.shift);
            self.pick(i, extend);
        }
        let hint = match self.selection {
            Some(s) if s.awaiting_end => "Now click the clip's last line, or the same line again.",
            _ => "Click the first and last lines, or drag the handles.",
        };
        ui.add_space(t.px(GAP_S - GAP_M));
        ui.label(muted(&t, hint, small_font(&t)));
    }

    /// A bar over the whole song with a handle at each end of the clip and a tick at every
    /// lyric line. Handles and the range between them drag freely.
    fn range_slider(&mut self, ui: &mut Ui) {
        let t = self.theme;
        let span = self.span.as_secs_f64().max(1.0);
        let label_font = small_font(&t);
        let labels = [super::fmt_time(Duration::ZERO), super::fmt_time(self.span)];
        let label_width = labels
            .iter()
            .map(|text| {
                ui.painter()
                    .layout_no_wrap(text.clone(), label_font.clone(), t.heading)
                    .size()
                    .x
            })
            .fold(0.0, f32::max);
        let (rect, response) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), t.px(SLIDER_HEIGHT)),
            Sense::click_and_drag(),
        );
        let cy = rect.top() + t.px(SLIDER_MIDDLE);
        let inset = label_width + t.px(GAP_M + HANDLE_RADIUS);
        let reach = t.px(HANDLE_REACH);
        let half = t.px(SLIDER_TRACK) / 2.0;
        let bar = Rect::from_x_y_ranges(
            rect.left() + inset..=rect.right() - inset,
            cy - half..=cy + half,
        );
        let x_of = |d: Duration| bar.left() + bar.width() * (d.as_secs_f64() / span) as f32;
        let secs_at = |x: f32| f64::from(((x - bar.left()) / bar.width()).clamp(0.0, 1.0)) * span;

        if !response.is_pointer_button_down_on() {
            self.drag = None;
        } else if let Some(p) = response.interact_pointer_pos() {
            let (sx, ex) = (x_of(self.start), x_of(self.end));
            let drag = match self.drag {
                Some(drag) => drag,
                None => {
                    let grab = pick_grab(p.x, sx, ex, reach);
                    // A press on the bare track brings the nearer handle to it.
                    let pointer = match (grab_at(p.x, sx, ex, reach), grab) {
                        (Some(_), _) => secs_at(p.x),
                        (None, Grab::Start) => self.start.as_secs_f64(),
                        (None, _) => self.end.as_secs_f64(),
                    };
                    Drag {
                        grab,
                        from: (self.start, self.end),
                        pointer,
                    }
                }
            };
            self.drag = Some(drag);
            let delta = secs_at(p.x) - drag.pointer;
            self.set_range(drag_range(drag.from, drag.grab, delta, self.span));
        }

        let (sx, ex) = (x_of(self.start), x_of(self.end));
        let hovered = response
            .hover_pos()
            .and_then(|p| grab_at(p.x, sx, ex, reach));
        let active = self.drag.map(|d| d.grab).or(hovered);
        if response.hovered() || self.drag.is_some() {
            ui.ctx().set_cursor_icon(match (self.drag, active) {
                (Some(_), Some(Grab::Middle)) => CursorIcon::Grabbing,
                (None, Some(Grab::Middle)) => CursorIcon::Grab,
                (_, Some(_)) => CursorIcon::ResizeHorizontal,
                (_, None) => CursorIcon::PointingHand,
            });
        }

        let painter = ui.painter();
        let [first, last] = labels;
        painter.text(
            Pos2::new(rect.left(), cy),
            Align2::LEFT_CENTER,
            first,
            label_font.clone(),
            t.muted,
        );
        painter.text(
            Pos2::new(rect.right(), cy),
            Align2::RIGHT_CENTER,
            last,
            label_font,
            t.muted,
        );
        painter.rect_filled(bar, half, t.layer(28));
        for line in self.synced().unwrap_or_default() {
            if line.time > self.span {
                break;
            }
            let x = x_of(line.time);
            let inside = line.time >= self.start && line.time < self.end;
            let color = if inside { t.wash(150) } else { t.layer(60) };
            painter.line_segment(
                SLIDER_TICKS.map(|y| Pos2::new(x, cy + t.px(y))),
                Stroke::new(t.px(1.0), color),
            );
        }
        let middle = active == Some(Grab::Middle);
        let range = Rect::from_x_y_ranges(sx..=ex.max(sx), bar.y_range())
            .expand2(Vec2::new(0.0, if middle { t.px(1.0) } else { 0.0 }));
        painter.rect_filled(
            range,
            range.height() / 2.0,
            with_alpha(t.accent, if middle { 1.0 } else { 0.85 }),
        );
        for (grab, x) in [(Grab::Start, sx), (Grab::End, ex)] {
            let hot = ui.ctx().animate_bool_with_time(
                response.id.with(grab_key(grab)),
                active == Some(grab),
                kit::EASE,
            );
            let center = Pos2::new(x, cy);
            let radius = t.px(HANDLE_RADIUS + 1.5 * hot);
            painter.circle_filled(
                center + Vec2::new(0.0, t.px(1.0)),
                radius + t.px(2.5),
                Color32::from_black_alpha(60),
            );
            painter.circle_filled(center, radius, t.accent);
            painter.circle_filled(center, t.px(2.5), with_alpha(t.on_accent, 0.6 + 0.4 * hot));
        }
    }

    /// Start and end times with nudge buttons, and the clip length.
    fn range_rows(&mut self, ui: &mut Ui) {
        let t = self.theme;
        let step = nudge_step(ui.input(|i| i.modifiers.shift)).as_secs_f64();
        for grab in [Grab::Start, Grab::End] {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = t.px(GAP_S);
                let (label, at) = match grab {
                    Grab::Start => ("Start", self.start),
                    _ => ("End", self.end),
                };
                row_label(ui, &t, label);
                let size = Vec2::new(t.px(VALUE_WIDTH), t.px(CONTROL_HEIGHT));
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                ui.painter().text(
                    rect.left_center(),
                    Align2::LEFT_CENTER,
                    fmt_precise(at),
                    control_font(&t),
                    t.heading,
                );
                for (icon, sign) in [(Icon::Minus, -1.0), (Icon::Plus, 1.0)] {
                    let hint = "0.5 s · Shift: 5 s";
                    let (id, rect) = ui.allocate_space(Vec2::splat(t.px(CONTROL_HEIGHT)));
                    let nudge = kit::nudge(ui, &t, rect, id, icon, true);
                    if nudge.on_hover_text(hint).clicked() {
                        let range = (self.start, self.end);
                        self.set_range(drag_range(range, grab, sign * step, self.span));
                    }
                }
                if grab == Grab::End {
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let len = self.end.saturating_sub(self.start);
                        ui.label(
                            RichText::new(fmt_precise(len))
                                .font(control_font(&t))
                                .color(t.heading),
                        );
                        ui.label(muted(&t, "Length", body_font(&t)));
                    });
                }
            });
        }
    }
}

/// One lyric line with its time; lines `clip` (first, last) form one highlighted block.
fn line_row(
    ui: &mut Ui,
    t: &PanelTheme,
    i: usize,
    line: &LyricLine,
    clip: Option<(usize, usize)>,
) -> Response {
    let width = ui.available_width();
    let pad = LINE_PAD * t.scale;
    let text_left = pad.x + t.px(TIME_COLUMN);
    let selected = clip.filter(|&(a, b)| (a..=b).contains(&i));
    let text = match line.text.trim() {
        "" => "• • •",
        t => t,
    };
    let color = if selected.is_some() {
        t.heading
    } else {
        t.muted
    };
    let galley = ui.painter().layout(
        text.to_owned(),
        body_font(t),
        color,
        width - text_left - pad.x,
    );
    let height = galley.size().y + 2.0 * pad.y;
    let (rect, response) = hit(ui, Vec2::new(width, height), true);
    let painter = ui.painter();
    let radius = CornerRadius::from(t.px(CONTROL_RADIUS));
    if let Some((a, b)) = selected {
        let (top, bottom) = (i == a, i == b);
        let radius = CornerRadius {
            nw: if top { radius.nw } else { 0 },
            ne: if top { radius.ne } else { 0 },
            sw: if bottom { radius.sw } else { 0 },
            se: if bottom { radius.se } else { 0 },
        };
        let lit = if response.hovered() { 1.0 } else { 0.0 };
        painter.rect_filled(rect, radius, t.lit(t.selected, lit));
    } else if response.hovered() {
        painter.rect_filled(rect, radius, t.layer(10));
    }
    painter.text(
        Pos2::new(rect.left() + pad.x, rect.top() + pad.y + t.px(TIME_NUDGE)),
        Align2::LEFT_TOP,
        super::fmt_time(line.time),
        small_font(t),
        t.quiet(selected.is_some()),
    );
    painter.galley(
        Pos2::new(rect.left() + text_left, rect.top() + pad.y),
        galley,
        color,
    );
    response
}

fn grab_key(grab: Grab) -> &'static str {
    match grab {
        Grab::Start => "start",
        Grab::End => "end",
        Grab::Middle => "middle",
    }
}

/// Formats a byte count as `12 MB`, or `0.8 MB` below 10 MB.
pub fn fmt_size(bytes: u64) -> String {
    let mb = bytes as f64 / 1_000_000.0;
    if mb < 10.0 {
        format!("{mb:.1} MB")
    } else {
        format!("{mb:.0} MB")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn lines(spec: &[(u64, &str)]) -> Vec<LyricLine> {
        spec.iter()
            .map(|&(t, text)| LyricLine {
                time: ms(t),
                text: text.to_owned(),
            })
            .collect()
    }

    #[test]
    fn range_spans_picked_lines() {
        let l = lines(&[(10_000, "a"), (14_000, "b"), (20_000, "c"), (25_000, "d")]);
        let dur = Some(ms(60_000));
        assert_eq!(range_for_lines(&l, 0, 0, dur), (ms(9_500), ms(14_000)));
        assert_eq!(range_for_lines(&l, 1, 2, dur), (ms(13_500), ms(25_000)));
        // Reversed picks give the same range.
        assert_eq!(range_for_lines(&l, 2, 1, dur), (ms(13_500), ms(25_000)));
        // The last line runs to the end of the song.
        assert_eq!(range_for_lines(&l, 3, 3, dur), (ms(24_500), ms(60_000)));
    }

    #[test]
    fn range_ends_at_gap_lines() {
        let l = lines(&[(10_000, "a"), (12_000, ""), (30_000, "b")]);
        assert_eq!(
            range_for_lines(&l, 0, 0, Some(ms(60_000))),
            (ms(9_500), ms(12_000))
        );
    }

    #[test]
    fn range_without_duration() {
        let l = lines(&[(200, "a"), (4_000, "b")]);
        assert_eq!(range_for_lines(&l, 0, 0, None), (ms(0), ms(4_000)));
        assert_eq!(range_for_lines(&l, 1, 1, None), (ms(3_500), ms(9_000)));
    }

    #[test]
    fn range_clamps_to_song() {
        let l = lines(&[(10_000, "a"), (70_000, "b")]);
        assert_eq!(
            range_for_lines(&l, 0, 0, Some(ms(50_000))),
            (ms(9_500), ms(50_000))
        );
        assert_eq!(
            range_for_lines(&l, 0, 9, Some(ms(80_000))),
            (ms(9_500), ms(80_000))
        );
        assert_eq!(range_for_lines(&[], 0, 0, None), (ms(0), LAST_LINE_TAIL));
    }

    #[test]
    fn marks_range() {
        let m = |start, end| Marks { start, end };
        assert_eq!(m(None, None).range(None), None);
        assert_eq!(
            m(Some(ms(5_000)), Some(ms(9_000))).range(None),
            Some((ms(5_000), ms(9_000)))
        );
        assert_eq!(
            m(Some(ms(9_000)), Some(ms(5_000))).range(None),
            Some((ms(5_000), ms(9_000)))
        );
        assert_eq!(
            m(Some(ms(50_000)), None).range(Some(ms(60_000))),
            Some((ms(50_000), ms(60_000)))
        );
        assert_eq!(
            m(None, Some(ms(10_000))).range(None),
            Some((ms(0), ms(10_000)))
        );
    }

    #[test]
    fn selection_clicks() {
        let first = select(None, 4, false);
        assert_eq!(first.bounds(), (4, 4));
        assert!(first.awaiting_end);
        let second = select(Some(first), 2, false);
        assert_eq!(second.bounds(), (2, 4));
        assert!(!second.awaiting_end);
        // A third click starts over; shift-click moves the end instead.
        let third = select(Some(second), 7, false);
        assert_eq!(third.bounds(), (7, 7));
        let shifted = select(Some(second), 9, true);
        assert_eq!(shifted.bounds(), (4, 9));
        assert!(!shifted.awaiting_end);
    }

    fn secs(n: f64) -> Duration {
        Duration::from_secs_f64(n)
    }

    #[test]
    fn dragging_a_handle_moves_one_end() {
        let song = secs(200.0);
        let range = (secs(10.0), secs(20.0));
        assert_eq!(
            drag_range(range, Grab::Start, -4.0, song),
            (secs(6.0), secs(20.0))
        );
        assert_eq!(
            drag_range(range, Grab::End, 7.5, song),
            (secs(10.0), secs(27.5))
        );
        // No snapping: any position is kept.
        assert_eq!(
            drag_range(range, Grab::Start, 0.25, song),
            (secs(10.25), secs(20.0))
        );
        // The ends of the song stop the handles.
        assert_eq!(
            drag_range(range, Grab::Start, -50.0, song),
            (Duration::ZERO, secs(20.0))
        );
        let late = (secs(150.0), secs(190.0));
        assert_eq!(drag_range(late, Grab::End, 30.0, song), (secs(150.0), song));
    }

    #[test]
    fn handles_never_cross() {
        let song = secs(200.0);
        let range = (secs(10.0), secs(20.0));
        assert_eq!(
            drag_range(range, Grab::Start, 30.0, song),
            (secs(20.0) - MIN_CLIP, secs(20.0))
        );
        assert_eq!(
            drag_range(range, Grab::End, -30.0, song),
            (secs(10.0), secs(10.0) + MIN_CLIP)
        );
    }

    #[test]
    fn handles_keep_the_three_minute_cap() {
        let song = secs(400.0);
        let range = (secs(100.0), secs(200.0));
        assert_eq!(
            drag_range(range, Grab::End, 150.0, song),
            (secs(100.0), secs(100.0) + MAX_CLIP)
        );
        assert_eq!(
            drag_range(range, Grab::Start, -150.0, song),
            (secs(200.0) - MAX_CLIP, secs(200.0))
        );
    }

    #[test]
    fn dragging_the_middle_keeps_the_length() {
        let song = secs(200.0);
        let range = (secs(10.0), secs(20.0));
        assert_eq!(
            drag_range(range, Grab::Middle, 12.5, song),
            (secs(22.5), secs(32.5))
        );
        assert_eq!(
            drag_range(range, Grab::Middle, -30.0, song),
            (Duration::ZERO, secs(10.0))
        );
        assert_eq!(
            drag_range(range, Grab::Middle, 500.0, song),
            (secs(190.0), song)
        );
    }

    #[test]
    fn nudges_step_further_with_shift() {
        assert_eq!(nudge_step(false), ms(500));
        assert_eq!(nudge_step(true), Duration::from_secs(5));
        let range = (secs(10.0), secs(20.0));
        let step = nudge_step(true).as_secs_f64();
        assert_eq!(
            drag_range(range, Grab::End, step, secs(200.0)),
            (secs(10.0), secs(25.0))
        );
        assert_eq!(
            drag_range(range, Grab::Start, -step, secs(200.0)),
            (secs(5.0), secs(20.0))
        );
    }

    #[test]
    fn presses_grab_handles_or_the_range() {
        let (s, e, reach) = (100.0, 300.0, 14.0);
        assert_eq!(grab_at(105.0, s, e, reach), Some(Grab::Start));
        assert_eq!(grab_at(290.0, s, e, reach), Some(Grab::End));
        assert_eq!(grab_at(200.0, s, e, reach), Some(Grab::Middle));
        assert_eq!(grab_at(50.0, s, e, reach), None);
        assert_eq!(grab_at(400.0, s, e, reach), None);
        // Bare track: the nearer handle.
        assert_eq!(pick_grab(50.0, s, e, reach), Grab::Start);
        assert_eq!(pick_grab(400.0, s, e, reach), Grab::End);
        // Handles on top of each other split by side.
        assert_eq!(grab_at(95.0, 100.0, 100.0, reach), Some(Grab::Start));
        assert_eq!(grab_at(105.0, 100.0, 100.0, reach), Some(Grab::End));
        assert_eq!(grab_at(100.5, 100.0, 102.0, reach), Some(Grab::Start));
    }

    /// A panel opened at 0:12 of a song, with `style` on the display.
    fn opened(style: &str, lyrics: SongLyrics, marks: Marks) -> ExportPanel {
        let song = SongInfo {
            id: 1,
            file: "x.flac".into(),
            title: "Title".into(),
            artist: "Artist".into(),
            album: String::new(),
            duration: Some(ms(60_000)),
            origin: crate::player::Origin::Mpd,
        };
        let live = LiveLook {
            layout: Layout::from_id(style).expect("style"),
            motion: true,
            artist_bg: HashMap::new(),
            tint: true,
            skip_buttons: true,
            lyrics_align: HashMap::new(),
            lyrics_flow: LyricsFlow::Stacked,
            lyrics_writing: LyricsWriting::Ahead,
            text: TextLook::default(),
        };
        ExportPanel::new(song, None, lyrics, ms(12_000), marks, false, live)
    }

    const WIDE: &[Aspect] = &[Aspect::Landscape, Aspect::Portrait];
    const NARROW: &[Aspect] = &[Aspect::Portrait, Aspect::Square];

    /// A panel with this style chosen and these notes.
    fn with_notes(style: &str, notes: SongNotes) -> ExportPanel {
        let none = SongLyrics {
            state: LyricsState::NotFound,
            singers: None,
        };
        let mut panel = opened(style, none, Marks::default());
        panel.refresh_notes(notes);
        panel
    }

    /// A page with an About text when `about` is set, and an annotation when `note` is.
    fn page(about: bool, note: bool) -> Arc<Page> {
        let text = || vec![vec!["The harbour was drawn from memory.".to_owned()]];
        let note = note.then(|| encore::genius::Note {
            line: 0,
            lemma: "Harbour bells".into(),
            text: text(),
            verified: false,
            votes: 0,
        });
        Arc::new(Page {
            id: 1,
            url: None,
            about: if about { text() } else { vec![] },
            notes: note.into_iter().collect(),
        })
    }

    /// The notes of the clip the panel asks for.
    fn notes_of(panel: &ExportPanel, formats: &[Aspect]) -> Option<Arc<Page>> {
        panel.request(formats, Quality::default()).notes
    }

    /// The panel on a screen of its own.
    struct Screen {
        ctx: egui::Context,
        time: f64,
        window: Vec2,
    }

    impl Screen {
        fn new() -> Self {
            let ctx = egui::Context::default();
            crate::ui::install_fonts(&ctx);
            Self {
                ctx,
                time: 0.0,
                window: Vec2::new(1920.0, 1080.0),
            }
        }

        /// The shapes of the panel once it has come to rest after `events`.
        fn shapes(
            &mut self,
            panel: &mut ExportPanel,
            formats: &[Aspect],
            events: Vec<egui::Event>,
        ) -> Vec<egui::Shape> {
            let mut shapes = vec![];
            for events in [events, vec![], vec![], vec![]] {
                self.time += 0.2;
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.window)),
                    time: Some(self.time),
                    events,
                    ..Default::default()
                };
                let mut output = self.ctx.run_ui(input, |ui| {
                    let theme = PanelTheme::new(None, false, self.window);
                    let (mut formats, mut quality) = (formats.to_vec(), Quality::default());
                    let material = Material::default();
                    panel.show(ui.ctx(), &theme, &material, &mut formats, &mut quality);
                });
                output.textures_delta.clear();
                shapes = output.shapes.into_iter().map(|s| s.shape).collect();
            }
            shapes
        }

        /// What the panel says about the notes, where their switch is, and whether that is on.
        fn switch(
            &mut self,
            panel: &mut ExportPanel,
            formats: &[Aspect],
        ) -> (Vec<String>, Pos2, bool) {
            let shapes = self.shapes(panel, formats, vec![]);
            let texts = shapes.iter().filter_map(|shape| match shape {
                egui::Shape::Text(text) => Some((text.galley.text(), text.visual_bounding_rect())),
                _ => None,
            });
            let (labels, reasons): (Vec<_>, Vec<_>) = texts
                .filter(|(text, _)| text.contains("Genius"))
                .partition(|(text, _)| *text == "Genius notes");
            let [(_, label)] = labels[..] else {
                panic!("{labels:?}");
            };
            let in_row =
                |r: Rect| r.y_range().contains(label.center().y) && r.left() > label.right();
            let track = shapes.iter().find_map(|shape| match shape {
                egui::Shape::Rect(r) if r.rect.width() == 40.0 && in_row(r.rect) => Some(r.rect),
                _ => None,
            });
            let track = track.expect("switch");
            let knob = shapes.iter().find_map(|shape| match shape {
                egui::Shape::Circle(c) if track.contains(c.center) => Some(c.center),
                _ => None,
            });
            let on = knob.expect("knob").x > track.center().x;
            let reasons = reasons.into_iter().map(|(text, _)| text.to_owned());
            (reasons.collect(), label.center(), on)
        }

        fn click(&mut self, panel: &mut ExportPanel, formats: &[Aspect], pos: Pos2) {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.shapes(panel, formats, vec![egui::Event::PointerMoved(pos)]);
            self.shapes(panel, formats, vec![button(true), button(false)]);
        }
    }

    /// The places of the texts reading `text`.
    fn find(shapes: &[egui::Shape], text: &str) -> Vec<Pos2> {
        let places = shapes.iter().filter_map(|shape| match shape {
            egui::Shape::Text(t) if t.galley.text() == text => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        });
        places.collect()
    }

    #[test]
    fn a_click_on_an_option_picks_it() {
        let pick = |style: &str, text: &str, last: bool| {
            let mut panel = with_notes(style, SongNotes::Awaited);
            let mut screen = Screen::new();
            let shapes = screen.shapes(&mut panel, WIDE, vec![]);
            let places = find(&shapes, text);
            let pos = if last { places.last() } else { places.first() };
            screen.click(&mut panel, WIDE, *pos.expect(text));
            let layout = panel.layout.id;
            let writing = panel.lyrics_writing;
            (layout, panel.lyrics_align, panel.lyrics_flow, writing)
        };
        let (right, stacked) = (LyricsAlign::Right, LyricsFlow::Stacked);
        let ahead = LyricsWriting::Ahead;
        for (style, text, last, expected) in [
            ("vibrant", "Blend", false, ("blend", right, stacked, ahead)),
            // The style's name comes before the flow's.
            (
                "blend",
                "Classic",
                false,
                ("classic", right, stacked, ahead),
            ),
            (
                "blend",
                "Classic",
                true,
                ("blend", right, LyricsFlow::Classic, ahead),
            ),
            (
                "blend",
                "Left",
                false,
                ("blend", LyricsAlign::Left, stacked, ahead),
            ),
            (
                "handwritten",
                "Live",
                false,
                (
                    "handwritten",
                    LyricsAlign::Left,
                    stacked,
                    LyricsWriting::Live,
                ),
            ),
            // The style has neither an alignment nor a flow.
            ("vibrant", "Left", false, ("vibrant", right, stacked, ahead)),
            (
                "vibrant",
                "Scrolling",
                false,
                ("vibrant", right, stacked, ahead),
            ),
        ] {
            assert_eq!(pick(style, text, last), expected, "{style} {text}");
        }
    }

    #[test]
    fn a_blocked_choice_says_which_styles_have_it() {
        for (label, why) in [
            (
                "Lyrics",
                "The Vibrant style has no choice of alignment. Encore Classic and Blend do.",
            ),
            (
                "Flow",
                "The Vibrant style has no lyrics flow. Encore Classic and Blend do.",
            ),
        ] {
            let mut screen = Screen::new();
            let mut panel = with_notes("vibrant", SongNotes::Awaited);
            let shapes = screen.shapes(&mut panel, WIDE, vec![]);
            assert!(find(&shapes, why).is_empty());
            let moved = egui::Event::PointerMoved(find(&shapes, label)[0]);
            screen.shapes(&mut panel, WIDE, vec![moved]);
            let shapes = screen.shapes(&mut panel, WIDE, vec![]);
            assert_eq!(find(&shapes, why).len(), 1, "{label}");
        }
    }

    #[test]
    fn the_dialog_stays_inside_a_narrow_window() {
        for style in Layout::all() {
            for notes in [SongNotes::NoToken, SongNotes::Page(page(true, true))] {
                let mut screen = Screen::new();
                screen.window = Vec2::new(909.0, 998.0);
                let mut panel = with_notes(style.id, notes);
                // With every remark that the panel can make about the clip.
                panel.has_artist_image = false;
                panel.set_range((Duration::ZERO, LONG_CLIP * 2));
                screen.shapes(&mut panel, &[], vec![]);
                let id = Id::unique("export-panel");
                let area = screen.ctx.memory(|m| m.area_rect(id)).expect("dialog");
                let window = Rect::from_min_size(Pos2::ZERO, screen.window);
                let edge = Vec2::new(0.0, 24.0);
                assert!(
                    window.shrink2(edge).contains_rect(area),
                    "{style:?} {area:?}"
                );
                // Its two columns are side by side.
                assert!(area.width() > 800.0);
            }
        }
    }

    /// The texts of the panel in a window of size `window`, with their places.
    fn texts(window: Vec2, style: &str) -> Vec<(String, Rect)> {
        let mut screen = Screen::new();
        screen.window = window;
        let mut panel = with_notes(style, SongNotes::Awaited);
        let shapes = screen.shapes(&mut panel, WIDE, vec![]);
        let texts = shapes.iter().filter_map(|shape| match shape {
            egui::Shape::Text(text) => {
                Some((text.galley.text().to_owned(), text.visual_bounding_rect()))
            }
            _ => None,
        });
        texts.collect()
    }

    #[test]
    fn switches_are_in_two_columns() {
        for window in [Vec2::new(909.0, 998.0), Vec2::new(1920.0, 1080.0)] {
            let texts = texts(window, "vibrant");
            let place = |label: &str| {
                let found = texts.iter().find(|(text, _)| text == label);
                found.expect(label).1
            };
            for [left, right] in [
                ["Motion", "Artist background"],
                ["Album colours", "Genius notes"],
            ] {
                let (left, right) = (place(left), place(right));
                assert!(left.right() < right.left());
                assert!(left.y_range().intersects(right.y_range()));
            }
        }
    }

    #[test]
    fn everything_fits_between_the_sides_of_a_narrow_window() {
        for width in [640.0, 880.0, 909.0, 1280.0] {
            for style in Layout::all() {
                let texts = texts(Vec2::new(width, 998.0), style.id);
                for (i, (text, rect)) in texts.iter().enumerate() {
                    let inside = rect.left() >= 40.0 && rect.right() <= width - 40.0;
                    assert!(inside, "{width} {text} {rect:?}");
                    let over = texts[..i].iter().find(|(_, r)| r.intersects(*rect));
                    assert!(over.is_none(), "{width} {text} {over:?}");
                }
            }
        }
    }

    #[test]
    fn everything_is_on_the_layout_grid_at_every_scale() {
        let windows = (0..=9).map(|i| Vec2::new(16.0, 9.0) * (120.0 + 14.1 * i as f32));
        for window in windows.chain([Vec2::new(909.3, 998.7)]) {
            for style in Layout::all() {
                // What egui writes over a widget that is off its grid.
                let texts = texts(window, style.id);
                let off = texts.iter().find(|(text, _)| text == "Unaligned");
                assert!(off.is_none(), "{window:?} {off:?}");
            }
        }
    }

    #[test]
    fn a_window_twice_as_large_has_everything_twice_as_large() {
        let small = texts(Vec2::new(1920.0, 1080.0), "vibrant");
        let large = texts(Vec2::new(3840.0, 2160.0), "vibrant");
        assert_eq!(small.len(), large.len());
        for ((text, a), (_, b)) in small.iter().zip(&large) {
            // Whole pixels and the hinting of the font leave small differences.
            assert!(
                (b.center() - 2.0 * a.center().to_vec2()).to_vec2().length() < 6.0,
                "{text}"
            );
            assert!((b.height() - 2.0 * a.height()).abs() < 3.0, "{text}");
        }
    }

    #[test]
    fn a_clip_has_the_notes_unless_they_are_switched_off() {
        for (about, note) in [(true, true), (true, false), (false, true)] {
            let page = page(about, note);
            let mut panel = with_notes("handwritten", SongNotes::Page(Arc::clone(&page)));
            let mut screen = Screen::new();
            let (reasons, pos, on) = screen.switch(&mut panel, WIDE);
            assert_eq!((reasons, on), (vec![], true));
            assert_eq!(notes_of(&panel, WIDE), Some(Arc::clone(&page)));

            screen.click(&mut panel, WIDE, pos);
            let (reasons, _, on) = screen.switch(&mut panel, WIDE);
            assert_eq!((reasons, on), (vec![], false));
            assert_eq!(notes_of(&panel, WIDE), None);

            screen.click(&mut panel, WIDE, pos);
            assert!(screen.switch(&mut panel, WIDE).2);
            assert_eq!(notes_of(&panel, WIDE), Some(page));
        }
    }

    #[test]
    fn the_panel_says_why_a_clip_can_have_no_notes() {
        let found = || SongNotes::Page(page(true, true));
        let size = "Genius notes: 16:9 only.";
        let nothing = "Genius has given no notes for this song.";
        let awaited = "Genius notes are still being looked up.";
        let token = "Genius notes need an access token.";
        for (name, formats, notes, reason) in [
            ("vibrant", WIDE, found(), None),
            ("encore-classic", NARROW, SongNotes::NoToken, None),
            ("handwritten", NARROW, found(), Some(size)),
            ("handwritten", &[], found(), Some(size)),
            ("handwritten", NARROW, SongNotes::Awaited, Some(size)),
            ("handwritten", WIDE, SongNotes::Nothing, Some(nothing)),
            (
                "handwritten",
                WIDE,
                SongNotes::Page(page(false, false)),
                Some(nothing),
            ),
            ("handwritten", WIDE, SongNotes::Awaited, Some(awaited)),
            ("handwritten", WIDE, SongNotes::NoToken, Some(token)),
            ("handwritten", NARROW, SongNotes::NoToken, Some(token)),
        ] {
            let mut panel = with_notes(name, notes);
            let mut screen = Screen::new();
            let (reasons, pos, on) = screen.switch(&mut panel, formats);
            assert_eq!(reasons, Vec::from_iter(reason));
            assert!(!on, "{reason:?}");
            assert_eq!(notes_of(&panel, formats), None);
            // The switch says it too once the pointer rests on it.
            screen.shapes(&mut panel, formats, vec![egui::Event::PointerMoved(pos)]);
            let (said, _, _) = screen.switch(&mut panel, formats);
            let style = panel.layout.name;
            let lacks = format!("The {style} style has no Genius notes. Handwritten does.");
            let hint = reason.unwrap_or(&lacks);
            assert_eq!(said.last().map(String::as_str), Some(hint));
            assert_eq!(said.len(), reasons.len() + 1);
            // A click changes nothing, and nothing holds up the export.
            screen.click(&mut panel, formats, pos);
            assert!(panel.notes_on, "{reason:?}");
            let request = panel.request(formats, Quality::default());
            let verdict = Verdict::of(request.start, request.end, request.formats.len());
            assert_eq!(verdict.can_export(), !request.formats.is_empty());
        }
    }

    #[test]
    fn the_choice_about_notes_outlasts_other_styles_and_sizes() {
        let layout = |id: &str| Layout::from_id(id).expect("layout");
        for on in [true, false] {
            let mut panel = with_notes("handwritten", SongNotes::Page(page(true, true)));
            panel.notes_on = on;
            for (style, formats) in [("classic", WIDE), ("handwritten", NARROW)] {
                panel.layout = layout(style);
                assert!(!Screen::new().switch(&mut panel, formats).2);
                assert_eq!(notes_of(&panel, formats), None);
                panel.layout = layout("handwritten");
                assert_eq!(Screen::new().switch(&mut panel, WIDE).2, on);
                assert_eq!(notes_of(&panel, WIDE).is_some(), on);
            }
        }
    }

    #[test]
    fn a_page_that_arrives_late_stays_with_the_panel() {
        let mut panel = with_notes("handwritten", SongNotes::Awaited);
        assert_eq!(notes_of(&panel, WIDE), None);
        // An answer without texts can still be followed by one with them.
        for notes in [
            SongNotes::Nothing,
            SongNotes::Awaited,
            SongNotes::Page(page(false, false)),
        ] {
            panel.refresh_notes(notes);
            assert_eq!(notes_of(&panel, WIDE), None);
        }
        let first = page(true, false);
        panel.refresh_notes(SongNotes::Page(Arc::clone(&first)));
        assert_eq!(notes_of(&panel, WIDE), Some(Arc::clone(&first)));
        // The player going on to other songs, or a later answer, takes nothing away.
        for notes in [
            SongNotes::Awaited,
            SongNotes::Nothing,
            SongNotes::Page(page(false, false)),
            SongNotes::Page(page(true, true)),
        ] {
            panel.refresh_notes(notes);
            assert_eq!(notes_of(&panel, WIDE), Some(Arc::clone(&first)));
        }
    }

    #[test]
    fn only_a_clip_that_is_to_have_notes_has_its_song_looked_up() {
        for notes in [SongNotes::Awaited, SongNotes::Page(page(true, true))] {
            let mut panel = with_notes("handwritten", notes);
            let song = panel.song().lyrics_key();
            assert_eq!(panel.song_to_look_up(WIDE), Some(song.clone()));
            assert_eq!(panel.song_to_look_up(NARROW), None);
            assert_eq!(panel.song_to_look_up(&[]), None);
            for layout in Layout::all() {
                panel.layout = layout;
                let wanted = panel.song_to_look_up(WIDE);
                assert_eq!(wanted.is_some(), layout.shows_notes, "{layout:?}");
            }
            panel.layout = Layout::from_id("handwritten").expect("handwritten");
            panel.notes_on = false;
            assert_eq!(panel.song_to_look_up(WIDE), None);
        }
    }

    #[test]
    fn late_lyrics_bring_their_performers_into_the_request() {
        use encore::lyrics::{lrc::parse_lrc, Singers};

        let lyrics = |last: &str| {
            let text = format!("[00:10.00]Lanterns over water\n[00:20.00]{last}\n");
            let pasted = format!("[Verse: Ana]\nLanterns over water\n[Chorus: Bo]\n{last}\n");
            let lyrics = parse_lrc(&text);
            let singers = Singers::from_pasted(&pasted, &lyrics).expect("performers");
            SongLyrics {
                state: LyricsState::Found(Arc::new(lyrics)),
                singers: Some(Arc::new(singers)),
            }
        };
        let loading = SongLyrics {
            state: LyricsState::Loading,
            singers: None,
        };
        let panel = |lyrics, marks| opened("handwritten", lyrics, marks);
        let asked = |panel: &ExportPanel| {
            let request = panel.request(&[Aspect::Square], Quality::default());
            let LyricsState::Found(lyrics) = request.lyrics else {
                assert!(request.singers.is_none());
                return None;
            };
            let singers = request.singers.expect("performers");
            assert!(singers.fits(&lyrics));
            Some(singers)
        };
        let marked = Marks {
            start: Some(ms(5_000)),
            end: Some(ms(15_000)),
        };
        let (first, second) = (lyrics("Harbour bells"), lyrics("Paper boats"));
        for marks in [Marks::default(), marked] {
            assert_eq!(asked(&panel(first.clone(), marks)), first.singers);

            let mut late = panel(loading.clone(), marks);
            late.refresh_lyrics(&loading, ms(12_000));
            assert_eq!(asked(&late), None);
            late.refresh_lyrics(&first, ms(12_000));
            assert_eq!(asked(&late), first.singers);
            // Lyrics that are there stay, and so do their performers.
            late.refresh_lyrics(&second, ms(12_000));
            assert_eq!(asked(&late), first.singers);
        }
    }

    #[test]
    fn verdicts() {
        let s = |n| Duration::from_secs(n);
        assert_eq!(Verdict::of(s(10), s(40), 1), Verdict::Ready);
        assert_eq!(Verdict::of(s(10), s(100), 1), Verdict::Ready);
        let just_over = s(100) + Duration::from_millis(100);
        assert_eq!(Verdict::of(s(10), just_over, 1), Verdict::Long);
        assert_eq!(Verdict::of(s(10), s(110), 1), Verdict::Long);
        assert_eq!(Verdict::of(s(0), s(180), 2), Verdict::Long);
        assert_eq!(Verdict::of(s(0), s(181), 2), Verdict::TooLong);
        assert_eq!(Verdict::of(s(10), s(10), 1), Verdict::Empty);
        assert_eq!(Verdict::of(s(10), s(5), 1), Verdict::Empty);
        assert_eq!(Verdict::of(s(10), s(20), 0), Verdict::NoFormat);
        assert_eq!(Verdict::of(s(10), s(10) + MIN_CLIP, 1), Verdict::Ready);
        assert!(Verdict::Long.can_export());
        assert!(!Verdict::NoFormat.can_export());
    }

    #[test]
    fn sizes() {
        assert_eq!(fmt_size(840_000), "0.8 MB");
        assert_eq!(fmt_size(9_960_000), "10.0 MB");
        assert_eq!(fmt_size(15_600_000), "16 MB");
    }

    #[test]
    fn precise_times() {
        assert_eq!(fmt_precise(ms(64_500)), "1:04.5");
        assert_eq!(fmt_precise(ms(95_000)), "1:35.0");
        assert_eq!(fmt_precise(ms(59_960)), "1:00.0");
        assert_eq!(fmt_precise(ms(0)), "0:00.0");
    }
}

#[cfg(test)]
mod snapshot {
    use encore::lyrics::lrc::parse_lrc;

    use super::*;
    use crate::export::render::Renderer;
    use crate::player::{Origin, PlayState, PlayerState};
    use crate::ui::panel_theme::{is_light, theme_named};
    use crate::ui::toasts::{Progress, Toast, Toasts};
    use crate::ui::{classic, shortcuts, ArtView, View};

    /// Renders the panel and toasts over the Classic layout to the PNG named by
    /// `ENCORE_EXPORT_PANEL_SNAPSHOT`, or `export-panel.png` in the temp folder.
    /// `ENCORE_EXPORT_PANEL_STYLE=<layout id>` picks a style other than Vibrant, and
    /// `ENCORE_EXPORT_PANEL_LYRICS=none` shows a song without lyrics.
    /// `ENCORE_EXPORT_PANEL_COVER=<image file>` or `ENCORE_EXPORT_PANEL_SONG=<MPD file>` gives the
    /// art, which the layout and the panel take their colours from;
    /// `ENCORE_EXPORT_PANEL_TINT=off` turns album colours off, and
    /// `ENCORE_EXPORT_PANEL_THEME=dark|light|cover` picks the theme. `ENCORE_EXPORT_PANEL_SHORTCUTS=on` draws the shortcuts overlay instead of the panel.
    /// `ENCORE_EXPORT_PANEL_DISPLAY_FONT` sets the layout in another display font, given as a
    /// display font list entry. `ENCORE_EXPORT_PANEL_NOTES` adds 16:9 to the sizes and is what is
    /// known about the Genius notes: `on` or `off` for a page with the switch on or off,
    /// `nothing`, `awaited` or `no-token`. `ENCORE_EXPORT_PANEL_FRAME` (`<width>x<height>`) is the
    /// size of the window.
    #[test]
    #[ignore = "needs a GPU"]
    fn panel_snapshot() {
        let out = std::env::var_os("ENCORE_EXPORT_PANEL_SNAPSHOT")
            .map_or_else(|| std::env::temp_dir().join("export-panel.png"), Into::into);
        let song = SongInfo {
            id: 1,
            file: "x.flac".into(),
            title: "All The Stars".into(),
            artist: "Kendrick Lamar & SZA".into(),
            album: "Black Panther".into(),
            duration: Some(Duration::from_secs(232)),
            origin: Origin::Mpd,
        };
        let lrc: String = (0..14)
            .map(|i| {
                let text = match i % 4 {
                    0 => "Lanterns over water",
                    1 => "Would you wait for me where the paper boats go sailing?",
                    2 => "",
                    _ => "Nobody remembers the harbour",
                };
                format!("[00:{:02}.00]{text}\n", 20 + i * 3)
            })
            .collect();
        let lyrics = match std::env::var("ENCORE_EXPORT_PANEL_LYRICS").as_deref() {
            Ok("none") => LyricsState::NotFound,
            _ => LyricsState::Found(Arc::new(parse_lrc(&lrc))),
        };
        let mut panel = ExportPanel::new(
            song.clone(),
            None,
            SongLyrics {
                state: lyrics.clone(),
                singers: None,
            },
            Duration::from_secs(30),
            Marks::default(),
            false,
            LiveLook {
                layout: std::env::var("ENCORE_EXPORT_PANEL_STYLE")
                    .ok()
                    .and_then(|id| Layout::from_id(&id))
                    .or_else(|| Layout::from_id("vibrant"))
                    .expect("vibrant"),
                motion: true,
                artist_bg: HashMap::new(),
                tint: true,
                skip_buttons: true,
                lyrics_align: HashMap::new(),
                lyrics_flow: LyricsFlow::Stacked,
                lyrics_writing: LyricsWriting::Ahead,
                text: TextLook::default(),
            },
        );
        if panel.synced().is_some() {
            panel.selection = None;
            panel.pick(4, false);
            panel.pick(8, false);
            panel.scroll_to = Some(6);
        } else {
            panel.set_range((Duration::from_secs(95), Duration::from_millis(112_500)));
        }
        let env_on = |name: &str, default: bool| {
            std::env::var(name).map_or(default, |v| !matches!(v.as_str(), "off" | "0" | ""))
        };
        let tint = env_on("ENCORE_EXPORT_PANEL_TINT", true);
        let shortcuts = env_on("ENCORE_EXPORT_PANEL_SHORTCUTS", false);
        let art_song = std::env::var("ENCORE_EXPORT_PANEL_SONG")
            .ok()
            .map(|file| SongInfo {
                file,
                ..song.clone()
            });
        let mut formats = vec![Aspect::Portrait, Aspect::Square];
        if let Ok(notes) = std::env::var("ENCORE_EXPORT_PANEL_NOTES") {
            formats.push(Aspect::Landscape);
            panel.notes_on = notes != "off";
            panel.refresh_notes(match notes.as_str() {
                "on" | "off" => SongNotes::Page(Arc::new(Page {
                    id: 1,
                    url: None,
                    about: vec![vec!["Written over a single winter.".into()]],
                    notes: vec![],
                })),
                "nothing" => SongNotes::Nothing,
                "awaited" => SongNotes::Awaited,
                "no-token" => SongNotes::NoToken,
                other => panic!("no notes are named {other:?}"),
            });
        }
        let mut quality = Quality::default();
        let mut toasts = Toasts::default();
        toasts.push(
            Toast::new(
                "Saved: Kendrick Lamar & SZA - All The Stars (0m26-0m41) 9x16.mp4",
                Duration::from_secs(8),
            )
            .detail("Click to open the folder")
            .warning(Some("no audio: file not found".into())),
        );
        let progress = Progress {
            title: "Exporting 9:16 (1/2) · 42%".into(),
            fraction: 0.21,
            queued: 2,
        };
        let player = PlayerState::snapshot(song, Duration::from_secs(30), PlayState::Playing);

        let frame = std::env::var("ENCORE_EXPORT_PANEL_FRAME");
        let frame = frame.unwrap_or_else(|_| "1920x1080".into());
        let (w, h) = frame.split_once('x').expect("<width>x<height>");
        let (w, h): (u32, u32) = (w.parse().expect("width"), h.parse().expect("height"));
        let mut r = Renderer::new([w, h]).expect("renderer");
        if let Ok(entry) = std::env::var("ENCORE_EXPORT_PANEL_DISPLAY_FONT") {
            let spec = crate::ui::fonts::FontSpec::parse(&entry, None);
            let font = crate::ui::fonts::resolve(&spec).expect("display font");
            crate::ui::fonts::install(r.ctx(), &font, None);
        }
        let cover = std::env::var_os("ENCORE_EXPORT_PANEL_COVER").map(|path| {
            let cover = image::open(path).expect("cover");
            art::upload(r.ctx(), "x.flac", art::cover_images(cover, None))
        });
        let art = cover.or_else(|| {
            let song = art_song?;
            let images = art::load_art_images(&crate::config::Config::from_env(), &song);
            Some(art::upload(r.ctx(), &song.file, images))
        });
        let art = ArtView {
            current: art.as_ref(),
            previous: None,
            fade: 1.0,
            artist_colours: false,
            switch: None,
        };
        let material = Material::new(art, tint);
        let light = is_light(theme_named("ENCORE_EXPORT_PANEL_THEME"), &art);
        let window = Vec2::new(w as f32, h as f32);
        let theme = PanelTheme::new(material.scheme().as_ref(), light, window);
        let mut pixels = Vec::new();
        for i in 0..15 {
            let px = r
                .render_frame(f64::from(i) / 30.0, 1.0 / 30.0, |ui| {
                    let view = View {
                        player: &player,
                        art,
                        next_cover: None,
                        artist_bg: false,
                        show_clock: true,
                        lyrics_enabled: true,
                        lyrics: lyrics.clone(),
                        singers: None,
                        notes: None,
                        notes_missing: false,
                        now: chrono::Local::now(),
                        capture: false,
                        motion: false,
                        tint,
                        skip_buttons: true,
                        lyrics_align: LyricsAlign::Right,
                        lyrics_flow: LyricsFlow::Stacked,
                        lyrics_writing: LyricsWriting::Ahead,
                        sizes: Default::default(),
                        up_next_size: 1.0,
                    };
                    classic::draw(ui, &view);
                    let ctx = ui.ctx().clone();
                    if shortcuts {
                        shortcuts::draw(&ctx, true, &theme, &material);
                    } else {
                        panel.show(&ctx, &theme, &material, &mut formats, &mut quality);
                        toasts.show(&ctx, &theme, Some(&progress));
                    }
                })
                .expect("frame");
            pixels = px.to_vec();
        }
        image::RgbaImage::from_raw(w, h, pixels)
            .expect("image")
            .save(&out)
            .expect("save");
    }
}
