//! The Export page: the part of a song that becomes a clip, how the clip looks, and the files that
//! are made of it, with the rules behind the range.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use egui::emath::GuiRounding;
use egui::style::ScrollAnimation;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align, Align2, Color32, CursorIcon, Galley, Pos2, Rangef, Rect, ScrollArea, Sense, Stroke, Ui,
    UiBuilder, Vec2,
};
use encore::genius::Page;
use encore::lyrics::{LyricLine, Lyrics, LyricsState, SongKey};

use super::Choice;
use crate::config::{LyricsAlign, LyricsFlow, LyricsWriting};
use crate::export::{Aspect, ExportRequest, Quality};
use crate::layout::{Layout, LayoutSpec};
use crate::player::SongInfo;
use crate::ui::fonts::TextLook;
use crate::ui::kit::{
    self, beside_icons, body_font, hit_at, line_font, main_button, nudge, paint_progress, section,
    section_height, segmented, segmented_width, setting_row, small_bold_font, small_button,
    small_button_size, small_font, switch_row, text_width, words, words_height, Fade, Icon,
    Material, Setting, TimeText, Word, COLUMN_GAP, CONTROL_HEIGHT, GAP_L, GAP_M, GAP_S, GAP_XL,
    MAIN_HEIGHT, PAGE_PAD, PROGRESS, SMALL_HEIGHT, WELL_REACH,
};
use crate::ui::panel_theme::PanelTheme;
use crate::ui::toasts::Progress;
use crate::ui::widgets::lerp;
use crate::ui::{blend, SongLyrics};

/// Longest clip that can be exported.
pub const MAX_CLIP: Duration = Duration::from_secs(180);
/// Clips longer than this get a warning.
const LONG_CLIP: Duration = Duration::from_secs(90);
/// Shortest range the slider, the nudge buttons and the position of the song leave.
const MIN_CLIP: Duration = Duration::from_millis(500);
/// Lead-in before the first picked line.
const LEAD_IN: Duration = Duration::from_millis(500);
/// Step of the start and end nudge buttons, and with Shift held.
const NUDGE: Duration = Duration::from_millis(500);
const NUDGE_SHIFT: Duration = Duration::from_secs(5);
/// Clip length after the last line when nothing follows it and the song length is unknown.
const LAST_LINE_TAIL: Duration = Duration::from_secs(5);
/// Clip length when only one end of the range is known.
const DEFAULT_CLIP: Duration = Duration::from_secs(15);
const EXPORT_FPS: u32 = 30;

/// Share of the width that the clip takes beside the settings.
const CLIP_SHARE: f32 = 0.424;
/// The most room between two sections, the least where the page has all of its padding, and the
/// least before the sections scroll, which is also the least before what starts the export.
const GAPS: [f32; 3] = [48.0, 28.0, 10.0];
/// Room between two settings side by side, where there is room for it.
const PAIR_GAP: f32 = 48.0;
/// Least width of a setting beside another one.
const LEAST_CELL: f32 = 180.0;
/// Share of the page's height that the list of lines has in one column, and its limits.
const LIST_SHARE: f32 = 0.4;
const LIST_HEIGHTS: [f32; 2] = [150.0, 290.0];
/// Height of the line that says whose lyrics these are.
const NOTICE: f32 = 48.0;
/// From the bottom of the lyrics' area to the middle of the range slider and to that of the length
/// below it, and to the end of the list above them.
const SLIDER_RISE: f32 = 66.0;
const LENGTH_RISE: f32 = 36.0;
const LIST_RISE: f32 = 90.0;
/// Room above the first line and below the last one.
const LIST_PAD: [f32; 2] = [20.0, 12.0];
/// Height of a lyric line on one row, and where the upright line and the words are, from the left
/// edge of the times.
const LINE_HEIGHT: f32 = 38.0;
const RAIL_X: f32 = 44.0;
const WORDS_X: f32 = 66.0;
/// Opacity of 255 of the line below settings that go on there, and how much more there is to scroll
/// to where it has all of that.
const MORE_INK: u8 = 36;
const MORE: f32 = 24.0;
/// Thickness of the upright line and of the part of it that is in the clip, how far it goes beyond
/// the first and the last line, and its opacity of 255.
const RAIL: [f32; 2] = [2.0, 3.0];
const RAIL_END: f32 = 8.0;
const RAIL_INK: u8 = 26;
/// Opacity of a line beside the clip, how much each further one has less, and the least.
const NEAR: f32 = 0.78;
const FURTHER: f32 = 0.12;
const FAINT: f32 = 0.42;
/// Radius of the handles on the upright line and of those on the slider, how much a handle grows
/// under the pointer, and the side of the area that takes the pointer.
const RAIL_HANDLE: f32 = 6.5;
const SLIDER_HANDLE: f32 = 8.0;
const HANDLE_LIT: f32 = 1.18;
const HANDLE_AREA: f32 = 28.0;
/// How close to the end of the list a dragged handle scrolls it, and how many times the way beyond
/// that it scrolls in a second.
const SCROLL_ZONE: f32 = 24.0;
const SCROLL_SPEED: f32 = 12.0;
/// The slider's thickness, its opacity of 255 outside the clip, and how close a press must be to a
/// handle to grab it.
const SLIDER_TRACK: f32 = 4.0;
const SLIDER_INK: u8 = 46;
const SLIDER_REACH: f32 = 14.0;
/// Height of the start and the end of the clip with what changes them.
const TIMES: f32 = 72.0;
/// Room between less and more.
const NUDGE_GAP: f32 = 4.0;

const NO_ARTIST_IMAGE: &str = "No picture found";
const NO_AUDIO: &str = "No audio file found";

/// Clip range for lyric lines `first..=last`: from just before the first line to the start of
/// the line after the last one, the song end, or a few seconds past the last line.
fn range_for_lines(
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
struct Selection {
    anchor: usize,
    other: usize,
    awaiting_end: bool,
}

impl Selection {
    fn bounds(&self) -> (usize, usize) {
        (self.anchor.min(self.other), self.anchor.max(self.other))
    }
}

/// Selection after clicking line `index`, with `extend` when shift is held.
fn select(prev: Option<Selection>, index: usize, extend: bool) -> Selection {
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
fn grab_at(x: f32, start_x: f32, end_x: f32, reach: f32) -> Option<Grab> {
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
fn pick_grab(x: f32, start_x: f32, end_x: f32, reach: f32) -> Grab {
    grab_at(x, start_x, end_x, reach).unwrap_or(if (x - start_x).abs() <= (x - end_x).abs() {
        Grab::Start
    } else {
        Grab::End
    })
}

/// The range `from` with `grab` moved by `delta` seconds, within a song of length `song`. The
/// handles stay at least [`MIN_CLIP`] and at most [`MAX_CLIP`] apart; moving the middle keeps
/// the length and stops at the ends of the song.
fn drag_range(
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
fn nudge_step(shift: bool) -> Duration {
    if shift {
        NUDGE_SHIFT
    } else {
        NUDGE
    }
}

/// Whether a clip can be exported, and what to tell the user about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Ready,
    /// Exportable, but long.
    Long,
    Empty,
    TooLong,
    NoFormat,
}

impl Verdict {
    fn of(start: Duration, end: Duration, formats: usize) -> Self {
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

    fn can_export(self) -> bool {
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

/// The range `from` with its start or its end at `now`, within a song of length `song`. The other
/// end stays where it is, unless it is on the wrong side: then it comes along and the length stays.
fn set_to(
    from: (Duration, Duration),
    grab: Grab,
    now: Duration,
    song: Option<Duration>,
) -> (Duration, Duration) {
    let (start, end) = from;
    let song = song.unwrap_or(Duration::MAX);
    let length = end.saturating_sub(start).clamp(MIN_CLIP, MAX_CLIP);
    if grab == Grab::End {
        let end = now.min(song).max(MIN_CLIP);
        let start = if start + MIN_CLIP <= end {
            start
        } else {
            end.saturating_sub(length)
        };
        (start, end)
    } else {
        let start = now.min(song.saturating_sub(MIN_CLIP));
        let end = if start + MIN_CLIP <= end {
            end
        } else {
            (start + length).min(song)
        };
        (start, end)
    }
}

/// The range after the handle `grab` of the upright line has been dragged to the line `to`, from
/// `range` and the lines `chosen` (first, last) that it had. The other end stays as it is. Dragged
/// past that one's line, the handle becomes the other end of a range that starts or ends there.
fn drag_lines(
    lines: &[LyricLine],
    chosen: (usize, usize),
    range: (Duration, Duration),
    grab: Grab,
    to: usize,
    song: Option<Duration>,
) -> (Duration, Duration) {
    let (first, last) = chosen;
    match grab {
        Grab::End if to == last => range,
        Grab::End if to < first => range_for_lines(lines, to, first, song),
        Grab::End => (range.0, range_for_lines(lines, first, to, song).1),
        _ if to == first => range,
        _ if to > last => range_for_lines(lines, last, to, song),
        _ => (range_for_lines(lines, to, last, song).0, range.1),
    }
}

/// The first and the last of the `lines` that are sung in a range: those that begin in it, or else
/// the one that goes on through it.
fn lines_in(lines: &[LyricLine], range: (Duration, Duration)) -> Option<(usize, usize)> {
    let within = |line: &LyricLine| line.time >= range.0 && line.time < range.1;
    let first = lines.iter().position(within);
    let last = lines.iter().rposition(within);
    first.zip(last).or_else(|| {
        let before = lines.partition_point(|line| line.time <= range.0);
        before.checked_sub(1).map(|i| (i, i))
    })
}

/// How long a clip is, in words, and how many lines it has: "1 minute 5 seconds, 12 lines".
fn length_words(length: Duration, lines: usize) -> String {
    let tenths = (length.as_millis() + 50) / 100;
    let (minutes, rest) = (tenths / 600, tenths % 600);
    let some = |count: String, one: &str| {
        let s = if count == "1" { "" } else { "s" };
        format!("{count} {one}{s}")
    };
    let mut words = vec![];
    if minutes > 0 {
        words.push(some(minutes.to_string(), "minute"));
    }
    if rest > 0 || minutes == 0 {
        let seconds = match rest % 10 {
            0 => (rest / 10).to_string(),
            tenth => format!("{}.{tenth}", rest / 10),
        };
        words.push(some(seconds, "second"));
    }
    let length = words.join(" ");
    match lines {
        0 => length,
        lines => format!("{length}, {}", some(lines.to_string(), "line")),
    }
}

/// Formats a song position as `m:ss.t`.
fn fmt_precise(d: Duration) -> String {
    let tenths = (d.as_millis() + 50) / 100;
    let secs = tenths / 10;
    format!("{}:{:02}.{}", secs / 60, secs % 60, tenths % 10)
}

/// Formats a byte count as `12 MB`, or `0.8 MB` below 10 MB.
fn fmt_size(bytes: u64) -> String {
    let mb = bytes as f64 / 1_000_000.0;
    if mb < 10.0 {
        format!("{mb:.1} MB")
    } else {
        format!("{mb:.0} MB")
    }
}

/// The display's live settings, which a clip starts from.
#[derive(Clone)]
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

/// What is known about the Genius notes for a clip's song and lyrics.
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

/// The alignment of `layout` in `live`, else the layout's own default.
fn align_of(live: &HashMap<Layout, LyricsAlign>, layout: Layout) -> LyricsAlign {
    live.get(&layout).copied().unwrap_or(layout.lyrics_align)
}

/// What the page sets of a clip.
#[derive(PartialEq)]
struct Choices {
    range: (Duration, Duration),
    selection: Option<Selection>,
    layout: Layout,
    switches: [bool; 5],
    lyrics: (LyricsAlign, LyricsFlow, LyricsWriting),
}

/// Which files there are for a song.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Files {
    /// A picture of the artist.
    pub artist: bool,
    /// The song's own audio file.
    pub audio: bool,
}

/// A drag on the range slider: what it holds, the range and the pointer's song position when
/// it started.
#[derive(Clone, Copy, Debug)]
struct Drag {
    grab: Grab,
    from: (Duration, Duration),
    pointer: f64,
}

/// A drag of a handle on the upright line: which, the range and the lines in it when it started,
/// and the line that it is at.
#[derive(Clone, Copy, Debug)]
struct LineDrag {
    grab: Grab,
    from: (Duration, Duration),
    chosen: (usize, usize),
    to: usize,
}

/// What the list of lines scrolls to.
#[derive(Clone, Copy, Debug)]
enum Reveal {
    /// The lines of the clip, to the middle.
    Clip,
    /// The line at this end of the clip, as far as it takes.
    End(Grab),
}

/// A clip to be made: the song, the part of it and the look.
pub struct Clip {
    song: SongInfo,
    next: Option<SongInfo>,
    lyrics: SongLyrics,
    selection: Option<Selection>,
    start: Duration,
    end: Duration,
    /// The range has been chosen, so that it stays when the lyrics arrive.
    chosen: bool,
    /// Something was set on the page, or marks set the range. What the clip takes over from the
    /// display by itself does not count.
    changed: bool,
    /// Length the range slider spans: the song, or a stretch past the range when unknown.
    span: Duration,
    drag: Option<Drag>,
    line_drag: Option<LineDrag>,
    with_audio: bool,
    files: Files,
    layout: Layout,
    motion: bool,
    /// The live artist background setting of each layout, applied when a style is picked.
    artist_bg_live: HashMap<Layout, bool>,
    /// The live lyric alignment of each layout, applied when a style is picked.
    lyrics_align_live: HashMap<Layout, LyricsAlign>,
    artist_bg: bool,
    tint: bool,
    skip_buttons: bool,
    lyrics_align: LyricsAlign,
    lyrics_flow: LyricsFlow,
    lyrics_writing: LyricsWriting,
    text: TextLook,
    notes: SongNotes,
    /// Whether the clip is to have the notes when it can.
    notes_on: bool,
    reveal: Option<Reveal>,
}

impl Clip {
    /// Starts on the marked range if there is one, else on a stretch from `position` on, with the
    /// look of `live`. The lyrics are still to come.
    fn new(
        song: SongInfo,
        next: Option<SongInfo>,
        position: Duration,
        marks: Marks,
        live: LiveLook,
    ) -> Self {
        let marked = marks.range(song.duration);
        let (start, end) = marked.unwrap_or_else(|| {
            let start = Duration::from_millis(position.as_millis() as u64 / 500 * 500);
            let end = start + DEFAULT_CLIP;
            (start, song.duration.map_or(end, |song| end.min(song)))
        });
        let span = song.duration.filter(|length| !length.is_zero());
        Self {
            song,
            next,
            lyrics: SongLyrics {
                state: LyricsState::Loading,
                singers: None,
            },
            selection: None,
            start,
            end,
            chosen: marked.is_some(),
            changed: marked.is_some(),
            span: span.unwrap_or(end + MAX_CLIP),
            drag: None,
            line_drag: None,
            with_audio: true,
            files: Files::default(),
            layout: live.layout,
            motion: live.motion,
            artist_bg: live.artist_bg.get(&live.layout).copied().unwrap_or(false),
            artist_bg_live: live.artist_bg,
            tint: live.tint,
            skip_buttons: live.skip_buttons,
            lyrics_align: align_of(&live.lyrics_align, live.layout),
            lyrics_align_live: live.lyrics_align,
            lyrics_flow: live.lyrics_flow,
            lyrics_writing: live.lyrics_writing,
            text: live.text,
            notes: SongNotes::Awaited,
            notes_on: true,
            reveal: Some(Reveal::Clip),
        }
    }

    pub fn song(&self) -> &SongInfo {
        &self.song
    }

    /// Whether `song`, which is playing, is the one that the clip is of.
    fn is_of(&self, song: Option<&SongInfo>) -> bool {
        song.is_some_and(|song| song.file == self.song.file)
    }

    fn choices(&self) -> Choices {
        Choices {
            range: (self.start, self.end),
            selection: self.selection,
            layout: self.layout,
            switches: [
                self.motion,
                self.artist_bg,
                self.tint,
                self.notes_on,
                self.with_audio,
            ],
            lyrics: (self.lyrics_align, self.lyrics_flow, self.lyrics_writing),
        }
    }

    /// Takes the song's lyrics with their performers when they have arrived or are others than
    /// before. The range stays, unless it is only the one that the clip started with: then it
    /// becomes the line at `position`, which is that of the song while it plays.
    pub fn refresh_lyrics(&mut self, lyrics: &SongLyrics, position: Option<Duration>) {
        let singers = |lyrics: &SongLyrics| lyrics.singers.as_ref().map(Arc::as_ptr);
        let same = match (&self.lyrics.state, &lyrics.state) {
            // Those that are there stay until there are others.
            (_, LyricsState::Loading) | (LyricsState::NotFound, LyricsState::NotFound) => true,
            (LyricsState::Found(own), LyricsState::Found(new)) => {
                Arc::ptr_eq(own, new) && singers(&self.lyrics) == singers(lyrics)
            }
            _ => false,
        };
        if same {
            return;
        }
        let first = matches!(self.lyrics.state, LyricsState::Loading);
        self.lyrics = lyrics.clone();
        self.selection = None;
        self.line_drag = None;
        self.reveal = Some(Reveal::Clip);
        if let (LyricsState::Found(lyrics), Some(position)) = (&lyrics.state, position) {
            let line = lyrics.current_line(position);
            if let Some(line) = line.filter(|_| first && !self.chosen) {
                self.pick(line, false);
            }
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

    /// Takes over what of the display's look has changed from `before` to `now`. What was chosen
    /// for the clip alone stays.
    fn follow_look(&mut self, before: &LiveLook, now: &LiveLook) {
        self.artist_bg_live.clone_from(&now.artist_bg);
        self.lyrics_align_live.clone_from(&now.lyrics_align);
        if now.layout != before.layout && now.layout != self.layout {
            self.take_style(now.layout);
        } else {
            let layout = self.layout;
            let background = |look: &LiveLook| look.artist_bg.get(&layout).copied();
            if background(before) != background(now) {
                self.artist_bg = background(now).unwrap_or(false);
            }
            let align = |look: &LiveLook| align_of(&look.lyrics_align, layout);
            if align(before) != align(now) {
                self.lyrics_align = align(now);
            }
        }
        if before.motion != now.motion {
            self.motion = now.motion;
        }
        if before.tint != now.tint {
            self.tint = now.tint;
        }
        if before.lyrics_flow != now.lyrics_flow {
            self.lyrics_flow = now.lyrics_flow;
        }
        if before.lyrics_writing != now.lyrics_writing {
            self.lyrics_writing = now.lyrics_writing;
        }
        // The page has no choice of these.
        self.skip_buttons = now.skip_buttons;
        self.text = now.text.clone();
    }

    /// Takes the style `layout`, with the background and the alignment that the display has in it.
    fn take_style(&mut self, layout: Layout) {
        self.layout = layout;
        self.artist_bg = self.artist_bg_live.get(&layout).copied().unwrap_or(false);
        self.lyrics_align = align_of(&self.lyrics_align_live, layout);
    }

    /// The song to look up on Genius: the clip's, when it is to have the notes in one of `formats`.
    fn song_to_look_up(&self, formats: &[Aspect]) -> Option<SongKey> {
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
            SongNotes::NoToken => "No access token",
            _ if !self.has_room_for_notes(formats) => "16:9 only",
            SongNotes::Awaited => "Looking them up…",
            _ if self.page().is_none() => "None for this song",
            _ => return None,
        };
        Some(reason)
    }

    /// Whether the clip can have the notes.
    fn can_have_notes(&self, formats: &[Aspect]) -> bool {
        self.layout.shows_notes && self.without_notes(formats).is_none()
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

    /// The first and the last line of the clip.
    fn lines(&self) -> Option<(usize, usize)> {
        lines_in(self.synced()?, (self.start, self.end))
    }

    fn pick(&mut self, index: usize, extend: bool) {
        let sel = select(self.selection, index, extend);
        self.selection = Some(sel);
        self.chosen = true;
        if let Some(lines) = self.synced() {
            let (a, b) = sel.bounds();
            (self.start, self.end) = range_for_lines(lines, a, b, self.song.duration);
        }
    }

    /// Sets the range by time; the next line click starts a new selection.
    fn set_range(&mut self, range: (Duration, Duration)) {
        if range != (self.start, self.end) {
            (self.start, self.end) = range;
            self.selection = None;
            self.chosen = true;
        }
    }

    /// Sets the start or the end to `now`, where the song is.
    fn set_to_now(&mut self, grab: Grab, now: Duration) {
        let range = (self.start, self.end);
        self.set_range(set_to(range, grab, now, self.song.duration));
        if self.song.duration.is_none() {
            self.span = self.span.max(self.end);
        }
        self.reveal = Some(Reveal::End(grab));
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
        self.layout.artist_image && self.files.artist
    }

    /// Rough size of all files the export writes at `quality`.
    fn estimate_bytes(&self, formats: &[Aspect], quality: Quality) -> u64 {
        let secs = self.end.saturating_sub(self.start).as_secs_f64();
        let audio = self.with_audio && self.files.audio;
        self.layout
            .formats(formats)
            .iter()
            .map(|a| quality.estimate_bytes(a.size(), secs, audio))
            .sum()
    }

    /// Whether the clip can be exported in `formats`, and what there is to say about it.
    fn verdict(&self, formats: &[Aspect]) -> Verdict {
        Verdict::of(self.start, self.end, self.layout.formats(formats).len())
    }
}

/// What the app knows, in a frame in which the page shows, that its clip depends on.
pub struct Now<'a> {
    /// The song that is playing, the one after it and where it is.
    pub song: Option<&'a SongInfo>,
    pub next: Option<&'a SongInfo>,
    pub position: Duration,
    pub marks: Marks,
    pub look: LiveLook,
}

/// What the Export page keeps while the window is closed or on another page.
pub struct ExportPage {
    clip: Option<Clip>,
    /// The sizes that are ticked, and the quality, which outlast the clip.
    formats: Vec<Aspect>,
    quality: Quality,
    /// The marks and the look of the display when the page showed last.
    seen: Option<(Marks, LiveLook)>,
    /// The page showed in the frame before.
    here: bool,
    /// The clip has been exported. It still shows while the window fades out.
    done: bool,
}

impl Default for ExportPage {
    fn default() -> Self {
        Self {
            clip: None,
            formats: vec![Aspect::Portrait],
            quality: Quality::default(),
            seen: None,
            here: false,
            done: false,
        }
    }
}

impl ExportPage {
    /// Takes in what the app knows `now`, in every frame in which the page shows. Without a clip it
    /// starts one of the song that is playing. One that was kept gets what has changed since the
    /// page showed last; `files` tells which files there are for its song.
    ///
    /// When the page comes up while another song than the clip's is playing, that song gets a new
    /// clip if nobody changed the old one, or if it has marks that the page has not seen.
    pub fn follow(&mut self, now: Now<'_>, files: impl FnOnce(&SongInfo) -> Files) {
        if std::mem::take(&mut self.done) {
            self.clip = None;
        }
        let before = self.seen.replace((now.marks, now.look.clone()));
        let come = !std::mem::replace(&mut self.here, true);
        let seen = before.as_ref().map(|(marks, _)| *marks);
        // Marks go with their song, so that there can be none where the page has seen some.
        let marked = now.marks != Marks::default() && seen != Some(now.marks);
        self.clip.take_if(|clip| {
            let other = now.song.is_some() && !clip.is_of(now.song);
            come && other && (marked || !clip.changed)
        });
        if let Some(clip) = &mut self.clip {
            if come {
                clip.files = files(&clip.song);
            }
            if let Some((marks, look)) = &before {
                clip.follow_look(look, &now.look);
                let marked = now.marks.range(clip.song.duration);
                let marked = marked.filter(|_| *marks != now.marks && clip.is_of(now.song));
                if let Some(range) = marked {
                    clip.set_range(range);
                    clip.changed = true;
                    clip.reveal = Some(Reveal::Clip);
                }
            }
        } else if let Some(song) = now.song {
            let next = now.next.cloned();
            let mut clip = Clip::new(song.clone(), next, now.position, now.marks, now.look);
            clip.files = files(song);
            self.clip = Some(clip);
        }
    }

    /// The page does not show in this frame.
    pub fn leave(&mut self) {
        self.here = false;
    }

    pub fn clip(&mut self) -> Option<&mut Clip> {
        self.clip.as_mut()
    }

    /// Whether there is a clip to show and to change.
    pub fn has_clip(&self) -> bool {
        self.clip.is_some() && !self.done
    }

    /// The song whose notes the clip is to have.
    pub fn song_to_look_up(&self) -> Option<SongKey> {
        let clip = self.clip.as_ref().filter(|_| !self.done);
        clip.and_then(|clip| clip.song_to_look_up(&self.formats))
    }

    /// Sets the start or the end of the clip to `position`, where `song` is playing, as a mark of
    /// the app does, which are `marks` now. Returns whether the clip is of that song; if not,
    /// nothing changes.
    pub fn mark(&mut self, grab: Grab, position: Duration, song: &SongInfo, marks: Marks) -> bool {
        let clip = self.clip.as_mut().filter(|clip| clip.is_of(Some(song)));
        let Some(clip) = clip.filter(|_| !self.done) else {
            return false;
        };
        clip.set_to_now(grab, position);
        clip.changed = true;
        if let Some((seen, _)) = &mut self.seen {
            *seen = marks;
        }
        true
    }

    /// Ticks one more size.
    #[cfg(test)]
    pub fn tick(&mut self, aspect: Aspect) {
        self.formats.push(aspect);
    }

    /// What to export, if that is possible. The page starts over when it shows again.
    pub fn export(&mut self) -> Option<ExportRequest> {
        let clip = self.clip.as_ref().filter(|_| !self.done)?;
        if !clip.verdict(&self.formats).can_export() {
            return None;
        }
        let request = clip.request(&self.formats, self.quality);
        self.done = true;
        Some(request)
    }
}

/// Ticks `aspect` in `formats`, or takes the tick away.
fn toggle(formats: &mut Vec<Aspect>, aspect: Aspect) {
    if formats.contains(&aspect) {
        formats.retain(|&a| a != aspect);
    } else {
        formats.push(aspect);
    }
}

/// What is chosen on the page that it does not do itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    Export,
    Cancel,
    /// Start over with the song that is playing.
    PlayingSong,
}

/// Where the page is, and what goes on besides it.
#[derive(Clone, Copy)]
pub struct Place<'a> {
    pub material: &'a Material<'a>,
    /// The panel that it is on.
    pub panel: Rect,
    pub columns: usize,
    /// The song that is playing, and where it is.
    pub playing: Option<&'a SongInfo>,
    pub position: Duration,
    /// The export that is running.
    pub progress: Option<&'a Progress>,
}

/// A ui of its own over `rect`, whose contents are cut off there.
pub(super) fn part(ui: &mut Ui, name: &str, rect: Rect) -> Ui {
    let mut part = ui.new_child(UiBuilder::new().id_salt(name).max_rect(rect));
    part.shrink_clip_rect(rect);
    part
}

/// Draws `page` on its whole panel, scrolls what does not fit there and returns what is chosen.
pub fn show(
    ui: &mut Ui,
    t: &PanelTheme,
    page: &mut ExportPage,
    place: &Place<'_>,
) -> Option<Choice> {
    let asked = match &mut page.clip {
        Some(clip) => {
            let before = clip.choices();
            let mut draft = Draft {
                clip: &mut *clip,
                formats: &mut page.formats,
                quality: &mut page.quality,
            };
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let asked = if place.columns == 1 {
                draft.one_column(ui, t, place)
            } else {
                draft.two_columns(ui, t, place)
            };
            clip.changed |= clip.choices() != before;
            asked
        }
        None => {
            let room = place.panel.shrink(t.px(PAGE_PAD));
            let title = "Nothing to export yet";
            let hint = "Play a song, then choose here which part of it becomes a clip.";
            let ui = &mut part(ui, "nothing", room);
            kit::empty_state(ui, t, room.height(), Icon::Export, title, hint, None);
            None
        }
    };
    match asked? {
        Asked::Export => Some(Choice::Export),
        Asked::Cancel => Some(Choice::CancelExport),
        Asked::PlayingSong => {
            page.clip = None;
            ui.ctx().request_repaint();
            None
        }
    }
}

/// The sections beside the clip, or below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Style,
    Size,
    Lyrics,
    Picture,
    Output,
}

const PARTS: [Part; 5] = [
    Part::Style,
    Part::Size,
    Part::Lyrics,
    Part::Picture,
    Part::Output,
];

/// How many cells side by side, and how wide each is, for settings in a column `width` wide.
fn cells(t: &PanelTheme, width: f32) -> (usize, f32) {
    let least = t.px(LEAST_CELL);
    let half = |gap: f32| ((width - t.px(gap)) / 2.0).floor_ui();
    let widths = [half(PAIR_GAP), half(GAP_XL)];
    match widths.into_iter().find(|width| *width >= least) {
        Some(width) => (2, width),
        None => (1, width),
    }
}

/// Height of a row of settings.
fn row_height(t: &PanelTheme) -> f32 {
    Setting::on_page(Icon::Motion, "", "").height(t)
}

/// Height of `count` settings in a column `width` wide.
fn cells_height(t: &PanelTheme, count: usize, width: f32) -> f32 {
    let (columns, _) = cells(t, width);
    count.div_ceil(columns) as f32 * row_height(t)
}

/// Draws `count` settings in rows, each with `draw` in a cell of its own.
fn in_cells(ui: &mut Ui, t: &PanelTheme, count: usize, mut draw: impl FnMut(&mut Ui, usize)) {
    let width = ui.available_width();
    let (columns, cell) = cells(t, width);
    let size = Vec2::new(width, cells_height(t, count, width));
    let (all, _) = ui.allocate_exact_size(size, Sense::hover());
    let size = Vec2::new(cell, row_height(t));
    for i in 0..count {
        let (row, column) = (i / columns, i % columns);
        let left = if column == 0 {
            all.left()
        } else {
            all.right() - cell
        };
        let corner = Pos2::new(left, all.top() + row as f32 * size.y);
        let place = Rect::from_min_size(corner, size);
        draw(
            &mut ui.new_child(UiBuilder::new().id_salt(("cell", i)).max_rect(place)),
            i,
        );
    }
}

/// A clip with the choices that outlast it, while they are drawn.
struct Draft<'a> {
    clip: &'a mut Clip,
    formats: &'a mut Vec<Aspect>,
    quality: &'a mut Quality,
}

impl Draft<'_> {
    /// The clip above the settings, which all scroll. What starts the export stays below them.
    fn one_column(&mut self, ui: &mut Ui, t: &PanelTheme, place: &Place<'_>) -> Option<Asked> {
        let panel = place.panel;
        let column = panel.shrink2(Vec2::splat(t.px(PAGE_PAD)));
        let foot = t.px(MAIN_HEIGHT) + self.extras_height(ui, t, place, column.width());
        let end = panel.bottom() - t.px(GAP_XL);
        let foot = column.with_min_y(end - foot).with_max_y(end);
        let view = panel.with_max_y(foot.top() - t.px(GAP_L));
        let mut asked = None;
        scrolled(ui, t, view, column.x_range(), |ui| {
            ui.add_space(t.px(GAP_XL));
            let [least, most] = LIST_HEIGHTS.map(|height| t.px(height));
            let list = (LIST_SHARE * panel.height()).clamp(least, most);
            let notice = self.notice_height(t, place);
            let height = (notice + list + t.px(LIST_RISE)).round_ui();
            let size = Vec2::new(ui.available_width(), height);
            let (well, _) = ui.allocate_exact_size(size, Sense::hover());
            asked = self.well(ui, t, place, well);
            ui.add_space(t.px(GAP_M));
            let size = Vec2::new(ui.available_width(), t.px(TIMES));
            let (times, _) = ui.allocate_exact_size(size, Sense::hover());
            self.times(ui, t, place, times);
            for part in PARTS {
                ui.add_space(t.px(GAPS[1]));
                self.part(ui, t, part);
            }
            ui.add_space(t.px(GAP_L));
        });
        self.foot(ui, t, place, foot).or(asked)
    }

    /// The clip beside the settings, level at the top and at the bottom. Where the page is too low
    /// for the settings, they scroll above what starts the export.
    fn two_columns(&mut self, ui: &mut Ui, t: &PanelTheme, place: &Place<'_>) -> Option<Asked> {
        let panel = place.panel;
        let width = panel.width() - 2.0 * t.px(PAGE_PAD) - t.px(COLUMN_GAP);
        let left = (width * CLIP_SHARE).round_ui();
        let extras = self.extras_height(ui, t, place, width - left);
        let heights = PARTS.map(|part| self.part_height(ui, t, part, width - left));
        let sections: f32 = heights.iter().sum();
        let [most, usual, least] = GAPS.map(|gap| t.px(gap));
        // The room between two sections, where the one before the button is no less, unless there
        // is something to say above that.
        let between = |pad: f32| {
            let rest = panel.height() - 2.0 * t.px(pad) - t.px(MAIN_HEIGHT) - sections;
            let count = PARTS.len() as f32;
            let even = rest / count;
            if even >= extras + least {
                even
            } else {
                (rest - extras - least) / (count - 1.0)
            }
        };
        // A low page has less room around it.
        let pads = [(PAGE_PAD, usual), (GAP_XL, least), (GAP_L, least)];
        let fitting = pads.into_iter().find(|(pad, gap)| between(*pad) >= *gap);
        let pad = fitting.map_or(GAP_XL, |(pad, _)| pad);
        let page = panel.shrink2(Vec2::new(t.px(PAGE_PAD), t.px(pad)));

        let clip = page.with_max_x(page.left() + left);
        let times = clip.with_min_y(clip.bottom() - t.px(TIMES));
        let well = clip.with_min_y(panel.top() + t.px(pad / 2.0));
        let well = well.with_max_y(times.top() - t.px(GAP_M));
        let asked = self.well(ui, t, place, well);
        self.times(ui, t, place, times);

        let column = page.with_min_x(page.right() - (width - left));
        let foot = column.with_min_y(column.bottom() - t.px(MAIN_HEIGHT) - extras);
        if fitting.is_some() {
            let gap = between(pad).min(most).round_ui();
            let mut ui = ui.new_child(UiBuilder::new().id_salt("settings").max_rect(column));
            for (i, part) in PARTS.into_iter().enumerate() {
                if i > 0 {
                    ui.add_space(gap);
                }
                self.part(&mut ui, t, part);
            }
        } else {
            // Room for the pills beside the texts.
            let view = column.expand2(Vec2::new(t.px(GAP_L), 0.0));
            let view = view.with_min_y(panel.top());
            let view = view.with_max_y(foot.top() - t.px(GAP_L));
            scrolled(ui, t, view, column.x_range(), |ui| {
                ui.add_space(t.px(pad));
                for (i, part) in PARTS.into_iter().enumerate() {
                    if i > 0 {
                        ui.add_space(usual);
                    }
                    self.part(ui, t, part);
                }
            });
        }
        self.foot(ui, t, place, foot).or(asked)
    }

    fn styles(&self) -> Vec<Word> {
        let chosen = self.clip.layout;
        let styles = Layout::all().map(|style| Word::new(style.name, style == chosen));
        styles.collect()
    }

    fn sizes(&self) -> [Word; 3] {
        let layout = self.clip.layout;
        let chosen = layout.formats(self.formats);
        Aspect::ALL.map(|aspect| {
            let enabled = layout.supports(aspect);
            Word {
                enabled,
                tip: (!enabled).then(|| self.only_size().unwrap_or_default()),
                ..Word::new(aspect.display_name(), chosen.contains(&aspect))
            }
        })
    }

    /// What there is to say about a style that has one size.
    fn only_size(&self) -> Option<String> {
        let size = self.clip.layout.sole_aspect()?.display_name();
        Some(format!("{} is {size} only", self.clip.layout.name))
    }

    /// Where the lyrics are.
    fn places(&self) -> [Word; 4] {
        let layout = self.clip.layout;
        let why = || lacks(layout, "choice of alignment", |l| l.aligns_lyrics);
        LyricsAlign::ALL.map(|align| Word {
            enabled: layout.aligns_lyrics,
            tip: (!layout.aligns_lyrics).then(why),
            ..Word::new(align.display_name(), align == self.clip.lyrics_align)
        })
    }

    /// How the lyrics come. A style whose lyrics are written out has their timing in place of the
    /// flow.
    fn ways(&self) -> [Word; 3] {
        let clip = &*self.clip;
        let layout = clip.layout;
        if layout.writes_lyrics {
            return LyricsWriting::ALL
                .map(|way| Word::new(way.display_name(), way == clip.lyrics_writing));
        }
        LyricsFlow::ALL.map(|flow| Word {
            enabled: layout.flows_lyrics,
            tip: (!layout.flows_lyrics).then(|| lacks(layout, "lyrics flow", |l| l.flows_lyrics)),
            ..Word::new(flow.display_name(), flow == clip.lyrics_flow)
        })
    }

    /// Height of `part` in a column `width` wide.
    fn part_height(&self, ui: &Ui, t: &PanelTheme, part: Part, width: f32) -> f32 {
        let room = text_width(t, width);
        let words = |words: &[Word]| words_height(ui, t, words, room);
        let body = match part {
            Part::Style => words(&self.styles()),
            Part::Size => words(&self.sizes()),
            Part::Lyrics => words(&self.places()) + t.px(GAP_S) + words(&self.ways()),
            Part::Picture => cells_height(t, 4, width),
            Part::Output => cells_height(t, 2, width),
        };
        section_height(t) + body
    }

    fn part(&mut self, ui: &mut Ui, t: &PanelTheme, part: Part) {
        match part {
            Part::Style => {
                section(ui, t, Icon::Style, "Style");
                let clicked = pick_word(ui, t, &self.styles(), false);
                if let Some(style) = clicked.and_then(|i| Layout::all().nth(i)) {
                    if style != self.clip.layout {
                        self.clip.take_style(style);
                    }
                }
            }
            Part::Size => self.size(ui, t),
            Part::Lyrics => {
                section(ui, t, Icon::Alignment, "Lyrics");
                if let Some(i) = pick_word(ui, t, &self.places(), false) {
                    self.clip.lyrics_align = LyricsAlign::ALL[i];
                }
                ui.add_space(t.px(GAP_S));
                if let Some(i) = pick_word(ui, t, &self.ways(), false) {
                    if self.clip.layout.writes_lyrics {
                        self.clip.lyrics_writing = LyricsWriting::ALL[i];
                    } else {
                        self.clip.lyrics_flow = LyricsFlow::ALL[i];
                    }
                }
            }
            Part::Picture => self.picture(ui, t),
            Part::Output => self.output(ui, t),
        }
    }

    fn size(&mut self, ui: &mut Ui, t: &PanelTheme) {
        let heading = section(ui, t, Icon::Size, "Size");
        let only = self.only_size();
        let note = only.as_deref().unwrap_or("One file for each");
        let (at, font) = (heading.right_center(), small_font(t));
        let painter = ui.painter();
        painter.text(at, Align2::RIGHT_CENTER, note, font, t.muted);
        let clicked = pick_word(ui, t, &self.sizes(), true);
        // A style with one size leaves the choice as it is for the others.
        let Some(i) = clicked.filter(|_| only.is_none()) else {
            return;
        };
        toggle(self.formats, Aspect::ALL[i]);
    }

    /// The parts of the look that are on or off.
    fn picture(&mut self, ui: &mut Ui, t: &PanelTheme) {
        section(ui, t, Icon::Picture, "Picture");
        let layout = self.clip.layout;
        let missing = |has: fn(&LayoutSpec) -> bool| {
            let mut with = Layout::all().filter(|l| has(l));
            match (with.next(), with.next()) {
                (Some(only), None) => format!("{} only", only.name),
                _ => format!("Not in {}", layout.name),
            }
        };
        let still =
            (layout.id == blend::LAYOUT.id).then(|| format!("{} stands still", layout.name));
        let no_artist = if layout.artist_image {
            (!self.clip.files.artist).then(|| NO_ARTIST_IMAGE.to_owned())
        } else {
            Some(missing(|l| l.artist_image))
        };
        let no_notes = if layout.shows_notes {
            self.clip.without_notes(self.formats).map(str::to_owned)
        } else {
            Some(missing(|l| l.shows_notes))
        };
        let clip = &mut *self.clip;
        let motion = Setting::on_page(Icon::Motion, "Motion", "The picture moves");
        let artist = "The artist's picture behind everything";
        let artist = Setting::on_page(Icon::ArtistBackground, "Artist", artist);
        let colours = Setting::on_page(Icon::AlbumColours, "Album colours", "From the cover");
        let notes = Setting::on_page(Icon::GeniusNotes, "Genius notes", "About the song");
        let mut rows = [
            (motion.blocked(still.as_deref()), &mut clip.motion),
            (artist.blocked(no_artist.as_deref()), &mut clip.artist_bg),
            (colours, &mut clip.tint),
            (notes.blocked(no_notes.as_deref()), &mut clip.notes_on),
        ];
        in_cells(ui, t, rows.len(), |ui, i| {
            let (setting, on) = &mut rows[i];
            let shown = **on && setting.blocked.is_none();
            if switch_row(ui, t, setting, shown).clicked() {
                **on = !**on;
            }
        });
    }

    fn output(&mut self, ui: &mut Ui, t: &PanelTheme) {
        section(ui, t, Icon::Export, "Output");
        let no_audio = (!self.clip.files.audio).then_some(NO_AUDIO);
        let with_audio = &mut self.clip.with_audio;
        in_cells(ui, t, 2, |ui, i| {
            if i == 0 {
                let sound = Setting::on_page(Icon::Audio, "Sound", "The song itself");
                let sound = sound.blocked(no_audio);
                let on = *with_audio && no_audio.is_none();
                if switch_row(ui, t, &sound, on).clicked() {
                    *with_audio = !*with_audio;
                }
                return;
            }
            let names = Quality::ALL.map(|q| match q {
                Quality::Share => "Share",
                Quality::High => "High",
            });
            let setting = Setting::on_page(Icon::Quality, "Quality", self.quality.display_name());
            let width = segmented_width(ui, t, &names);
            let chosen = Quality::ALL.iter().position(|q| q == self.quality);
            let options = setting_row(ui, t, &setting, width, |ui| {
                segmented(ui, t, &names, chosen.unwrap_or(0), true)
            });
            if let Some(i) = options.iter().position(|option| option.clicked()) {
                *self.quality = Quality::ALL[i];
            }
        });
    }

    /// Height of what is above the main button, with the room to it.
    fn extras_height(&self, ui: &Ui, t: &PanelTheme, place: &Place<'_>, width: f32) -> f32 {
        let running = place.progress.map_or(0.0, |_| {
            t.px(SMALL_HEIGHT) + t.px(GAP_S) + t.px(PROGRESS) + t.px(GAP_L)
        });
        let message = self.message(ui, t, width);
        running + message.map_or(0.0, |message| (message.size().y + t.px(GAP_S)).ceil())
    }

    /// What there is to say about the clip before it is exported.
    fn message(&self, ui: &Ui, t: &PanelTheme, width: f32) -> Option<Arc<Galley>> {
        let message = self.clip.verdict(self.formats).message()?;
        let job = LayoutJob::simple(message.to_owned(), small_font(t), t.warning, width);
        Some(ui.painter().layout_job(job))
    }

    /// The running export, what there is to say about this one and the button that starts it, from
    /// the bottom of `room` up.
    fn foot(&self, ui: &mut Ui, t: &PanelTheme, place: &Place<'_>, room: Rect) -> Option<Asked> {
        let verdict = self.clip.verdict(self.formats);
        let button = room.with_min_y(room.bottom() - t.px(MAIN_HEIGHT));
        let mut end = button.top();
        if let Some(message) = self.message(ui, t, room.width()) {
            let at = Pos2::new(room.left(), end - t.px(GAP_S) - message.size().y);
            ui.painter().galley(at, message, t.warning);
            end = at.y;
        }
        let mut asked = None;
        if let Some(progress) = place.progress {
            let bar = room.with_max_y(end - t.px(GAP_L));
            let bar = bar.with_min_y(bar.bottom() - t.px(PROGRESS));
            paint_progress(ui.painter(), t, bar, progress.fraction);
            let size = small_button_size(ui.painter(), t, "Cancel");
            let corner = Pos2::new(room.right(), bar.top() - t.px(GAP_S));
            let cancel = Align2::RIGHT_BOTTOM.anchor_size(corner, size);
            let id = ui.scope_id().with("cancel-export");
            if small_button(ui, t, cancel, id, "Cancel", true).clicked() {
                asked = Some(Asked::Cancel);
            }
            let queued = match progress.queued {
                0 => progress.title.clone(),
                more => format!("{}, then {more} more", progress.title),
            };
            let mut job = LayoutJob::simple_singleline(queued, body_font(t), t.text);
            let most = cancel.left() - t.px(GAP_M) - room.left();
            job.wrap = TextWrapping::truncate_at_width(most.max(0.0));
            let text = ui.painter().layout_job(job);
            let left = Pos2::new(room.left(), cancel.center().y);
            let at = Align2::LEFT_CENTER.anchor_size(left, text.size());
            ui.painter().galley(at.min, text, t.text);
        }
        let count = self.clip.layout.formats(self.formats).len();
        let text = match count {
            0 => "Export".to_owned(),
            1 => "Export 1 clip".to_owned(),
            count => format!("Export {count} clips"),
        };
        let size = self.clip.estimate_bytes(self.formats, *self.quality);
        let size = (size > 0).then(|| format!("about {}", fmt_size(size)));
        let mut ui = ui.new_child(UiBuilder::new().id_salt("export").max_rect(button));
        let export = main_button(&mut ui, t, &text, size.as_deref(), verdict.can_export());
        export.clicked().then_some(Asked::Export).or(asked)
    }

    /// The room for whose lyrics these are, which is said while another song plays, or none.
    fn notice_height(&self, t: &PanelTheme, place: &Place<'_>) -> f32 {
        if self.clip.is_of(place.playing) {
            0.0
        } else {
            t.px(NOTICE)
        }
    }

    /// The clip's lines, a slider over the whole song and the length, in an area whose texts are
    /// over `column`.
    fn well(
        &mut self,
        ui: &mut Ui,
        t: &PanelTheme,
        place: &Place<'_>,
        column: Rect,
    ) -> Option<Asked> {
        let notice = self.notice_height(t, place);
        let area = column.expand2(Vec2::new(t.px(WELL_REACH), 0.0));
        kit::lyrics_well(ui, t, place.material, area, |ui| {
            let mut asked = None;
            if notice > 0.0 {
                let line = column.with_max_y(column.top() + notice);
                asked = self.notice(ui, t, line, place.playing.is_some());
            }
            let list = area.with_min_y(area.top() + notice);
            let list = list.with_max_y(area.bottom() - t.px(LIST_RISE));
            self.list(ui, t, list, column.x_range());
            let slider = column.bottom() - t.px(SLIDER_RISE);
            self.slider(ui, t, column.x_range(), slider);
            let at = Pos2::new(column.center().x, column.bottom() - t.px(LENGTH_RISE));
            let (font, text) = (small_font(t), self.length());
            let painter = ui.painter();
            painter.text(at, Align2::CENTER_CENTER, text, font, t.body);
            asked
        })
    }

    /// The length of the clip, and what a click on a line does after the first.
    fn length(&self) -> String {
        let clip = &*self.clip;
        let count = clip
            .synced()
            .zip(clip.lines())
            .map_or(0, |(lines, (a, b))| {
                let sung = lines[a..=b].iter();
                sung.filter(|line| !line.text.trim().is_empty()).count()
            });
        let words = length_words(clip.end.saturating_sub(clip.start), count);
        match clip.selection {
            Some(selection) if selection.awaiting_end => {
                format!("{words}. Now click the last line")
            }
            _ => words,
        }
    }

    /// Which song the clip is of, and the way to the one that is `playing`.
    fn notice(&self, ui: &Ui, t: &PanelTheme, line: Rect, playing: bool) -> Option<Asked> {
        let mut end = line.right();
        let mut asked = None;
        if playing {
            let text = "Use the playing song";
            let size = small_button_size(ui.painter(), t, text);
            let button = Align2::RIGHT_CENTER.anchor_size(line.right_center(), size);
            let id = ui.scope_id().with("playing-song");
            if small_button(ui, t, button, id, text, true).clicked() {
                asked = Some(Asked::PlayingSong);
            }
            end = button.left() - t.px(GAP_M);
        }
        let song = &self.clip.song;
        let mut text = format!("Clip of {}", song.title.trim());
        if !song.artist.trim().is_empty() {
            text += &format!(" by {}", song.artist.trim());
        }
        let mut job = LayoutJob::simple_singleline(text, small_font(t), t.text);
        job.wrap = TextWrapping::truncate_at_width((end - line.left()).max(0.0));
        let text = ui.painter().layout_job(job);
        let at = Align2::LEFT_CENTER.anchor_size(line.left_center(), text.size());
        ui.painter().galley(at.min, text, t.text);
        asked
    }

    /// What is in place of the lines while there are none to choose from.
    fn no_lines(&self) -> &'static str {
        match &self.clip.lyrics.state {
            LyricsState::Loading => "Searching lyrics…",
            LyricsState::Found(_) => {
                "These lyrics have no times. Drag the handles below, or press [ and ] while the \
                 song plays."
            }
            LyricsState::NotFound => {
                "No lyrics found. Drag the handles below, or press [ and ] while the song plays."
            }
        }
    }

    /// The song's lines in `view`, with an upright line between their times and their words, which
    /// has a handle at the first and at the last line of the clip. The times begin at the left end
    /// of `column`, and the words end at its right one.
    fn list(&mut self, ui: &mut Ui, t: &PanelTheme, view: Rect, column: Rangef) {
        let lyrics = match &self.clip.lyrics.state {
            LyricsState::Found(lyrics) => Some(Arc::clone(lyrics)),
            _ => None,
        };
        let lines = match lyrics.as_deref() {
            Some(Lyrics::Synced(lines)) if !lines.is_empty() => lines,
            _ => {
                let most = column.span() - 2.0 * t.px(GAP_XL);
                let text = self.no_lines().to_owned();
                let mut job = LayoutJob::simple(text, body_font(t), t.body, most);
                job.halign = Align::Center;
                let text = ui.painter().layout_job(job);
                let at = Pos2::new(column.center(), view.center().y - text.size().y / 2.0);
                ui.painter().galley(at, text, t.body);
                return;
            }
        };
        let words = column.min + t.px(WORDS_X);
        let rows = rows(ui, t, lines, column.max - words);
        let end = rows.last().map_or(0.0, |row| row.top + row.height);
        let height = end + t.px(LIST_PAD[1]);
        let mut inside = part(ui, "lines", view);
        let area = ScrollArea::vertical().id_salt("lines").auto_shrink(false);
        area.show_viewport(&mut inside, |ui, shown| {
            let size = Vec2::new(ui.available_width(), height);
            let (whole, _) = ui.allocate_exact_size(size, Sense::hover());
            let fade = Fade::new(t, view, shown.min.y, height);
            let list = List {
                lines,
                rows: &rows,
                view,
                whole,
                rail: column.min + t.px(RAIL_X),
            };
            let lit = self.clicks(ui, &list);
            let handles = self.handles(ui, t, &list);
            self.reveal(ui, t, &list);
            self.paint_lines(ui, t, &list, &fade, column.min, words, &lit);
            self.paint_rail(ui, t, &list, &fade, handles);
        });
    }

    /// Takes the clicks on the lines, and returns how far each of them is lit up.
    fn clicks(&mut self, ui: &Ui, list: &List<'_>) -> Vec<f32> {
        let mut clicked = None;
        let lit = (0..list.rows.len()).map(|i| {
            let place = list.row(i);
            if !ui.is_rect_visible(place) {
                return 0.0;
            }
            let response = hit_at(ui, place, ui.scope_id().with(("line", i)), true);
            if response.clicked() {
                clicked = Some(i);
            }
            let id = response.id.with("lit");
            ui.ctx()
                .animate_bool_with_time(id, response.hovered(), kit::EASE)
        });
        let lit = lit.collect();
        if let Some(i) = clicked {
            self.clip.pick(i, ui.input(|i| i.modifiers.shift));
        }
        lit
    }

    /// Takes the drags of the handles, which scroll the list where they get to its end. Returns the
    /// lines that the start and the end are at, and how far each handle is lit up.
    fn handles(&mut self, ui: &Ui, t: &PanelTheme, list: &List<'_>) -> Option<[(usize, f32); 2]> {
        let clip = &mut *self.clip;
        let chosen = clip.lines()?;
        let grabs = [(Grab::Start, chosen.0), (Grab::End, chosen.1)];
        let lit = grabs.map(|(grab, at)| {
            let held = clip.line_drag.filter(|drag| drag.grab == grab);
            // While one is dragged past the other, each keeps to what it was at first.
            let at = match (held, clip.line_drag) {
                (Some(drag), _) => drag.to,
                (None, Some(drag)) if grab == Grab::Start => drag.chosen.0,
                (None, Some(drag)) => drag.chosen.1,
                (None, None) => at,
            };
            let id = ui.scope_id().with(("handle", grab_key(grab)));
            let area = Vec2::splat(t.px(HANDLE_AREA));
            let place = Rect::from_center_size(list.handle(at), area);
            let response = ui.interact(place, id, Sense::DRAG);
            let down = response.is_pointer_button_down_on();
            match response.interact_pointer_pos().filter(|_| down) {
                Some(pointer) => {
                    let drag = clip.line_drag.get_or_insert(LineDrag {
                        grab,
                        from: (clip.start, clip.end),
                        chosen,
                        to: at,
                    });
                    if drag.grab == grab {
                        drag.to = list.scroll_to_pointer(ui, t, pointer.y);
                        let drag = *drag;
                        let song = clip.song.duration;
                        let range =
                            drag_lines(list.lines, drag.chosen, drag.from, grab, drag.to, song);
                        clip.set_range(range);
                        let anchor = match grab {
                            Grab::Start => drag.chosen.1,
                            _ => drag.chosen.0,
                        };
                        clip.selection = Some(Selection {
                            anchor,
                            other: drag.to,
                            awaiting_end: false,
                        });
                    }
                }
                None if held.is_some() => clip.line_drag = None,
                None => {}
            }
            let lit = down || (response.hovered() && clip.line_drag.is_none());
            if lit {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
            }
            let id = id.with("lit");
            ui.ctx().animate_bool_with_time(id, lit, kit::EASE)
        });
        // Dragged past the other one, a handle is the other end.
        let turned = clip.line_drag.is_some_and(|drag| match drag.grab {
            Grab::Start => drag.to > drag.chosen.1,
            _ => drag.to < drag.chosen.0,
        });
        let (first, last) = clip.lines()?;
        let [start, end] = if turned { [lit[1], lit[0]] } else { lit };
        Some([(first, start), (last, end)])
    }

    /// Scrolls to what is to be shown.
    fn reveal(&mut self, ui: &Ui, t: &PanelTheme, list: &List<'_>) {
        let Some(reveal) = self.clip.reveal.take() else {
            return;
        };
        let Some((first, last)) = self.clip.lines() else {
            return;
        };
        match reveal {
            Reveal::Clip => {
                let all = list.row(first).union(list.row(last));
                let place = if all.height() < list.view.height() {
                    all
                } else {
                    list.row(first)
                };
                let at_once = ScrollAnimation::none();
                ui.scroll_to_rect_animation(place, Some(Align::Center), at_once);
            }
            Reveal::End(grab) => {
                let line = if grab == Grab::End { last } else { first };
                let around = Vec2::new(0.0, t.px(LINE_HEIGHT));
                ui.scroll_to_rect(list.row(line).expand2(around), None);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_lines(
        &self,
        ui: &Ui,
        t: &PanelTheme,
        list: &List<'_>,
        fade: &Fade,
        times: f32,
        words: f32,
        lit: &[f32],
    ) {
        let painter = ui.painter();
        let chosen = self.clip.lines();
        for (i, row) in list.rows.iter().enumerate() {
            let place = list.row(i);
            if !ui.is_rect_visible(place) {
                continue;
            }
            let away = chosen.map(|(first, last)| match i {
                i if i < first => first - i,
                i if i > last => i - last,
                _ => 0,
            });
            let inside = away == Some(0);
            let clear = match away {
                None => NEAR,
                Some(0) => 1.0,
                Some(away) => (NEAR - FURTHER * (away - 1) as f32).max(FAINT),
            };
            let middle = place.top() + row.middle - row.top;
            let resting = lerp(clear, 1.0, lit[i]);
            let clear = resting * fade.at(middle);
            let end = chosen.is_some_and(|(first, last)| i == first || i == last);
            let (time_font, time_ink) = match (end, inside) {
                (true, _) => (small_bold_font(t), t.accent),
                (_, true) => (small_font(t), t.body),
                _ => (small_font(t), t.body.lerp_to_gamma(t.heading, lit[i])),
            };
            painter.text(
                Pos2::new(times, middle),
                Align2::LEFT_CENTER,
                crate::ui::fmt_time(list.lines[i].time),
                time_font,
                time_ink.gamma_multiply(clear),
            );
            let ink = if inside {
                t.heading
            } else {
                t.body.lerp_to_gamma(t.heading, lit[i])
            };
            let galley = &row.words[usize::from(inside)];
            let first = galley.rows.first().map_or(0.0, |row| row.height());
            let at = Pos2::new(words, middle - first / 2.0);
            let end = fade.at(at.y + galley.size().y);
            if galley.rows.len() == 1 || (fade.at(middle) == 1.0 && end == 1.0) {
                painter.galley(at, Arc::clone(galley), ink.gamma_multiply(clear));
                continue;
            }
            // Each line of a long one fades by itself.
            for line in &galley.rows {
                let place = line.rect().translate(at.to_vec2());
                let ink = ink.gamma_multiply(resting * fade.at(place.center().y));
                let clip = painter
                    .clip_rect()
                    .intersect(place.with_max_x(list.whole.right()));
                let painter = painter.with_clip_rect(clip);
                painter.galley(at, Arc::clone(galley), ink);
            }
        }
    }

    fn paint_rail(
        &self,
        ui: &Ui,
        t: &PanelTheme,
        list: &List<'_>,
        fade: &Fade,
        handles: Option<[(usize, f32); 2]>,
    ) {
        let painter = ui.painter();
        let (x, [thin, thick]) = (list.rail, RAIL.map(|width| t.px(width)));
        let ends = Rangef::new(list.handle(0).y, list.handle(list.rows.len() - 1).y);
        fade.line(
            painter,
            x,
            ends.expand(t.px(RAIL_END)),
            thin,
            t.layer(RAIL_INK),
        );
        let Some([start, end]) = handles else {
            return;
        };
        let ends = Rangef::new(list.handle(start.0).y, list.handle(end.0).y);
        fade.line(painter, x, ends, thick, t.accent);
        for (line, lit) in [start, end] {
            let at = list.handle(line);
            let color = t.accent.gamma_multiply(fade.at(at.y));
            painter.circle_filled(at, t.px(RAIL_HANDLE) * lerp(1.0, HANDLE_LIT, lit), color);
        }
    }

    /// A bar over the whole song along `y`, with a handle at each end of the clip. Handles and the
    /// range between them drag freely.
    fn slider(&mut self, ui: &Ui, t: &PanelTheme, xs: Rangef, y: f32) {
        let clip = &mut *self.clip;
        let span = clip.span.as_secs_f64().max(1.0);
        let reach = t.px(SLIDER_REACH);
        let bar =
            Rect::from_x_y_ranges(xs, y..=y).expand2(Vec2::new(0.0, t.px(SLIDER_TRACK) / 2.0));
        let id = ui.scope_id().with("range");
        let place = Rect::from_x_y_ranges(xs, y..=y).expand(reach);
        let response = ui.interact(place, id, Sense::CLICK | Sense::DRAG);
        let x_of =
            |d: Duration| bar.left() + bar.width() * (d.as_secs_f64() / span).min(1.0) as f32;
        let secs_at = |x: f32| f64::from(((x - bar.left()) / bar.width()).clamp(0.0, 1.0)) * span;

        if !response.is_pointer_button_down_on() {
            clip.drag = None;
        } else if let Some(p) = response.interact_pointer_pos() {
            let (sx, ex) = (x_of(clip.start), x_of(clip.end));
            let drag = clip.drag.unwrap_or_else(|| {
                let grab = pick_grab(p.x, sx, ex, reach);
                // A press on the bare track brings the nearer handle to it.
                let pointer = match (grab_at(p.x, sx, ex, reach), grab) {
                    (Some(_), _) => secs_at(p.x),
                    (None, Grab::Start) => clip.start.as_secs_f64(),
                    (None, _) => clip.end.as_secs_f64(),
                };
                Drag {
                    grab,
                    from: (clip.start, clip.end),
                    pointer,
                }
            });
            clip.drag = Some(drag);
            let delta = secs_at(p.x) - drag.pointer;
            let before = (clip.start, clip.end);
            clip.set_range(drag_range(drag.from, drag.grab, delta, clip.span));
            if before != (clip.start, clip.end) {
                clip.reveal = Some(Reveal::End(drag.grab));
            }
        }

        let (sx, ex) = (x_of(clip.start), x_of(clip.end));
        let hovered = response
            .hover_pos()
            .and_then(|p| grab_at(p.x, sx, ex, reach));
        let active = clip.drag.map(|d| d.grab).or(hovered);
        if response.hovered() || clip.drag.is_some() {
            ui.ctx().set_cursor_icon(match (clip.drag, active) {
                (Some(_), Some(Grab::Middle)) => CursorIcon::Grabbing,
                (None, Some(Grab::Middle)) => CursorIcon::Grab,
                (_, Some(_)) => CursorIcon::ResizeHorizontal,
                (_, None) => CursorIcon::PointingHand,
            });
        }

        let painter = ui.painter();
        let round = bar.height() / 2.0;
        painter.rect_filled(bar, round, t.layer(SLIDER_INK));
        let range = Rect::from_x_y_ranges(sx..=ex.max(sx), bar.y_range());
        painter.rect_filled(range, round, t.accent);
        for (grab, x) in [(Grab::Start, sx), (Grab::End, ex)] {
            // The two go together when the range between them is held.
            let lit = active == Some(grab) || active == Some(Grab::Middle);
            let lit = ui
                .ctx()
                .animate_bool_with_time(id.with(grab_key(grab)), lit, kit::EASE);
            let radius = t.px(SLIDER_HANDLE) * lerp(1.0, HANDLE_LIT, lit);
            painter.circle_filled(Pos2::new(x, y), radius, t.accent);
        }
    }

    /// The start at the left end of `room` and the end at the right one, each with less, more and
    /// the position of the song.
    fn times(&mut self, ui: &Ui, t: &PanelTheme, place: &Place<'_>, room: Rect) {
        let not_now = match place.playing {
            None => Some("Nothing is playing"),
            playing if !self.clip.is_of(playing) => Some("Another song is playing"),
            _ => None,
        };
        let step = nudge_step(ui.input(|i| i.modifiers.shift)).as_secs_f64();
        let painter = ui.painter();
        let ends = [
            (Grab::Start, "Start", self.clip.start),
            (Grab::End, "End", self.clip.end),
        ];
        let times = |share: f32| {
            let time = |at| TimeText::large(painter, t, &fmt_precise(at), t.heading, share);
            ends.map(|(grab, name, at)| (grab, name, time(at)))
        };
        let widest = |ends: &[(Grab, &str, TimeText); 2]| {
            let widths = ends.iter().map(|(.., time)| time.width());
            widths.fold(0.0, f32::max)
        };
        // Level with the middle of the button at the end of the other column.
        let upper = room.top() + t.px(SMALL_HEIGHT) / 2.0;
        let lower = room.bottom() - t.px(MAIN_HEIGHT) / 2.0;
        let side = t.px(CONTROL_HEIGHT);
        let pair = 2.0 * side + t.px(NUDGE_GAP);
        let half = room.width() / 2.0;
        // Long times get smaller where there is too little room beside the buttons.
        let most = half - pair - 2.0 * t.px(GAP_S);
        let mut ends = times(1.0);
        if widest(&ends) > most {
            ends = times(most / widest(&ends));
        }
        let widest = widest(&ends);
        let gap = (half - widest - pair - t.px(GAP_S)).clamp(t.px(GAP_S), t.px(GAP_M));
        let now = small_button_size(painter, t, "Set to now");
        let middle = widest + gap + pair / 2.0;
        let above = middle.min(half - now.x / 2.0 - t.px(GAP_S) / 2.0);
        for (grab, name, time) in ends {
            // From the outer edge of the column inwards.
            let start = grab == Grab::Start;
            let x = |inwards: f32| {
                if start {
                    room.left() + inwards
                } else {
                    room.right() - inwards
                }
            };
            let outer = if start {
                Align2::LEFT_CENTER
            } else {
                Align2::RIGHT_CENTER
            };
            let at = Pos2::new(x(0.0), upper);
            painter.text(at, outer, name, small_font(t), t.muted);
            let size = time.size();
            time.paint(painter, outer.anchor_size(Pos2::new(x(0.0), lower), size));

            let base = ui.scope_id().with(grab_key(grab));
            let button = Rect::from_center_size(Pos2::new(x(above), upper), now).round_ui();
            let (id, text) = (base.with("now"), "Set to now");
            let set = small_button(ui, t, button, id, text, not_now.is_none());
            let set = match not_now {
                Some(why) => set.on_hover_text(why),
                None => set,
            };
            if set.clicked() {
                self.clip.set_to_now(grab, place.position);
            }

            let left = x(middle) - pair / 2.0;
            let steps = [
                (Icon::Minus, -1.0, "earlier", 0.0),
                (Icon::Plus, 1.0, "later", side + t.px(NUDGE_GAP)),
            ];
            for (icon, sign, what, off) in steps {
                let corner = Pos2::new(left + off, lower - side / 2.0);
                let button = Rect::from_min_size(corner, Vec2::splat(side)).round_ui();
                let hint = format!("Half a second {what}, or 5 seconds with Shift");
                let step_button = nudge(ui, t, button, base.with(what), icon, true);
                if step_button.on_hover_text(hint).clicked() {
                    let range = (self.clip.start, self.clip.end);
                    let moved = drag_range(range, grab, sign * step, self.clip.span);
                    self.clip.set_range(moved);
                    self.clip.reveal = Some(Reveal::End(grab));
                }
            }
        }
    }
}

/// Draws `options` in the column of a section's texts and returns the one that is clicked.
fn pick_word(ui: &mut Ui, t: &PanelTheme, options: &[Word], several: bool) -> Option<usize> {
    let shown = beside_icons(ui, t, |ui| words(ui, t, options, several));
    shown.iter().position(|option| option.clicked())
}

/// Draws `contents` over `column` in `view` and scrolls them where they are higher than that. A
/// thin line is below them while they go on there.
pub(super) fn scrolled(
    ui: &mut Ui,
    t: &PanelTheme,
    view: Rect,
    column: Rangef,
    contents: impl FnOnce(&mut Ui),
) {
    let mut inside = part(ui, "settings", view);
    let area = ScrollArea::vertical()
        .id_salt("settings")
        .auto_shrink(false);
    let shown = area.show(&mut inside, |ui| {
        let top = ui.available_rect_before_wrap().top();
        let room = Rect::from_x_y_ranges(column, top..=f32::INFINITY);
        ui.scope_builder(UiBuilder::new().max_rect(room), contents);
    });
    let more = shown.content_size.y - view.height() - shown.state.clamped_offset().y;
    let ink = t.layer(MORE_INK);
    let ink = ink.gamma_multiply((more / t.px(MORE)).clamp(0.0, 1.0));
    let painter = ui.painter();
    painter.hline(column, view.bottom(), Stroke::new(t.px(1.0), ink));
}

/// The row of a lyric line, from the top of the list.
struct Row {
    top: f32,
    height: f32,
    /// The middle of its first line of text, where its time and its handle are.
    middle: f32,
    /// Its words, and the same in bold.
    words: [Arc<Galley>; 2],
}

/// The rows of `lines`, whose words have `room`. Each has the height of its bold words, so that all
/// stay where they are as lines are chosen.
fn rows(ui: &Ui, t: &PanelTheme, lines: &[LyricLine], room: f32) -> Vec<Row> {
    let mut top = t.px(LIST_PAD[0]);
    let row = |line: &LyricLine| {
        let text = match line.text.trim() {
            "" => "• • •",
            text => text,
        };
        let words = [false, true].map(|bold| {
            let font = line_font(t, bold);
            let painter = ui.painter();
            painter.layout(text.to_owned(), font, Color32::PLACEHOLDER, room.max(1.0))
        });
        let bold = &words[1];
        let first = bold.rows.first().map_or(0.0, |row| row.height());
        let more = bold.size().y - first;
        let row = Row {
            top,
            height: t.px(LINE_HEIGHT) + more,
            middle: top + t.px(LINE_HEIGHT) / 2.0,
            words,
        };
        top += row.height;
        row
    };
    lines.iter().map(row).collect()
}

/// The list of lines as it is on the screen.
struct List<'a> {
    lines: &'a [LyricLine],
    rows: &'a [Row],
    /// The part of the screen that it shows in.
    view: Rect,
    /// All of it, as far as it goes beyond that.
    whole: Rect,
    /// Where the upright line is.
    rail: f32,
}

impl List<'_> {
    fn row(&self, i: usize) -> Rect {
        let row = &self.rows[i];
        let top = self.whole.top() + row.top;
        Rect::from_x_y_ranges(self.whole.x_range(), top..=top + row.height)
    }

    /// Where the handle is while it is at the line `i`.
    fn handle(&self, i: usize) -> Pos2 {
        Pos2::new(self.rail, self.whole.top() + self.rows[i].middle)
    }

    /// The line under a pointer at `y` that drags a handle. At an end of the list it scrolls that,
    /// the faster the further the pointer is beyond it.
    fn scroll_to_pointer(&self, ui: &Ui, t: &PanelTheme, y: f32) -> usize {
        let calm = self.view.shrink2(Vec2::new(0.0, t.px(SCROLL_ZONE)));
        let beyond = y - y.clamp(calm.top(), calm.bottom());
        if beyond != 0.0 {
            let passed = ui.input(|i| i.stable_dt).min(0.1);
            let way = -beyond * SCROLL_SPEED * passed;
            ui.scroll_with_delta_animation(Vec2::new(0.0, way), ScrollAnimation::none());
            ui.ctx().request_repaint();
        }
        let y = y.clamp(self.view.top(), self.view.bottom()) - self.whole.top();
        let above = self.rows.partition_point(|row| row.top <= y);
        above.saturating_sub(1)
    }
}

fn grab_key(grab: Grab) -> &'static str {
    match grab {
        Grab::Start => "start",
        Grab::End => "end",
        Grab::Middle => "middle",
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

    #[test]
    fn the_position_sets_either_end() {
        let range = (ms(20_000), ms(40_000));
        let song = Some(ms(60_000));
        for (grab, now, expected) in [
            (Grab::Start, 25_000, (25_000, 40_000)),
            (Grab::Start, 3_210, (3_210, 40_000)),
            (Grab::End, 31_000, (20_000, 31_000)),
            (Grab::End, 60_000, (20_000, 60_000)),
            // On the wrong side of the other end, that comes along and the length stays.
            (Grab::Start, 45_000, (45_000, 60_000)),
            (Grab::Start, 39_900, (39_900, 59_900)),
            (Grab::End, 15_000, (0, 15_000)),
            (Grab::End, 20_100, (100, 20_100)),
            // There is always something left of the song.
            (Grab::Start, 60_000, (59_500, 60_000)),
            (Grab::End, 0, (0, 500)),
        ] {
            let expected = (ms(expected.0), ms(expected.1));
            let set = set_to(range, grab, ms(now), song);
            assert_eq!(set, expected, "{grab:?} {now}");
        }
        // Without a length of the song nothing limits it.
        let far = set_to(range, Grab::Start, ms(500_000), None);
        assert_eq!(far, (ms(500_000), ms(520_000)));
    }

    /// A line every four seconds, from 0:10 on.
    fn sung(count: usize) -> Vec<LyricLine> {
        let line = |i| LyricLine {
            time: ms(10_000 + 4_000 * i as u64),
            text: format!("Line {i}"),
        };
        (0..count).map(line).collect()
    }

    #[test]
    fn a_dragged_handle_moves_its_own_end() {
        let lines = sung(10);
        let song = Some(ms(60_000));
        // Lines 3 to 5, with ends that no line gives it.
        let range = (ms(21_800), ms(31_000));
        let drag = |grab, to| drag_lines(&lines, (3, 5), range, grab, to, song);
        for grab in [Grab::Start, Grab::End] {
            let own = if grab == Grab::Start { 3 } else { 5 };
            assert_eq!(drag(grab, own), range);
        }
        assert_eq!(drag(Grab::Start, 1), (ms(13_500), ms(31_000)));
        assert_eq!(drag(Grab::Start, 5), (ms(29_500), ms(31_000)));
        assert_eq!(drag(Grab::End, 7), (ms(21_800), ms(42_000)));
        assert_eq!(drag(Grab::End, 3), (ms(21_800), ms(26_000)));
        // Past the other one it is the other end.
        assert_eq!(drag(Grab::Start, 7), range_for_lines(&lines, 5, 7, song));
        assert_eq!(drag(Grab::End, 1), range_for_lines(&lines, 1, 3, song));
    }

    #[test]
    fn the_lines_of_a_range() {
        let lines = sung(10);
        let within = |from, to| lines_in(&lines, (ms(from), ms(to)));
        assert_eq!(within(9_500, 18_000), Some((0, 1)));
        assert_eq!(within(14_000, 22_001), Some((1, 3)));
        // Within one line.
        assert_eq!(within(19_000, 21_000), Some((2, 2)));
        assert_eq!(within(1_000, 2_000), None);
        assert_eq!(lines_in(&[], (ms(0), ms(60_000))), None);
        for (first, last) in [(0, 0), (2, 6), (9, 9)] {
            let range = range_for_lines(&lines, first, last, Some(ms(60_000)));
            assert_eq!(lines_in(&lines, range), Some((first, last)));
        }
    }

    #[test]
    fn a_length_in_words() {
        for (length, lines, expected) in [
            (20_000, 5, "20 seconds, 5 lines"),
            (20_040, 1, "20 seconds, 1 line"),
            (1_000, 0, "1 second"),
            (1_500, 0, "1.5 seconds"),
            (500, 0, "0.5 seconds"),
            (0, 0, "0 seconds"),
            (60_000, 0, "1 minute"),
            (80_500, 12, "1 minute 20.5 seconds, 12 lines"),
            (121_000, 0, "2 minutes 1 second"),
            (59_970, 0, "1 minute"),
        ] {
            assert_eq!(length_words(ms(length), lines), expected);
        }
    }

    const WIDE: &[Aspect] = &[Aspect::Landscape, Aspect::Portrait];
    const NARROW: &[Aspect] = &[Aspect::Portrait, Aspect::Square];

    fn song(file: &str) -> SongInfo {
        SongInfo {
            id: 1,
            file: file.into(),
            title: format!("Title of {file}"),
            artist: "Artist".into(),
            album: String::new(),
            duration: Some(ms(200_000)),
            origin: crate::player::Origin::Mpd,
        }
    }

    fn layout(id: &str) -> Layout {
        Layout::from_id(id).expect(id)
    }

    fn look(style: &str) -> LiveLook {
        LiveLook {
            layout: layout(style),
            motion: true,
            artist_bg: HashMap::new(),
            tint: true,
            skip_buttons: true,
            lyrics_align: HashMap::new(),
            lyrics_flow: LyricsFlow::Stacked,
            lyrics_writing: LyricsWriting::Ahead,
            text: TextLook::default(),
        }
    }

    fn found(lines: Vec<LyricLine>) -> SongLyrics {
        SongLyrics {
            state: LyricsState::Found(Arc::new(Lyrics::Synced(lines))),
            singers: None,
        }
    }

    fn no_lyrics(state: LyricsState) -> SongLyrics {
        SongLyrics {
            state,
            singers: None,
        }
    }

    fn marks(start: u64, end: u64) -> Marks {
        Marks {
            start: Some(ms(start)),
            end: Some(ms(end)),
        }
    }

    const FILES: Files = Files {
        artist: true,
        audio: true,
    };

    /// The page in a frame of the app in which `playing` is at 0:12.
    fn follow(page: &mut ExportPage, playing: Option<&SongInfo>, marks: Marks, look: &LiveLook) {
        let now = Now {
            song: playing,
            next: None,
            position: ms(12_000),
            marks,
            look: look.clone(),
        };
        page.follow(now, |_| FILES);
    }

    /// The page with a clip of the song `a`, with `style` on the display, these `marks` and
    /// `lyrics`, and 16:9 and 9:16 ticked.
    fn opened(style: &str, lyrics: &SongLyrics, marks: Marks) -> ExportPage {
        let mut page = ExportPage {
            formats: WIDE.to_vec(),
            ..ExportPage::default()
        };
        follow(&mut page, Some(&song("a")), marks, &look(style));
        clip(&mut page).refresh_lyrics(lyrics, Some(ms(12_000)));
        page
    }

    fn clip(page: &mut ExportPage) -> &mut Clip {
        page.clip().expect("a clip")
    }

    fn range(page: &mut ExportPage) -> (Duration, Duration) {
        let clip = clip(page);
        (clip.start, clip.end)
    }

    /// The page with this style and these notes.
    fn with_notes(style: &str, notes: SongNotes, formats: &[Aspect]) -> ExportPage {
        let none = no_lyrics(LyricsState::NotFound);
        let mut page = opened(style, &none, Marks::default());
        page.formats = formats.to_vec();
        clip(&mut page).refresh_notes(notes);
        page
    }

    #[test]
    fn a_clip_starts_with_the_line_that_is_sung_or_with_the_marks() {
        let lyrics = found(sung(10));
        let mut page = opened("vibrant", &lyrics, Marks::default());
        assert_eq!(range(&mut page), (ms(9_500), ms(14_000)));
        let mut page = opened("vibrant", &lyrics, marks(5_000, 15_000));
        assert_eq!(range(&mut page), (ms(5_000), ms(15_000)));
        // Without lines, with some seconds from there on.
        for state in [LyricsState::Loading, LyricsState::NotFound] {
            let mut page = opened("vibrant", &no_lyrics(state), Marks::default());
            assert_eq!(range(&mut page), (ms(12_000), ms(27_000)));
        }
        // What was chosen while they were looked up stays.
        let loading = no_lyrics(LyricsState::Loading);
        let mut page = opened("vibrant", &loading, Marks::default());
        clip(&mut page).set_range((ms(30_000), ms(40_000)));
        clip(&mut page).refresh_lyrics(&lyrics, Some(ms(12_000)));
        assert_eq!(range(&mut page), (ms(30_000), ms(40_000)));
    }

    #[test]
    fn without_a_song_there_is_a_clip_only_if_one_was_kept() {
        let mut page = ExportPage::default();
        follow(&mut page, None, Marks::default(), &look("blend"));
        assert!(!page.has_clip() && page.export().is_none() && page.clip().is_none());
        assert_eq!(page.song_to_look_up(), None);
        let mut page = opened("blend", &found(sung(10)), Marks::default());
        page.leave();
        follow(&mut page, None, Marks::default(), &look("blend"));
        assert!(page.has_clip());
        assert_eq!(page.export().expect("a request").song, song("a"));
    }

    #[test]
    fn a_clip_is_kept_until_it_is_exported() {
        let look = look("blend");
        let mut page = opened("blend", &found(sung(10)), Marks::default());
        let chosen = (ms(21_000), ms(33_000));
        clip(&mut page).set_range(chosen);
        clip(&mut page).tint = false;
        clip(&mut page).changed = true;
        page.quality = Quality::High;
        for playing in [Some(song("a")), Some(song("b")), None] {
            for _ in 0..3 {
                page.leave();
            }
            follow(&mut page, playing.as_ref(), Marks::default(), &look);
            assert_eq!(range(&mut page), chosen);
            assert!(!clip(&mut page).tint);
            assert_eq!(clip(&mut page).song(), &song("a"));
        }
        let request = page.export().expect("a request");
        assert_eq!((request.start, request.end), chosen);
        assert_eq!(request.quality, Quality::High);
        assert!(!request.tint);
        // It still shows while the window goes, but there is nothing more to do with it.
        assert!(page.clip().is_some() && !page.has_clip());
        assert!(page.export().is_none());
        page.leave();
        follow(&mut page, Some(&song("b")), Marks::default(), &look);
        let clip = clip(&mut page);
        assert_eq!((clip.song(), clip.tint), (&song("b"), true));
        // Sizes and quality outlast it.
        assert_eq!(page.formats, WIDE);
        assert_eq!(page.quality, Quality::High);
    }

    #[test]
    fn a_clip_that_cannot_be_exported_is_kept() {
        let mut page = opened("blend", &found(sung(10)), marks(0, 190_000));
        assert!(page.export().is_none());
        assert!(page.has_clip());
        clip(&mut page).set_range((ms(0), ms(90_000)));
        page.formats.clear();
        assert!(page.export().is_none());
        assert!(page.has_clip());
    }

    #[test]
    fn newer_lyrics_and_performers_leave_the_range() {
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
        let (first, second) = (lyrics("Harbour bells"), lyrics("Paper boats"));
        let asked = |page: &mut ExportPage| {
            let request = clip(page).request(WIDE, Quality::Share);
            let LyricsState::Found(lyrics) = request.lyrics else {
                panic!("no lyrics");
            };
            let singers = request.singers.expect("performers");
            assert!(singers.fits(&lyrics));
            singers
        };
        let same = |a: &Arc<Singers>, b: &SongLyrics| Arc::ptr_eq(a, b.singers.as_ref().unwrap());
        let mut page = opened("handwritten", &first, Marks::default());
        assert!(same(&asked(&mut page), &first));
        clip(&mut page).changed = true;
        let before = range(&mut page);
        for lyrics in [&second, &first] {
            page.leave();
            let playing = song("b");
            follow(&mut page, Some(&playing), Marks::default(), &look("blend"));
            clip(&mut page).refresh_lyrics(lyrics, None);
            assert!(same(&asked(&mut page), lyrics));
            assert_eq!(range(&mut page), before);
        }
        // The same lines with other performers.
        let other = SongLyrics {
            state: first.state.clone(),
            singers: second.singers.clone(),
        };
        clip(&mut page).refresh_lyrics(&other, Some(ms(21_000)));
        let request = clip(&mut page).request(WIDE, Quality::Share);
        assert_eq!(request.singers, second.singers);
        assert_eq!(range(&mut page), before);
        // Those that are there stay while they are looked up again.
        clip(&mut page).refresh_lyrics(&no_lyrics(LyricsState::Loading), None);
        assert!(matches!(clip(&mut page).lyrics(), LyricsState::Found(_)));
    }

    #[test]
    fn only_marks_that_have_changed_set_the_range() {
        let look = look("blend");
        let mut page = opened("blend", &found(sung(10)), marks(20_000, 30_000));
        clip(&mut page).set_range((ms(50_000), ms(60_000)));
        let mut visit = |playing: &str, marks: Marks| {
            page.leave();
            follow(&mut page, Some(&song(playing)), marks, &look);
            range(&mut page)
        };
        assert_eq!(visit("a", marks(20_000, 30_000)), (ms(50_000), ms(60_000)));
        assert_eq!(visit("a", marks(22_000, 30_000)), (ms(22_000), ms(30_000)));
        // They are cleared as another song begins.
        assert_eq!(visit("b", Marks::default()), (ms(22_000), ms(30_000)));
        assert_eq!(visit("a", Marks::default()), (ms(22_000), ms(30_000)));
        assert_eq!(visit("a", marks(70_000, 80_000)), (ms(70_000), ms(80_000)));
    }

    #[test]
    fn another_song_gets_a_new_clip_if_nobody_changed_the_old_one() {
        let lyrics = found(sung(10));
        let live = look("blend");
        let visit = |page: &mut ExportPage, playing: Option<&str>, look: &LiveLook| {
            page.leave();
            follow(page, playing.map(song).as_ref(), Marks::default(), look);
            clip(page).song().file.clone()
        };
        let mut page = opened("blend", &lyrics, Marks::default());
        page.formats = vec![Aspect::Square];
        page.quality = Quality::High;
        // What the page takes over by itself is no change.
        let mut other = look("vibrant");
        other.tint = false;
        clip(&mut page).refresh_lyrics(&found(sung(4)), Some(ms(12_000)));
        clip(&mut page).refresh_notes(SongNotes::Nothing);
        assert_eq!(visit(&mut page, Some("a"), &other), "a");
        assert_eq!(visit(&mut page, None, &other), "a");
        // While the page shows, it keeps the clip.
        follow(&mut page, Some(&song("b")), Marks::default(), &other);
        assert_eq!(clip(&mut page).song().file, "a");
        assert_eq!(visit(&mut page, Some("b"), &other), "b");
        assert_eq!(clip(&mut page).layout, other.layout);
        assert_eq!(page.formats, [Aspect::Square]);
        assert_eq!(page.quality, Quality::High);
        // The same song goes on with its clip.
        let before = range(&mut page);
        assert_eq!(visit(&mut page, Some("b"), &live), "b");
        assert_eq!(range(&mut page), before);

        // A range that marks have set is a change, on the page or before it came up.
        let mut page = opened("blend", &lyrics, marks(5_000, 15_000));
        assert_eq!(visit(&mut page, Some("b"), &live), "a");
        let mut page = opened("blend", &lyrics, Marks::default());
        page.mark(Grab::Start, ms(5_000), &song("a"), marks(5_000, 27_000));
        assert_eq!(visit(&mut page, Some("b"), &live), "a");
        let mut page = opened("blend", &lyrics, Marks::default());
        page.leave();
        follow(&mut page, Some(&song("a")), marks(5_000, 9_000), &live);
        assert_eq!(visit(&mut page, Some("b"), &live), "a");
    }

    #[test]
    fn new_marks_begin_a_clip_of_their_song() {
        for changed in [false, true] {
            let mut page = opened("blend", &found(sung(10)), marks(20_000, 30_000));
            page.quality = Quality::High;
            clip(&mut page).changed = changed;
            let mut visit = |playing: Option<&str>, marks: Marks| {
                page.leave();
                let playing = playing.map(song);
                follow(&mut page, playing.as_ref(), marks, &look("blend"));
                assert_eq!((&page.formats[..], page.quality), (WIDE, Quality::High));
                let (start, end) = range(&mut page);
                (clip(&mut page).song().file.clone(), start, end)
            };
            let a = ("a".to_owned(), ms(20_000), ms(30_000));
            assert_eq!(visit(Some("a"), marks(20_000, 30_000)), a);
            // Without a song nothing can have been marked.
            assert_eq!(visit(None, Marks::default()), a);
            if changed {
                // Marks that went with their song are not new ones.
                assert_eq!(visit(Some("b"), Marks::default()), a);
            }
            let b = ("b".to_owned(), ms(70_000), ms(80_000));
            assert_eq!(visit(Some("b"), marks(70_000, 80_000)), b);
            assert_eq!(visit(Some("b"), marks(70_000, 80_000)), b);
            // One mark is enough.
            let start = Marks {
                start: Some(ms(40_000)),
                end: None,
            };
            let c = ("c".to_owned(), ms(40_000), ms(55_000));
            assert_eq!(visit(Some("c"), start), c);
        }
    }

    #[test]
    fn marks_that_the_page_has_seen_leave_a_changed_clip() {
        let mut page = opened("blend", &found(sung(10)), Marks::default());
        clip(&mut page).changed = true;
        // They are set while the page shows the clip of the other song.
        let new = marks(70_000, 80_000);
        follow(&mut page, Some(&song("b")), new, &look("blend"));
        assert_eq!(clip(&mut page).song().file, "a");
        page.leave();
        follow(&mut page, Some(&song("b")), new, &look("blend"));
        assert_eq!(clip(&mut page).song().file, "a");
    }

    #[test]
    fn whatever_is_set_on_the_page_changes_the_clip() {
        for (style, does) in [
            ("blend", "Line 3"),
            ("blend", "Vibrant"),
            ("blend", "Left"),
            ("blend", "Scrolling"),
            ("handwritten", "Live"),
            ("vibrant", "Motion"),
            ("vibrant", "Artist"),
            ("blend", "Album colours"),
            ("handwritten", "Genius notes"),
            ("blend", "Sound"),
            ("blend", "Set to now"),
        ] {
            let mut page = opened(style, &found(sung(10)), Marks::default());
            clip(&mut page).refresh_notes(SongNotes::Page(super::tests::page(true, true)));
            let mut s = Screen::new();
            s.shapes(&mut page, vec![]);
            assert!(!clip(&mut page).changed, "{does}");
            s.click_on(&mut page, does);
            assert!(clip(&mut page).changed, "{style}: {does}");
        }
        // The sizes and the quality are not the clip's.
        let mut page = opened("blend", &found(sung(10)), Marks::default());
        let mut s = Screen::new();
        s.click_on(&mut page, "1:1");
        s.click_on(&mut page, "High");
        assert_eq!((page.formats.len(), page.quality), (3, Quality::High));
        assert!(!clip(&mut page).changed);
    }

    #[test]
    fn a_mark_set_on_the_page_sets_its_end_alone() {
        let mut page = opened("blend", &found(sung(10)), Marks::default());
        clip(&mut page).set_range((ms(20_000), ms(40_000)));
        let start = Marks {
            start: Some(ms(25_000)),
            end: None,
        };
        assert!(page.mark(Grab::Start, ms(25_000), &song("a"), start));
        assert_eq!(range(&mut page), (ms(25_000), ms(40_000)));
        let both = marks(25_000, 33_000);
        assert!(page.mark(Grab::End, ms(33_000), &song("a"), both));
        assert_eq!(range(&mut page), (ms(25_000), ms(33_000)));
        // The next frame does not take them for new ones.
        clip(&mut page).set_range((ms(20_000), ms(40_000)));
        follow(&mut page, Some(&song("a")), both, &look("blend"));
        assert_eq!(range(&mut page), (ms(20_000), ms(40_000)));
        // Another song only gets marks.
        assert!(!page.mark(Grab::Start, ms(5_000), &song("b"), both));
        assert_eq!(range(&mut page), (ms(20_000), ms(40_000)));
        page.export().expect("a request");
        assert!(!page.mark(Grab::Start, ms(5_000), &song("a"), both));
        assert!(!ExportPage::default().mark(Grab::Start, ms(5_000), &song("a"), both));
    }

    #[test]
    fn a_changed_setting_is_taken_over_and_a_choice_for_the_clip_stays() {
        let mut live = look("encore-classic");
        let mut page = opened("encore-classic", &found(sung(10)), Marks::default());
        {
            let clip = clip(&mut page);
            clip.take_style(layout("blend"));
            clip.tint = false;
            clip.motion = false;
            clip.lyrics_align = LyricsAlign::Center;
            clip.lyrics_flow = LyricsFlow::Classic;
            clip.lyrics_writing = LyricsWriting::Live;
        }
        let chosen = |page: &mut ExportPage| {
            let clip = clip(page);
            let switches = (clip.motion, clip.artist_bg, clip.tint);
            let lyrics = (clip.lyrics_align, clip.lyrics_flow, clip.lyrics_writing);
            (clip.layout.id, switches, lyrics)
        };
        let mut visit = |live: &LiveLook| {
            page.leave();
            follow(&mut page, Some(&song("a")), Marks::default(), live);
            chosen(&mut page)
        };
        let (classic, scrolling) = (LyricsFlow::Classic, LyricsFlow::Scrolling);
        let (center, writes) = (LyricsAlign::Center, LyricsWriting::Live);
        let blend = |motion, tint, lyrics| ("blend", (motion, false, tint), lyrics);
        assert_eq!(visit(&live), blend(false, false, (center, classic, writes)));
        live.lyrics_flow = scrolling;
        let expected = blend(false, false, (center, scrolling, writes));
        assert_eq!(visit(&live), expected);
        // The setting of another style is not that of the clip's.
        let classic_layout = layout("encore-classic");
        live.lyrics_align.insert(classic_layout, LyricsAlign::Left);
        live.artist_bg.insert(classic_layout, true);
        assert_eq!(visit(&live), expected);
        live.lyrics_align.insert(layout("blend"), LyricsAlign::Left);
        let left = LyricsAlign::Left;
        let expected = blend(false, false, (left, scrolling, writes));
        assert_eq!(visit(&live), expected);
        live.tint = false;
        assert_eq!(visit(&live), expected);
        (live.tint, live.motion) = (true, false);
        let expected = blend(false, true, (left, scrolling, writes));
        assert_eq!(visit(&live), expected);
        // Another layout comes with what the display has in it.
        live.layout = layout("vibrant");
        live.artist_bg.insert(live.layout, true);
        let (id, (_, artist, _), _) = visit(&live);
        assert_eq!((id, artist), ("vibrant", true));
        live.artist_bg.insert(live.layout, false);
        assert!(!visit(&live).1 .1);
        live.skip_buttons = false;
        visit(&live);
        assert!(!clip(&mut page).skip_buttons);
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

    /// The notes of the clip that the page asks for.
    fn notes_of(page: &mut ExportPage) -> Option<Arc<Page>> {
        let formats = page.formats.clone();
        clip(page).request(&formats, Quality::default()).notes
    }

    /// The page on a screen of its own.
    struct Screen {
        ctx: egui::Context,
        time: f64,
        /// The size of the window, which the sizes follow, and that of the panel.
        window: Vec2,
        panel: Vec2,
        columns: usize,
        playing: Option<SongInfo>,
        position: Duration,
        progress: Option<Progress>,
        choice: Option<Choice>,
        shift: bool,
    }

    impl Screen {
        fn new() -> Self {
            let ctx = egui::Context::default();
            crate::ui::install_fonts(&ctx);
            Self {
                ctx,
                time: 0.0,
                window: Vec2::new(1920.0, 1080.0),
                panel: Vec2::new(1028.0, 724.0),
                columns: 2,
                playing: Some(song("a")),
                position: ms(25_000),
                progress: None,
                choice: None,
                shift: false,
            }
        }

        fn low() -> Self {
            Self {
                panel: Vec2::new(560.0, 640.0),
                columns: 1,
                ..Self::new()
            }
        }

        fn frame(
            &mut self,
            page: &mut ExportPage,
            mut events: Vec<egui::Event>,
        ) -> Vec<egui::Shape> {
            self.time += 0.05;
            let modifiers = egui::Modifiers {
                shift: self.shift,
                ..Default::default()
            };
            events.insert(0, egui::Event::ModifiersChanged(modifiers));
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.window)),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let theme = PanelTheme::new(None, false, self.window);
            let (material, mut choice) = (Material::default(), None);
            let mut output = self.ctx.run_ui(input, |ui| {
                let place = Place {
                    material: &material,
                    panel: Rect::from_min_size(Pos2::new(200.0, 100.0), self.panel),
                    columns: self.columns,
                    playing: self.playing.as_ref(),
                    position: self.position,
                    progress: self.progress.as_ref(),
                };
                choice = choice.or(show(ui, &theme, page, &place));
            });
            output.textures_delta.clear();
            self.choice = self.choice.or(choice);
            output.shapes.into_iter().map(|s| s.shape).collect()
        }

        /// The shapes of the page once it has come to rest after `events`.
        fn shapes(&mut self, page: &mut ExportPage, events: Vec<egui::Event>) -> Vec<egui::Shape> {
            self.frame(page, events);
            for _ in 0..12 {
                self.frame(page, vec![]);
            }
            self.frame(page, vec![])
        }

        fn button(&self, pos: Pos2, pressed: bool) -> egui::Event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers {
                    shift: self.shift,
                    ..Default::default()
                },
            }
        }

        fn press(&mut self, page: &mut ExportPage, pos: Pos2) {
            self.frame(page, vec![egui::Event::PointerMoved(pos)]);
            self.frame(page, vec![self.button(pos, true)]);
        }

        /// Clicks at `pos` and returns what that chose.
        fn click(&mut self, page: &mut ExportPage, pos: Pos2) -> Option<Choice> {
            self.choice = None;
            self.press(page, pos);
            self.frame(page, vec![self.button(pos, false)]);
            self.frame(page, vec![]);
            self.choice.take()
        }

        /// Clicks on the text `text`, the last one if there are several.
        fn click_on(&mut self, page: &mut ExportPage, text: &str) -> Option<Choice> {
            let shapes = self.shapes(page, vec![]);
            let pos = find(&shapes, text)
                .pop()
                .unwrap_or_else(|| panic!("no {text}"));
            self.click(page, pos)
        }

        fn texts(&mut self, page: &mut ExportPage) -> Vec<(String, Rect)> {
            texts(&self.shapes(page, vec![]))
        }

        fn has(&mut self, page: &mut ExportPage, text: &str) -> bool {
            self.texts(page).iter().any(|(t, _)| t == text)
        }

        /// The tooltip at `pos`, or what else shows there alone.
        fn tip(&mut self, page: &mut ExportPage, pos: Pos2) -> Vec<String> {
            let before = self.texts(page);
            self.shapes(page, vec![egui::Event::PointerMoved(pos)]);
            let after = self.texts(page).into_iter().map(|(text, _)| text);
            let new = after.filter(|text| before.iter().all(|(old, _)| old != text));
            new.collect()
        }
    }

    fn texts(shapes: &[egui::Shape]) -> Vec<(String, Rect)> {
        let texts = shapes.iter().filter_map(|shape| match shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect())),
            _ => None,
        });
        texts.collect()
    }

    /// The places of the texts reading `text`.
    fn find(shapes: &[egui::Shape], text: &str) -> Vec<Pos2> {
        let texts = texts(shapes).into_iter().filter(|(t, _)| t == text);
        texts.map(|(_, rect)| rect.center()).collect()
    }

    /// The handles on the upright line, from the top.
    fn handles(shapes: &[egui::Shape]) -> [Pos2; 2] {
        let handle = |shape: &egui::Shape| match shape {
            egui::Shape::Circle(c) if (c.radius / RAIL_HANDLE - 1.0).abs() < 0.2 => Some(c.center),
            _ => None,
        };
        let found: Vec<_> = shapes.iter().filter_map(handle).collect();
        let first = found.first().expect("a handle").x;
        // Those of the slider are a little larger.
        let mut found = found.into_iter().filter(|at| at.x == first);
        let ends = [found.next().unwrap(), found.next().expect("two handles")];
        assert!(ends[0].y <= ends[1].y);
        ends
    }

    #[test]
    fn a_handle_is_dragged_from_line_to_line() {
        let mut page = opened("blend", &found(sung(40)), marks(25_500, 38_000));
        let mut screen = Screen::new();
        let start = handles(&screen.shapes(&mut page, vec![]))[0];
        let step = Vec2::new(0.0, LINE_HEIGHT);
        // Beside the middle of the handle, which has a larger area than it shows.
        let grip = start + Vec2::new(11.0, 11.0);
        screen.press(&mut page, grip);
        assert_eq!(range(&mut page), (ms(25_500), ms(38_000)));
        let mut to = |lines: f32, screen: &mut Screen| {
            let at = start + step * lines + Vec2::new(40.0, 0.0);
            let shapes = screen.shapes(&mut page, vec![egui::Event::PointerMoved(at)]);
            let clip = clip(&mut page);
            let (first, last) = clip.lines().expect("lines");
            // The handles are at the lines of the clip.
            let line = |i: usize| find(&shapes, &format!("Line {i}"))[0].y;
            let ends = handles(&shapes).map(|at| at.y);
            assert!((ends[0] - line(first)).abs() < 2.0);
            assert!((ends[1] - line(last)).abs() < 2.0);
            (first, last)
        };
        assert_eq!(to(1.0, &mut screen), (5, 6));
        assert_eq!(to(-2.0, &mut screen), (2, 6));
        // Past the other one, and back.
        assert_eq!(to(4.0, &mut screen), (6, 8));
        assert_eq!(to(-1.0, &mut screen), (3, 6));
        let end = start - step;
        screen.frame(&mut page, vec![screen.button(end, false)]);
        screen.shapes(&mut page, vec![egui::Event::PointerMoved(end + step)]);
        assert_eq!(clip(&mut page).lines(), Some((3, 6)));
        // The end it was not is where it was.
        assert_eq!(range(&mut page), (ms(21_500), ms(38_000)));
        // That is also what a click with Shift goes on from.
        screen.shift = true;
        screen.click_on(&mut page, "Line 8");
        assert_eq!(clip(&mut page).lines(), Some((6, 8)));
    }

    #[test]
    fn a_handle_at_the_end_of_the_list_scrolls_it() {
        for low in [false, true] {
            let mut page = opened("blend", &found(sung(40)), marks(25_500, 38_000));
            let mut screen = if low { Screen::low() } else { Screen::new() };
            let end = handles(&screen.shapes(&mut page, vec![]))[1];
            screen.press(&mut page, end);
            let below = end + Vec2::new(0.0, 500.0);
            screen.frame(&mut page, vec![egui::Event::PointerMoved(below)]);
            let mut last = 6;
            for _ in 0..60 {
                screen.frame(&mut page, vec![]);
                let lines = clip(&mut page).lines().expect("lines");
                assert!(lines.0 == 4 && lines.1 >= last, "{lines:?}");
                last = lines.1;
            }
            assert!(last > 25, "{last}");
            // Up again and past the start.
            let above = end - Vec2::new(0.0, 900.0);
            screen.frame(&mut page, vec![egui::Event::PointerMoved(above)]);
            for _ in 0..90 {
                screen.frame(&mut page, vec![]);
            }
            assert_eq!(clip(&mut page).lines(), Some((0, 4)));
            screen.frame(&mut page, vec![screen.button(above, false)]);
            screen.frame(&mut page, vec![]);
            assert!(clip(&mut page).line_drag.is_none());
        }
    }

    #[test]
    fn two_clicks_choose_the_lines_and_shift_adds_more() {
        let mut page = opened("blend", &found(sung(40)), marks(25_500, 38_000));
        let mut screen = Screen::new();
        screen.click_on(&mut page, "Line 3");
        assert_eq!(clip(&mut page).lines(), Some((3, 3)));
        assert!(screen.has(&mut page, "4.5 seconds, 1 line. Now click the last line"));
        screen.click_on(&mut page, "Line 6");
        assert_eq!(clip(&mut page).lines(), Some((3, 6)));
        assert!(screen.has(&mut page, "16.5 seconds, 4 lines"));
        screen.shift = true;
        screen.click_on(&mut page, "Line 8");
        assert_eq!(clip(&mut page).lines(), Some((3, 8)));
    }

    #[test]
    fn the_buttons_below_the_lines_change_either_end() {
        for low in [false, true] {
            let mut page = opened("blend", &found(sung(40)), marks(20_000, 40_000));
            let mut screen = if low { Screen::low() } else { Screen::new() };
            let shapes = screen.shapes(&mut page, vec![]);
            let [start, end] = find(&shapes, "Set to now")[..] else {
                panic!("two of them");
            };
            assert!(start.x < end.x);
            screen.position = ms(25_250);
            screen.click(&mut page, start);
            assert_eq!(range(&mut page), (ms(25_250), ms(40_000)));
            screen.position = ms(32_000);
            screen.click(&mut page, end);
            assert_eq!(range(&mut page), (ms(25_250), ms(32_000)));
            // Beyond the other end.
            screen.position = ms(50_000);
            screen.click(&mut page, start);
            assert_eq!(range(&mut page), (ms(50_000), ms(56_750)));
            // Less and more are below each of them.
            let below = t_scale(&screen) * Vec2::new(17.0, 36.0);
            let less = |at: Pos2| at + Vec2::new(-below.x, below.y);
            screen.click(&mut page, less(start));
            screen.click(&mut page, end + below);
            assert_eq!(range(&mut page), (ms(49_500), ms(57_250)));
            screen.shift = true;
            screen.click(&mut page, start + below);
            assert_eq!(range(&mut page), (ms(54_500), ms(57_250)));
            screen.shift = false;
        }
    }

    fn t_scale(screen: &Screen) -> f32 {
        PanelTheme::new(None, false, screen.window).scale
    }

    #[test]
    fn while_another_song_plays_the_page_says_so_and_offers_it() {
        let lyrics = found(sung(40));
        let mut page = opened("blend", &lyrics, marks(20_000, 40_000));
        let mut screen = Screen::new();
        let (of, offer) = ("Clip of Title of a by Artist", "Use the playing song");
        assert!(!screen.has(&mut page, of) && !screen.has(&mut page, offer));
        for (playing, why) in [
            (Some(song("b")), "Another song is playing"),
            (None, "Nothing is playing"),
        ] {
            let offered = playing.is_some();
            screen.playing = playing;
            assert!(screen.has(&mut page, of));
            assert_eq!(screen.has(&mut page, offer), offered);
            let shapes = screen.shapes(&mut page, vec![]);
            for at in find(&shapes, "Set to now") {
                screen.click(&mut page, at);
                assert_eq!(screen.tip(&mut page, at), [why]);
                screen.shapes(&mut page, vec![egui::Event::PointerGone]);
            }
            assert_eq!(range(&mut page), (ms(20_000), ms(40_000)));
        }
        screen.playing = Some(song("b"));
        assert_eq!(screen.click_on(&mut page, offer), None);
        assert!(!page.has_clip());
        follow(
            &mut page,
            Some(&song("b")),
            Marks::default(),
            &look("blend"),
        );
        assert_eq!(clip(&mut page).song(), &song("b"));
        assert!(!screen.has(&mut page, offer));
    }

    #[test]
    fn the_foot_exports_and_cancels() {
        for low in [false, true] {
            let mut page = opened("blend", &found(sung(40)), marks(20_000, 40_000));
            let mut screen = if low { Screen::low() } else { Screen::new() };
            let export = Some(Choice::Export);
            assert_eq!(screen.click_on(&mut page, "Export 2 clips"), export);
            page.formats = vec![Aspect::Square];
            assert_eq!(screen.click_on(&mut page, "Export 1 clip"), export);
            let request = clip(&mut page).request(&[Aspect::Square], Quality::Share);
            let bytes = Quality::Share.estimate_bytes(request.formats[0].size(), 20.0, true);
            let size = format!("about {}", fmt_size(bytes));
            assert!(screen.has(&mut page, &size), "{size}");

            screen.progress = Some(Progress {
                title: "Exporting 9:16".into(),
                fraction: 0.4,
                queued: 2,
            });
            assert!(screen.has(&mut page, "Exporting 9:16, then 2 more"));
            let cancel = Some(Choice::CancelExport);
            assert_eq!(screen.click_on(&mut page, "Cancel"), cancel);
            assert_eq!(screen.click_on(&mut page, "Export 1 clip"), export);

            // What cannot be exported has the reason above the button.
            page.formats.clear();
            let none = Verdict::NoFormat.message().expect("a reason");
            assert!(screen.has(&mut page, none));
            assert_eq!(screen.click_on(&mut page, "Export"), None);
            page.formats = vec![Aspect::Square];
            clip(&mut page).set_range((ms(0), ms(190_000)));
            assert_eq!(screen.click_on(&mut page, "Export 1 clip"), None);
            let shapes = screen.shapes(&mut page, vec![]);
            let long = Verdict::TooLong.message().expect("a reason");
            let button = find(&shapes, "Export 1 clip")[0];
            let above = button.y - find(&shapes, long)[0].y;
            assert!((20.0..60.0).contains(&above), "{above}");
        }
    }

    #[test]
    fn sizes_are_ticked_one_by_one_and_outlast_a_style_with_one() {
        let mut page = opened("blend", &found(sung(4)), Marks::default());
        page.formats = vec![Aspect::Portrait];
        let mut screen = Screen::new();
        assert!(screen.has(&mut page, "One file for each"));
        for (size, formats) in [
            ("1:1", vec![Aspect::Portrait, Aspect::Square]),
            ("9:16", vec![Aspect::Square]),
            ("1:1", vec![]),
            ("16:9", vec![Aspect::Landscape]),
            ("9:16", vec![Aspect::Landscape, Aspect::Portrait]),
        ] {
            screen.click_on(&mut page, size);
            assert_eq!(page.formats, formats, "{size}");
        }
        screen.click_on(&mut page, "Encore Classic");
        assert!(screen.has(&mut page, "Encore Classic is 16:9 only"));
        for size in ["16:9", "9:16", "1:1"] {
            screen.click_on(&mut page, size);
            assert_eq!(page.formats, WIDE, "{size}");
        }
    }

    #[test]
    fn a_click_on_an_option_picks_it() {
        let pick = |style: &str, text: &str, last: bool| {
            let mut page = with_notes(style, SongNotes::Awaited, WIDE);
            let mut screen = Screen::new();
            let shapes = screen.shapes(&mut page, vec![]);
            let places = find(&shapes, text);
            let pos = if last { places.last() } else { places.first() };
            screen.click(&mut page, *pos.expect(text));
            let clip = clip(&mut page);
            let lyrics = (clip.lyrics_align, clip.lyrics_flow, clip.lyrics_writing);
            (clip.layout.id, lyrics)
        };
        let (left, right) = (LyricsAlign::Left, LyricsAlign::Right);
        let (stacked, ahead) = (LyricsFlow::Stacked, LyricsWriting::Ahead);
        for (style, text, last, expected) in [
            (
                "vibrant",
                "Blend",
                false,
                ("blend", (right, stacked, ahead)),
            ),
            // The style's name comes before the flow's.
            (
                "blend",
                "Classic",
                false,
                ("classic", (right, stacked, ahead)),
            ),
            (
                "blend",
                "Classic",
                true,
                ("blend", (right, LyricsFlow::Classic, ahead)),
            ),
            ("blend", "Left", false, ("blend", (left, stacked, ahead))),
            (
                "handwritten",
                "Live",
                false,
                ("handwritten", (left, stacked, LyricsWriting::Live)),
            ),
            // The style has neither an alignment nor a flow.
            (
                "vibrant",
                "Left",
                false,
                ("vibrant", (right, stacked, ahead)),
            ),
            (
                "vibrant",
                "Scrolling",
                false,
                ("vibrant", (right, stacked, ahead)),
            ),
        ] {
            assert_eq!(pick(style, text, last), expected, "{style} {text}");
        }
    }

    #[test]
    fn a_blocked_choice_says_which_styles_have_it() {
        for (option, why) in [
            (
                "Center",
                "The Vibrant style has no choice of alignment. Encore Classic and Blend do.",
            ),
            (
                "Scrolling",
                "The Vibrant style has no lyrics flow. Encore Classic and Blend do.",
            ),
        ] {
            let mut screen = Screen::new();
            let mut page = with_notes("vibrant", SongNotes::Awaited, WIDE);
            let shapes = screen.shapes(&mut page, vec![]);
            let at = find(&shapes, option)[0];
            assert_eq!(screen.tip(&mut page, at), [why]);
        }
    }

    #[test]
    fn switches_and_the_quality_change_the_request() {
        let mut page = opened("encore-classic", &found(sung(4)), Marks::default());
        let mut screen = Screen::new();
        let mut asked = |label: &str| {
            screen.click_on(&mut page, label);
            let quality = page.quality;
            let r = clip(&mut page).request(WIDE, quality);
            (r.motion, r.artist_bg, r.tint, r.with_audio, r.quality)
        };
        let (share, high) = (Quality::Share, Quality::High);
        assert_eq!(asked("Motion"), (false, false, true, true, share));
        assert_eq!(asked("Artist"), (false, true, true, true, share));
        assert_eq!(asked("Album colours"), (false, true, false, true, share));
        assert_eq!(asked("Sound"), (false, true, false, false, share));
        assert_eq!(asked("High"), (false, true, false, false, high));
        assert_eq!(asked("Share"), (false, true, false, false, share));
        // What the song has no file for cannot be switched.
        clip(&mut page).files = Files::default();
        for (label, why) in [("Artist", NO_ARTIST_IMAGE), ("Sound", NO_AUDIO)] {
            assert!(screen.has(&mut page, why));
            screen.click_on(&mut page, label);
        }
        let clip = clip(&mut page);
        assert!(clip.artist_bg && !clip.with_audio);
        assert!(!clip.request(WIDE, share).artist_bg);
    }

    #[test]
    fn a_clip_has_the_notes_unless_they_are_switched_off() {
        for (about, note) in [(true, true), (true, false), (false, true)] {
            let notes = page(about, note);
            let given = SongNotes::Page(Arc::clone(&notes));
            let mut page = with_notes("handwritten", given, WIDE);
            let mut screen = Screen::new();
            assert_eq!(notes_of(&mut page), Some(Arc::clone(&notes)));
            screen.click_on(&mut page, "Genius notes");
            assert_eq!(notes_of(&mut page), None);
            screen.click_on(&mut page, "Genius notes");
            assert_eq!(notes_of(&mut page), Some(notes));
        }
    }

    #[test]
    fn the_page_says_why_a_clip_can_have_no_notes() {
        let there = || SongNotes::Page(page(true, true));
        let empty = SongNotes::Page(page(false, false));
        let (style, size) = ("Handwritten only", "16:9 only");
        let (nothing, awaited) = ("None for this song", "Looking them up…");
        let token = "No access token";
        for (name, formats, notes, reason) in [
            ("vibrant", WIDE, there(), style),
            ("encore-classic", NARROW, SongNotes::NoToken, style),
            ("handwritten", NARROW, there(), size),
            ("handwritten", &[], there(), size),
            ("handwritten", NARROW, SongNotes::Awaited, size),
            ("handwritten", WIDE, SongNotes::Nothing, nothing),
            ("handwritten", WIDE, empty, nothing),
            ("handwritten", WIDE, SongNotes::Awaited, awaited),
            ("handwritten", WIDE, SongNotes::NoToken, token),
            ("handwritten", NARROW, SongNotes::NoToken, token),
        ] {
            let mut page = with_notes(name, notes, formats);
            let mut screen = Screen::new();
            let shapes = screen.shapes(&mut page, vec![]);
            let (label, why) = (find(&shapes, "Genius notes")[0], find(&shapes, reason));
            assert_eq!(why.len(), 1, "{name} {reason}");
            assert!((why[0].y - label.y).abs() < 20.0);
            assert_eq!(notes_of(&mut page), None);
            // A click changes nothing, and nothing holds up the export.
            screen.click(&mut page, label);
            assert!(clip(&mut page).notes_on, "{reason}");
            let layout = clip(&mut page).layout;
            let possible = !layout.formats(formats).is_empty();
            assert_eq!(page.export().is_some(), possible);
        }
    }

    #[test]
    fn the_choice_about_notes_outlasts_other_styles_and_sizes() {
        for on in [true, false] {
            let notes = SongNotes::Page(page(true, true));
            let mut page = with_notes("handwritten", notes, WIDE);
            clip(&mut page).notes_on = on;
            for (style, formats) in [("classic", WIDE), ("handwritten", NARROW)] {
                clip(&mut page).take_style(layout(style));
                page.formats = formats.to_vec();
                assert_eq!(notes_of(&mut page), None);
                clip(&mut page).take_style(layout("handwritten"));
                page.formats = WIDE.to_vec();
                assert_eq!(notes_of(&mut page).is_some(), on);
            }
        }
    }

    #[test]
    fn a_page_that_arrives_late_stays_with_the_clip() {
        let mut kept = with_notes("handwritten", SongNotes::Awaited, WIDE);
        assert_eq!(notes_of(&mut kept), None);
        // An answer without texts can still be followed by one with them.
        let empty = || SongNotes::Page(page(false, false));
        for notes in [SongNotes::Nothing, SongNotes::Awaited, empty()] {
            clip(&mut kept).refresh_notes(notes);
            assert_eq!(notes_of(&mut kept), None);
        }
        let first = page(true, false);
        clip(&mut kept).refresh_notes(SongNotes::Page(Arc::clone(&first)));
        assert_eq!(notes_of(&mut kept), Some(Arc::clone(&first)));
        // The player going on to other songs, or a later answer, takes nothing away.
        for notes in [
            SongNotes::Awaited,
            SongNotes::Nothing,
            empty(),
            SongNotes::Page(page(true, true)),
        ] {
            clip(&mut kept).refresh_notes(notes);
            assert_eq!(notes_of(&mut kept), Some(Arc::clone(&first)));
        }
    }

    #[test]
    fn only_a_clip_that_is_to_have_notes_has_its_song_looked_up() {
        for notes in [SongNotes::Awaited, SongNotes::Page(page(true, true))] {
            let mut page = with_notes("handwritten", notes, WIDE);
            assert_eq!(page.song_to_look_up(), Some(song("a").lyrics_key()));
            for formats in [NARROW, &[]] {
                page.formats = formats.to_vec();
                assert_eq!(page.song_to_look_up(), None);
            }
            page.formats = WIDE.to_vec();
            for layout in Layout::all() {
                clip(&mut page).take_style(layout);
                let wanted = page.song_to_look_up();
                assert_eq!(wanted.is_some(), layout.shows_notes, "{layout:?}");
            }
            clip(&mut page).take_style(layout("handwritten"));
            clip(&mut page).notes_on = false;
            assert_eq!(page.song_to_look_up(), None);
            clip(&mut page).notes_on = true;
            page.export().expect("a request");
            assert_eq!(page.song_to_look_up(), None);
        }
    }

    /// The columns of the page are level at the top and at the bottom, and nothing is on anything
    /// else, in every style and with every remark.
    #[test]
    fn two_columns_are_level_and_nothing_overlaps() {
        let progress = || Progress {
            title: "Exporting 9:16 (1/2), 42%".into(),
            fraction: 0.4,
            queued: 1,
        };
        for (width, height) in [(860.0, 596.0), (1020.0, 596.0), (1028.0, 724.0)] {
            for style in Layout::all() {
                for busy in [false, true] {
                    let mut page = opened(style.id, &found(sung(40)), marks(20_000, 40_000));
                    let mut screen = Screen::new();
                    // Sizes like those of a window of 1280×720.
                    screen.window = Vec2::new(1280.0, 720.0);
                    screen.panel = Vec2::new(width, height);
                    if busy {
                        clip(&mut page).set_range((ms(0), ms(190_000)));
                        clip(&mut page).files = Files::default();
                        screen.playing = Some(song("b"));
                        screen.progress = Some(progress());
                    }
                    let shapes = screen.shapes(&mut page, vec![]);
                    let all = texts(&shapes);
                    let at = |text: &str| find(&shapes, text)[0].y;
                    let button = all.iter().find(|(t, _)| t.starts_with("Export "));
                    let button = button.expect("the button").1.center().y;
                    let end = if busy { "3:10.0" } else { "0:40.0" };
                    assert!((at(end) - button).abs() < 2.0, "{width} {style:?}");
                    let panel = Rect::from_min_size(Pos2::new(200.0, 100.0), screen.panel);
                    if !busy {
                        // Everything is there without scrolling.
                        assert!(at("Quality") < button - 30.0, "{width} {style:?}");
                        assert!(at("Style") > panel.top() + 20.0);
                    }
                    for (text, rect) in &all {
                        assert_ne!(text, "Unaligned", "{width} {style:?}");
                        let across = rect.x_range();
                        let inside = across.min > panel.left() && across.max < panel.right();
                        assert!(inside, "{width} {text} {rect:?}");
                    }
                    if !busy {
                        for (i, (text, rect)) in all.iter().enumerate() {
                            let rect = rect.shrink(1.0);
                            let over = all[..i].iter().find(|(_, r)| r.intersects(rect));
                            assert!(over.is_none(), "{width} {text} {over:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_longest_times_leave_room_for_what_changes_them() {
        let mut page = opened("blend", &found(sung(40)), Marks::default());
        {
            let clip = clip(&mut page);
            clip.song.duration = Some(ms(4_000_000));
            clip.span = ms(4_000_000);
            clip.set_range((ms(3_600_000), ms(3_660_000)));
        }
        let mut screen = Screen::new();
        screen.window = Vec2::new(1280.0, 720.0);
        screen.panel = Vec2::new(860.0, 596.0);
        let all = screen.texts(&mut page);
        let of = |texts: &[&str]| -> Vec<Rect> {
            let shown = all.iter().filter(|(t, _)| texts.contains(&t.as_str()));
            shown.map(|(_, rect)| *rect).collect()
        };
        let mut line = of(&["Start", "Set to now", "End"]);
        line.sort_by(|a, b| a.left().total_cmp(&b.left()));
        assert_eq!(line.len(), 4);
        for pair in line.windows(2) {
            assert!(pair[0].right() + 4.0 < pair[1].left());
        }
        let times = of(&["60:00.0", "61:00.0"]);
        assert!(times[1].left() - times[0].right() > 4.0 * CONTROL_HEIGHT * t_scale(&screen));
    }

    #[test]
    fn a_window_twice_as_large_has_everything_twice_as_large() {
        let texts = |scale: f32| {
            let mut page = opened("vibrant", &found(sung(40)), marks(20_000, 40_000));
            let mut screen = Screen::new();
            screen.window *= scale;
            screen.panel *= scale;
            let texts = screen.texts(&mut page);
            let corner = Vec2::new(200.0, 100.0);
            texts
                .into_iter()
                .map(move |(t, r)| (t, r.translate(-corner)))
        };
        let (small, large): (Vec<_>, Vec<_>) = (texts(1.0).collect(), texts(2.0).collect());
        assert_eq!(small.len(), large.len());
        for ((text, a), (_, b)) in small.iter().zip(&large) {
            // Whole pixels and the hinting of the font leave small differences.
            let off = b.center() - 2.0 * a.center().to_vec2();
            assert!(off.to_vec2().length() < 7.0, "{text} {off}");
            assert!((b.height() - 2.0 * a.height()).abs() < 3.0, "{text}");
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
