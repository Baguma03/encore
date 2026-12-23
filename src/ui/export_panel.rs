//! Dialog for choosing a clip range, look and formats to export, plus the range rules behind it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use egui::epaint::{CornerRadius, Shadow};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Align2, Color32, CursorIcon, Frame, Id, Margin, Modal, Painter, Pos2, Rect, Response,
    RichText, ScrollArea, Sense, Stroke, Ui, Vec2,
};
use encore::genius::Page;
use encore::lyrics::{LyricLine, Lyrics, LyricsState, SongKey};

use super::fonts::TextLook;
use super::panel_theme::PanelTheme;
use super::{font_bold, font_light, with_alpha, SongLyrics};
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

const PANEL_WIDTH: f32 = 920.0;
/// Panels narrower than this stack the two columns.
const TWO_COLUMNS: f32 = 760.0;
/// Share of the width taken by the clip column.
const CLIP_SHARE: f32 = 0.54;
const COLUMN_GAP: f32 = 16.0;
const CARD_GAP: f32 = 12.0;
const CARD_PAD: f32 = 16.0;
const LIST_HEIGHT: f32 = 290.0;
const TIME_COLUMN: f32 = 48.0;
/// Width of the labels in front of chip rows.
const ROW_LABEL: f32 = 64.0;
pub(super) const PILL_HEIGHT: f32 = 38.0;
/// Radius of the range slider's handles, and how close a press must be to grab one.
const HANDLE_RADIUS: f32 = 8.0;
const HANDLE_REACH: f32 = 14.0;
/// Opacity of the scrim over the layout.
const BACKDROP: f32 = 130.0 / 255.0;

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

/// Hint on an option only the layouts with a capability have, e.g. "Encore Classic style only".
fn styles_only(has: fn(&LayoutSpec) -> bool) -> String {
    let names: Vec<_> = Layout::all().filter(|l| has(l)).map(|l| l.name).collect();
    format!("{} style only", names.join(", "))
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
            theme: PanelTheme::PLAIN,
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

    /// Draws the dialog over everything else in the colours of `theme`; `formats` and `quality`
    /// are the session's choices.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        theme: &PanelTheme,
        formats: &mut Vec<Aspect>,
        quality: &mut Quality,
    ) -> PanelResult {
        self.theme = *theme;
        theme.scope(ctx, || self.show_modal(ctx, formats, quality))
    }

    fn show_modal(
        &mut self,
        ctx: &egui::Context,
        formats: &mut Vec<Aspect>,
        quality: &mut Quality,
    ) -> PanelResult {
        let t = self.theme;
        let frame = Frame::new()
            .fill(t.surface)
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(20)
            .inner_margin(Margin::same(24))
            .shadow(Shadow {
                offset: [0, 12],
                blur: 48,
                spread: 0,
                color: Color32::from_black_alpha(140),
            });
        let modal = Modal::new(Id::unique("export-panel"))
            .frame(frame)
            .backdrop_color(with_alpha(t.scrim, BACKDROP))
            .show(ctx, |ui| {
                let width = PANEL_WIDTH
                    .min(ctx.content_rect().width() - 80.0)
                    .max(300.0);
                ui.set_width(width);
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                self.contents(ui, formats, quality)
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
        self.header(ui);
        ui.add_space(16.0);
        let width = ui.available_width();
        if width < TWO_COLUMNS {
            self.clip_card(ui);
            ui.add_space(CARD_GAP);
            return self.settings_column(ui, formats, quality, None);
        }

        let clip_width = ((width - COLUMN_GAP) * CLIP_SHARE).round();
        let settings_width = width - clip_width - COLUMN_GAP;
        let mut result = PanelResult::Open;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = COLUMN_GAP;
            let clip = ui
                .vertical(|ui| {
                    ui.set_width(clip_width);
                    self.clip_card(ui);
                })
                .response
                .rect;
            ui.vertical(|ui| {
                ui.set_width(settings_width);
                result = self.settings_column(ui, formats, quality, Some(clip.bottom()));
            });
        });
        result
    }

    /// "Export clip", then the song's title and artist.
    fn header(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Export clip")
                    .font(font_bold(22.0))
                    .color(self.theme.heading),
            );
            let name: Vec<&str> = [&self.song.title, &self.song.artist]
                .into_iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            if !name.is_empty() {
                let text = format!("·  {}", name.join("  ·  "));
                ui.add(egui::Label::new(muted(&self.theme, &text, 16.0)).truncate());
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
        self.look_card(ui, formats);
        ui.add_space(CARD_GAP);
        let verdict = Verdict::of(self.start, self.end, self.layout.formats(formats).len());
        let output_bottom = bottom.map(|b| b - PILL_HEIGHT - CARD_GAP);
        self.output_card(ui, formats, quality, verdict, output_bottom);
        ui.add_space(CARD_GAP);
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if pill(ui, &t, "Export", true, verdict.can_export()).clicked() {
                result = PanelResult::Export(Box::new(self.request(formats, *quality)));
            }
            if pill(ui, &t, "Cancel", false, true).clicked() {
                result = PanelResult::Close;
            }
        });
        result
    }

    fn clip_card(&mut self, ui: &mut Ui) {
        let t = self.theme;
        card(ui, &t, None, |ui| {
            section_heading(ui, &t, "CLIP");
            self.line_list(ui);
            ui.add_space(4.0);
            self.range_slider(ui);
            self.range_rows(ui);
        });
    }

    fn look_card(&mut self, ui: &mut Ui, formats: &mut Vec<Aspect>) {
        let t = self.theme;
        card(ui, &t, None, |ui| {
            section_heading(ui, &t, "LOOK");
            ui.horizontal(|ui| {
                row_label(ui, &t, "Style");
                for layout in Layout::all() {
                    if chip(ui, &t, layout.name, self.layout == layout, true).clicked() {
                        self.layout = layout;
                        self.artist_bg = self.artist_bg_live.get(&layout).copied().unwrap_or(false);
                        self.lyrics_align = align_of(&self.lyrics_align_live, layout);
                    }
                }
            });
            ui.horizontal(|ui| {
                row_label(ui, &t, "Size");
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
            ui.horizontal(|ui| {
                row_label(ui, &t, "Lyrics");
                let enabled = self.layout.aligns_lyrics;
                for align in LyricsAlign::ALL {
                    let on = self.lyrics_align == align;
                    let chip = chip(ui, &t, align.display_name(), on, enabled);
                    let chip = if enabled {
                        chip
                    } else {
                        chip.on_hover_text(styles_only(|l| l.aligns_lyrics))
                    };
                    if chip.clicked() {
                        self.lyrics_align = align;
                    }
                }
            });
            // A style whose lyrics are written out has their timing in place of the flow.
            ui.horizontal(|ui| {
                if self.layout.writes_lyrics {
                    row_label(ui, &t, "Writing");
                    for writing in LyricsWriting::ALL {
                        let on = self.lyrics_writing == writing;
                        if chip(ui, &t, writing.display_name(), on, true).clicked() {
                            self.lyrics_writing = writing;
                        }
                    }
                    return;
                }
                row_label(ui, &t, "Flow");
                let enabled = self.layout.flows_lyrics;
                for flow in LyricsFlow::ALL {
                    let on = self.lyrics_flow == flow;
                    let chip = chip(ui, &t, flow.display_name(), on, enabled);
                    let chip = if enabled {
                        chip
                    } else {
                        chip.on_hover_text(styles_only(|l| l.flows_lyrics))
                    };
                    if chip.clicked() {
                        self.lyrics_flow = flow;
                    }
                }
            });
            let cell = cell_width(ui);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0 * CELL_GAP;
                if switch_cell(ui, &t, "Motion", self.motion, true, cell).clicked() {
                    self.motion = !self.motion;
                }
                let can = self.can_use_artist_image();
                let on = self.artist_bg && can;
                if switch_cell(ui, &t, "Artist background", on, can, cell).clicked() {
                    self.artist_bg = !self.artist_bg;
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0 * CELL_GAP;
                if switch_cell(ui, &t, "Album colours", self.tint, true, cell).clicked() {
                    self.tint = !self.tint;
                }
                let can = self.can_have_notes(formats);
                let on = self.notes_on && can;
                let switch = switch_cell(ui, &t, "Genius notes", on, can, cell);
                let switch = if self.layout.shows_notes {
                    switch
                } else {
                    switch.on_hover_text(styles_only(|l| l.shows_notes))
                };
                if switch.clicked() {
                    self.notes_on = !self.notes_on;
                }
            });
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
            section_heading(ui, &t, "OUTPUT");
            let cell = cell_width(ui);
            ui.horizontal(|ui| {
                if switch_cell(ui, &t, "Audio", self.with_audio, true, cell).clicked() {
                    self.with_audio = !self.with_audio;
                }
            });
            ui.horizontal(|ui| {
                row_label(ui, &t, "Quality");
                for q in Quality::ALL {
                    let name = match q {
                        Quality::Share => "Share",
                        Quality::High => "High",
                    };
                    if chip(ui, &t, name, *quality == q, true)
                        .on_hover_text(q.display_name())
                        .clicked()
                    {
                        *quality = q;
                    }
                }
                let bytes = self.estimate_bytes(formats, *quality);
                if bytes > 0 {
                    ui.add_space(4.0);
                    ui.label(muted(&t, &format!("~{}", fmt_size(bytes)), 14.0));
                }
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
                notes.push("No artist image for this artist.".to_owned());
            }
            if self.layout.shows_notes {
                notes.extend(self.without_notes(formats).map(str::to_owned));
            }
            if self.with_audio && !self.audio_found {
                notes.push("No audio file found — the clip will be silent.".to_owned());
            }
            if !notes.is_empty() || verdict.message().is_some() {
                ui.add_space(-2.0);
                ui.spacing_mut().item_spacing.y = 4.0;
            }
            for note in notes {
                ui.label(muted(&t, &note, 13.0));
            }
            if let Some(msg) = verdict.message() {
                ui.label(
                    RichText::new(msg)
                        .font(font_light(13.0))
                        .color(with_alpha(t.warning, 0.9)),
                );
            }
        });
    }

    /// The song's lyric lines in a fixed-height box, the lines in the clip highlighted; a
    /// message in their place without synced lyrics.
    fn line_list(&mut self, ui: &mut Ui) {
        let t = self.theme;
        let box_height = LIST_HEIGHT + 8.0;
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
            let (rect, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), box_height), Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(rect, 12, t.layer(5));
            let mut job = LayoutJob::simple(
                text.to_owned(),
                font_light(14.0),
                with_alpha(t.heading, 0.5),
                rect.width() - 64.0,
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
        Frame::new()
            .fill(t.layer(5))
            .corner_radius(12)
            .inner_margin(Margin::same(4))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .max_height(LIST_HEIGHT)
                    .min_scrolled_height(LIST_HEIGHT)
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
        ui.add_space(-2.0);
        ui.label(muted(&t, hint, 12.5));
    }

    /// A bar over the whole song with a handle at each end of the clip and a tick at every
    /// lyric line. Handles and the range between them drag freely.
    fn range_slider(&mut self, ui: &mut Ui) {
        let t = self.theme;
        let span = self.span.as_secs_f64().max(1.0);
        let label_font = font_light(12.0);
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
            Vec2::new(ui.available_width(), 34.0),
            Sense::click_and_drag(),
        );
        let cy = rect.top() + 13.0;
        let inset = label_width + 12.0 + HANDLE_RADIUS;
        let bar = Rect::from_x_y_ranges(
            rect.left() + inset..=rect.right() - inset,
            cy - 2.0..=cy + 2.0,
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
                    let grab = pick_grab(p.x, sx, ex, HANDLE_REACH);
                    // A press on the bare track brings the nearer handle to it.
                    let pointer = match (grab_at(p.x, sx, ex, HANDLE_REACH), grab) {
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
            .and_then(|p| grab_at(p.x, sx, ex, HANDLE_REACH));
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
        let label_color = with_alpha(t.heading, 0.45);
        let [first, last] = labels;
        painter.text(
            Pos2::new(rect.left(), cy),
            Align2::LEFT_CENTER,
            first,
            label_font.clone(),
            label_color,
        );
        painter.text(
            Pos2::new(rect.right(), cy),
            Align2::RIGHT_CENTER,
            last,
            label_font,
            label_color,
        );
        painter.rect_filled(bar, 2, t.layer(28));
        for line in self.synced().unwrap_or_default() {
            if line.time > self.span {
                break;
            }
            let x = x_of(line.time);
            let inside = line.time >= self.start && line.time < self.end;
            let color = if inside { t.wash(150) } else { t.layer(60) };
            painter.line_segment(
                [Pos2::new(x, cy + 8.0), Pos2::new(x, cy + 13.0)],
                Stroke::new(1.0, color),
            );
        }
        let middle = active == Some(Grab::Middle);
        let range = Rect::from_x_y_ranges(sx..=ex.max(sx), bar.y_range())
            .expand2(Vec2::new(0.0, if middle { 1.0 } else { 0.0 }));
        painter.rect_filled(
            range,
            3,
            with_alpha(t.accent, if middle { 1.0 } else { 0.85 }),
        );
        for (grab, x) in [(Grab::Start, sx), (Grab::End, ex)] {
            let hot = ui.ctx().animate_bool_with_time(
                response.id.with(grab_key(grab)),
                active == Some(grab),
                0.12,
            );
            let center = Pos2::new(x, cy);
            let radius = HANDLE_RADIUS + 1.5 * hot;
            painter.circle_filled(
                center + Vec2::new(0.0, 1.0),
                radius + 2.5,
                Color32::from_black_alpha(60),
            );
            painter.circle_filled(center, radius, t.accent);
            painter.circle_filled(center, 2.5, with_alpha(t.on_accent, 0.6 + 0.4 * hot));
        }
    }

    /// Start and end times with nudge buttons, and the clip length.
    fn range_rows(&mut self, ui: &mut Ui) {
        let t = self.theme;
        let step = nudge_step(ui.input(|i| i.modifiers.shift)).as_secs_f64();
        for grab in [Grab::Start, Grab::End] {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (label, at) = match grab {
                    Grab::Start => ("Start", self.start),
                    _ => ("End", self.end),
                };
                row_label(ui, &t, label);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(70.0, 30.0), Sense::hover());
                ui.painter().text(
                    rect.left_center(),
                    Align2::LEFT_CENTER,
                    fmt_precise(at),
                    font_bold(15.0),
                    t.heading,
                );
                for (text, sign) in [("−", -1.0), ("+", 1.0)] {
                    let hint = "0.5 s · Shift: 5 s";
                    if nudge(ui, &t, text).on_hover_text(hint).clicked() {
                        let range = (self.start, self.end);
                        self.set_range(drag_range(range, grab, sign * step, self.span));
                    }
                }
                if grab == Grab::End {
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let len = self.end.saturating_sub(self.start);
                        ui.label(value(&t, &fmt_precise(len)));
                        ui.label(muted(&t, "Length", 14.0));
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
    let pad = Vec2::new(10.0, 6.0);
    let selected = clip.filter(|&(a, b)| (a..=b).contains(&i));
    let text = match line.text.trim() {
        "" => "• • •",
        t => t,
    };
    let color = if selected.is_some() {
        t.heading
    } else {
        with_alpha(t.heading, 0.55)
    };
    let galley = ui.painter().layout(
        text.to_owned(),
        font_light(15.0),
        color,
        width - TIME_COLUMN - 2.0 * pad.x,
    );
    let height = galley.size().y + 2.0 * pad.y;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let painter = ui.painter();
    if let Some((a, b)) = selected {
        let r = 10;
        let radius = CornerRadius {
            nw: if i == a { r } else { 0 },
            ne: if i == a { r } else { 0 },
            sw: if i == b { r } else { 0 },
            se: if i == b { r } else { 0 },
        };
        let fill = if response.hovered() { 34 } else { 26 };
        painter.rect_filled(rect, radius, t.wash(fill));
    } else if response.hovered() {
        painter.rect_filled(rect, 10, t.layer(10));
    }
    painter.text(
        Pos2::new(rect.left() + pad.x, rect.top() + pad.y + 2.0),
        Align2::LEFT_TOP,
        super::fmt_time(line.time),
        font_light(12.0),
        with_alpha(t.heading, 0.4),
    );
    painter.galley(
        Pos2::new(rect.left() + pad.x + TIME_COLUMN, rect.top() + pad.y),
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

pub(super) fn muted(t: &PanelTheme, text: &str, size: f32) -> RichText {
    RichText::new(text)
        .font(font_light(size))
        .color(with_alpha(t.heading, 0.55))
}

fn value(t: &PanelTheme, text: &str) -> RichText {
    RichText::new(text).font(font_bold(15.0)).color(t.heading)
}

/// A section card: a softly lighter rounded box. With `bottom`, it reaches down at least that far.
pub(super) fn card<R>(
    ui: &mut Ui,
    t: &PanelTheme,
    bottom: Option<f32>,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    Frame::new()
        .fill(t.layer(7))
        .stroke(Stroke::new(1.0, t.layer(12)))
        .corner_radius(14)
        .inner_margin(Margin::same(CARD_PAD as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(bottom) = bottom {
                ui.set_min_height(bottom - CARD_PAD - 1.0 - ui.max_rect().top());
            }
            ui.spacing_mut().item_spacing.y = 10.0;
            add(ui)
        })
        .inner
}

/// Small, spaced-out uppercase heading of a card.
pub(super) fn section_heading(ui: &mut Ui, t: &PanelTheme, text: &str) {
    let job = LayoutJob::single_section(
        text.to_owned(),
        TextFormat {
            font_id: font_bold(11.5),
            extra_letter_spacing: 1.5,
            color: with_alpha(t.heading, 0.45),
            ..Default::default()
        },
    );
    ui.add(egui::Label::new(job).selectable(false));
}

/// Muted label of fixed width in front of a row of controls.
fn row_label(ui: &mut Ui, t: &PanelTheme, text: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ROW_LABEL, 30.0), Sense::hover());
    ui.painter().text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        text,
        font_light(14.0),
        with_alpha(t.heading, 0.55),
    );
}

/// Half the gap between two switch cells.
const CELL_GAP: f32 = 12.0;

/// Width of a switch cell when two share a row of `ui`.
fn cell_width(ui: &Ui) -> f32 {
    (ui.available_width() - 2.0 * CELL_GAP) / 2.0
}

/// Clickable rect of `size` with a pointing-hand cursor, or hover-only when disabled.
pub(super) fn hit(ui: &mut Ui, size: Vec2, enabled: bool) -> (Rect, Response) {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let response = if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    };
    (rect, response)
}

/// Side of a [`nudge`] button.
pub(super) const NUDGE_SIZE: f32 = 26.0;

/// Small square ± button.
fn nudge(ui: &mut Ui, t: &PanelTheme, text: &str) -> Response {
    let (rect, response) = hit(ui, Vec2::splat(NUDGE_SIZE), true);
    paint_nudge(ui.painter(), t, rect, text, response.hovered());
    response
}

/// Paints a ± button over `rect`.
pub(super) fn paint_nudge(
    painter: &Painter,
    t: &PanelTheme,
    rect: Rect,
    text: &str,
    hovered: bool,
) {
    let fill = if hovered { 36 } else { 20 };
    painter.rect_filled(rect, 8, t.wash(fill));
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        font_bold(16.0),
        t.heading,
    );
}

/// Toggleable chip for a format or style, at least 64 points wide; dimmed and inert when not
/// `enabled`.
pub(super) fn chip(ui: &mut Ui, t: &PanelTheme, text: &str, on: bool, enabled: bool) -> Response {
    let text_width = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font_bold(14.0), t.heading)
        .size()
        .x;
    let (rect, response) = hit(ui, Vec2::new((text_width + 24.0).max(64.0), 30.0), enabled);
    let mut painter = ui.painter().clone();
    if !enabled {
        painter.multiply_opacity(0.35);
    }
    if on {
        painter.rect_filled(rect, 15, with_alpha(t.accent, 0.92));
    } else {
        let fill = if enabled && response.hovered() {
            22
        } else {
            10
        };
        painter.rect_filled(rect, 15, t.layer(fill));
        painter.rect_stroke(
            rect,
            15,
            Stroke::new(1.0, t.layer(30)),
            egui::StrokeKind::Inside,
        );
    }
    let color = if on {
        t.on_accent
    } else {
        with_alpha(t.heading, 0.8)
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        font_bold(14.0),
        color,
    );
    response
}

/// A label with an iOS-style on/off switch at the right of a cell `width` wide; the whole cell
/// is clickable, and the caller flips the setting when it is clicked. Dimmed and inert when not
/// `enabled`.
pub(super) fn switch_cell(
    ui: &mut Ui,
    t: &PanelTheme,
    label: &str,
    on: bool,
    enabled: bool,
    width: f32,
) -> Response {
    let (rect, response) = hit(ui, Vec2::new(width, 28.0), enabled);
    let on_t = ui.ctx().animate_bool_with_time(response.id, on, 0.15);
    let mut painter = ui.painter().clone();
    if !enabled {
        painter.multiply_opacity(0.4);
    }
    let hover = enabled && response.hovered();
    painter.text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        label,
        font_light(15.0),
        with_alpha(t.heading, if hover { 1.0 } else { 0.9 }),
    );
    let track = Rect::from_min_size(
        Pos2::new(rect.right() - 40.0, rect.center().y - 12.0),
        Vec2::new(40.0, 24.0),
    );
    let off = t.layer(if hover { 56 } else { 40 });
    let lit = with_alpha(t.accent, 0.9);
    painter.rect_filled(track, 12, off.lerp_to_gamma(lit, on_t));
    let x = track.left() + 12.0 + on_t * (track.width() - 24.0);
    let knob = if on_t > 0.5 { t.on_accent } else { t.heading };
    painter.circle_filled(Pos2::new(x, track.center().y), 9.0, knob);
    response
}

/// Rounded button: `accent` is filled with the theme's accent, otherwise a translucent ghost.
pub(super) fn pill(
    ui: &mut Ui,
    t: &PanelTheme,
    text: &str,
    accent: bool,
    enabled: bool,
) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font_bold(15.0), t.heading);
    let size = Vec2::new(galley.size().x + 40.0, PILL_HEIGHT);
    let (rect, response) = hit(ui, size, enabled);
    let hovered = enabled && response.hovered();
    let (fill, color) = if accent {
        (
            with_alpha(t.accent, if hovered { 1.0 } else { 0.9 }),
            t.on_accent,
        )
    } else {
        (t.wash(if hovered { 30 } else { 16 }), t.heading)
    };
    let alpha = if enabled { 1.0 } else { 0.35 };
    let painter = ui.painter();
    painter.rect_filled(rect, PILL_HEIGHT / 2.0, with_alpha(fill, alpha));
    painter.galley_with_override_text_color(
        rect.center() - galley.size() / 2.0,
        galley,
        with_alpha(color, alpha),
    );
    response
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
    }

    impl Screen {
        fn new() -> Self {
            let ctx = egui::Context::default();
            crate::ui::install_fonts(&ctx);
            Self { ctx, time: 0.0 }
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
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0))),
                    time: Some(self.time),
                    events,
                    ..Default::default()
                };
                let mut output = self.ctx.run_ui(input, |ui| {
                    let theme = PanelTheme::PLAIN;
                    let (mut formats, mut quality) = (formats.to_vec(), Quality::default());
                    panel.show(ui.ctx(), &theme, &mut formats, &mut quality);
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
            // The style is named in a hint once the pointer rests on the switch.
            screen.shapes(&mut panel, formats, vec![egui::Event::PointerMoved(pos)]);
            let shapes = screen.shapes(&mut panel, formats, vec![]);
            let hint = shapes.iter().any(|shape| match shape {
                egui::Shape::Text(text) => text.galley.text() == "Handwritten style only",
                _ => false,
            });
            assert_eq!(hint, reason.is_none(), "{reason:?}");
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
    use crate::ui::toasts::{Progress, Toast, Toasts};
    use crate::ui::{classic, shortcuts, ArtView, View};

    /// Renders the panel and toasts over the Classic layout to the PNG named by
    /// `ENCORE_EXPORT_PANEL_SNAPSHOT`, or `export-panel.png` in the temp folder.
    /// `ENCORE_EXPORT_PANEL_STYLE=<layout id>` picks a style other than Vibrant, and
    /// `ENCORE_EXPORT_PANEL_LYRICS=none` shows a song without lyrics.
    /// `ENCORE_EXPORT_PANEL_SONG=<file>` loads the art of that MPD file, which the layout and
    /// the panel take their colours from; `ENCORE_EXPORT_PANEL_TINT=off` turns album colours
    /// off. `ENCORE_EXPORT_PANEL_SHORTCUTS=on` draws the shortcuts overlay instead of the panel.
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
        let art = art_song.map(|s| {
            let images = art::load_art_images(&crate::config::Config::from_env(), &s);
            art::upload(r.ctx(), &s.file, images)
        });
        let art = ArtView {
            current: art.as_ref(),
            previous: None,
            fade: 1.0,
            artist_colours: false,
            switch: None,
        };
        let theme = PanelTheme::new(&art.scheme(), tint);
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
                        shortcuts::draw(&ctx, true, &theme);
                    } else {
                        panel.show(&ctx, &theme, &mut formats, &mut quality);
                        toasts.show(&ctx, Some(&progress));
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
