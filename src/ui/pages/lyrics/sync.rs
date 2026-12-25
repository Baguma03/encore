//! The two views of the Lyrics page that time lyrics while the song plays: one stamps the lines of
//! the editor's text one by one, the other shifts and stretches the lyrics in use.

use std::time::Duration;

use egui::{
    Align, Align2, Event, Id, Key, Label, Layout, Painter, Pos2, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};
use encore::lyrics::sync_edit::{tap_time, Clock};
use encore::lyrics::{Lyrics, LyricsInfo, LyricsState};

use super::super::export::part;
use super::super::Choice;
use super::draft::Draft;
use super::{elided, fmt_offset, fmt_position, Live, PlaybackKey, Shown, NO_TIME};
use crate::player::Command;

use crate::ui::kit::{
    self, body_font, button, card, card_inset, chip, control_font, heading, hit, hit_at, mono_font,
    muted, paint_key_cap, settings, small_font, switch_row, title_font, Emphasis, Icon, Setting,
    TimeText, ACTION_HEIGHT, CONTROL_HEIGHT, CONTROL_RADIUS, GAP_L, GAP_M, GAP_S, GAP_XL, PAGE_PAD,
};
use crate::ui::panel_theme::PanelTheme;
use crate::ui::{clamp_seek, fmt_time};

/// Most width of a view that times lyrics.
const WIDTH: f32 = 720.0;
/// Height of a page below which the sync view leaves out its keys, and has less room around it.
const HINTS_FROM: f32 = 420.0;
const LOW: f32 = 560.0;

/// Offset nudges, in milliseconds, with their labels.
const OFFSET_STEPS: [(i64, &str); 4] = [
    (-500, "−0.5 s"),
    (-100, "−0.1 s"),
    (100, "+0.1 s"),
    (500, "+0.5 s"),
];
/// Largest offset the nudges reach either way.
const MAX_OFFSET_MS: i64 = 60_000;
/// Width of the offset between its steps.
const OFFSET_WIDTH: f32 = 86.0;
/// The three lyric lines at the playback position: their box, the middle of the first, the step to
/// the next and the place of their text.
const LIVE_HEIGHT: f32 = 112.0;
const LIVE_FIRST: f32 = 22.0;
const LIVE_STEP: f32 = 34.0;
const LIVE_TEXT: f32 = 64.0;

/// Clicking a line's time plays from this long before the line, to hear the lead-in.
const LEAD_IN: Duration = Duration::from_secs(1);
/// Step of a line's ± nudges, in milliseconds.
const LINE_NUDGE_MS: i64 = 100;
const SYNC_ROW: f32 = 38.0;
const SYNC_ROW_GAP: f32 = 2.0;
/// The list has at least this many rows, whatever else the page has room for.
const LEAST_ROWS: f32 = 3.0;
/// Width of a line's time.
const TIME_COLUMN: f32 = 96.0;
/// The tint and the outline of the next line to stamp.
const NEXT_TINT: u8 = 22;
const NEXT_EDGE: f32 = 1.5;
const HOVER_TINT: u8 = 10;
const TIME_TINT: u8 = 18;
/// The bar at the line that is sung: its size and where it is from the row's edge.
const SUNG_BAR: Vec2 = Vec2::new(3.0, 22.0);
const SUNG_AT: f32 = 5.0;
/// Size of the time above the list, as a share of a time that is set.
const READOUT: f32 = 1.0;
/// Height of a row of key caps, the gap after each cap and before what the keys do, and the gap
/// between two rows.
const HINT_HEIGHT: f32 = 24.0;
const HINT_CAP_GAP: f32 = 4.0;
const HINT_TEXT_GAP: f32 = 2.0;
const HINT_GAP: f32 = 4.0;

/// What a key does in the sync view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncKey {
    Stamp,
    Back,
    SeekBack,
    SeekForward,
    TogglePause,
    Gap,
    Cancel,
    LineDown,
    LineUp,
}

impl SyncKey {
    /// Whether holding the key acts again on each repeat.
    fn repeats(self) -> bool {
        matches!(self, Self::LineDown | Self::LineUp)
    }

    /// What the key asks of the player, if it is one for that.
    pub(super) fn playback(self) -> Option<PlaybackKey> {
        Some(match self {
            Self::SeekBack => PlaybackKey::SeekBack,
            Self::SeekForward => PlaybackKey::SeekForward,
            Self::TogglePause => PlaybackKey::TogglePause,
            _ => return None,
        })
    }
}

/// The sync view's keys. They act without Ctrl, Alt or the command key.
pub fn sync_key(key: Key) -> Option<SyncKey> {
    Some(match key {
        Key::Space | Key::Enter => SyncKey::Stamp,
        Key::Backspace => SyncKey::Back,
        Key::ArrowLeft => SyncKey::SeekBack,
        Key::ArrowRight => SyncKey::SeekForward,
        Key::P => SyncKey::TogglePause,
        Key::G => SyncKey::Gap,
        Key::Escape => SyncKey::Cancel,
        Key::J | Key::ArrowDown => SyncKey::LineDown,
        Key::K | Key::ArrowUp => SyncKey::LineUp,
        _ => return None,
    })
}

/// Takes the sync view's keys out of `events` and returns what the presses among them do.
/// Repeats of a held key count only for the keys that [repeat](SyncKey::repeats).
pub(super) fn take_sync_keys(events: &mut Vec<Event>) -> Vec<SyncKey> {
    let mut keys = Vec::new();
    events.retain(|e| match e {
        Event::Key {
            key,
            pressed,
            repeat,
            modifiers,
            ..
        } if !(modifiers.ctrl || modifiers.alt || modifiers.command) => {
            let Some(action) = sync_key(*key) else {
                return true;
            };
            if *pressed && (!*repeat || action.repeats()) {
                keys.push(action);
            }
            false
        }
        _ => true,
    });
    keys
}

/// Why stretching is unavailable for the shown lyrics, or None when it is available.
fn stretch_blocker(info: Option<&LyricsInfo>, duration: Option<Duration>) -> Option<&'static str> {
    let Some(info) = info else {
        return Some("No lyrics to stretch");
    };
    if info.can_stretch {
        None
    } else if !info.synced {
        Some("Only synced lyrics can be stretched")
    } else if info.length.is_none() {
        Some("The lyrics have no [length:] tag")
    } else if duration.is_none_or(|d| d.is_zero()) {
        Some("The song's length is unknown")
    } else {
        Some("The [length:] tag is too far from the song's length")
    }
}

/// The new offset after a nudge of `step` milliseconds, within ±[`MAX_OFFSET_MS`].
fn nudged(offset_ms: i64, step: i64) -> i64 {
    (offset_ms + step).clamp(-MAX_OFFSET_MS, MAX_OFFSET_MS)
}

/// `text` in a label that is cut off where there is no more room.
fn note(ui: &mut Ui, t: &PanelTheme, text: &str, color: egui::Color32) {
    let text = RichText::new(text).font(small_font(t)).color(color);
    ui.add(Label::new(text).truncate());
}

/// The column of a view on `panel`, and the line at its foot for its buttons.
fn column(t: &PanelTheme, panel: Rect) -> (Rect, Rect) {
    let pad = if panel.height() < t.px(LOW) {
        GAP_XL
    } else {
        PAGE_PAD
    };
    let page = panel.shrink2(Vec2::new(t.px(PAGE_PAD), t.px(pad)));
    let width = page.width().min(t.px(WIDTH)).floor();
    let left = (page.center().x - width / 2.0).round();
    let page = page.with_min_x(left).with_max_x(left + width);
    let foot = page.with_min_y(page.bottom() - t.px(ACTION_HEIGHT));
    (page.with_max_y(foot.top() - t.px(GAP_M)), foot)
}

impl Draft {
    /// The clock of the sync view's lines for this song.
    fn clock(&self, shown: &Shown) -> Option<Clock> {
        let doc = &self.sync.as_ref()?.session.doc;
        Some(doc.clock(shown.adjustments, self.song().duration))
    }

    /// The lines of the sync view that have times, as the display would show them once saved.
    pub(super) fn stamped(&self, shown: &Shown) -> Option<Lyrics> {
        let doc = &self.sync.as_ref()?.session.doc;
        let clock = self.clock(shown)?;
        (doc.stamped() > 0).then(|| clock.lyrics(doc))
    }

    /// Does what `key` says in the sync view, with the song at `elapsed`, but for its playback.
    pub(super) fn sync_key(
        &mut self,
        key: SyncKey,
        elapsed: Option<Duration>,
        playing: bool,
        shown: &Shown,
    ) {
        let Some(clock) = self.clock(shown) else {
            return;
        };
        let Some(sync) = self.sync.as_mut() else {
            return;
        };
        let tap = elapsed.map(|at| clock.file_time(tap_time(at, playing)));
        match (key, tap) {
            (SyncKey::Stamp, Some(at)) => sync.session.stamp(at),
            (SyncKey::Gap, Some(at)) => sync.session.gap(at),
            (SyncKey::Back, _) => sync.session.back(),
            (SyncKey::LineDown, _) => {
                sync.scroll |= sync.session.select_below();
                return;
            }
            (SyncKey::LineUp, _) => {
                sync.scroll |= sync.session.select_above();
                return;
            }
            (SyncKey::Cancel, _) => return self.cancel_sync(),
            _ => return,
        }
        sync.scroll = true;
    }

    /// Stamps the lines of the editor's text. The list takes what the rest leaves of the page.
    pub(super) fn sync_view(
        &mut self,
        ui: &mut Ui,
        t: &PanelTheme,
        live: &Live<'_>,
    ) -> Option<Choice> {
        let clock = self.clock(&live.shown)?;
        let panel = live.place.panel;
        let (page, foot) = column(t, panel);
        let mut inside = part(ui, "sync", page.expand(t.px(GAP_S)));
        let mut ui_page = inside.new_child(UiBuilder::new().max_rect(page));
        ui_page.spacing_mut().item_spacing = Vec2::new(t.px(GAP_S), 0.0);
        self.sync_controls(&mut ui_page, t, live, clock);
        ui_page.add_space(t.px(GAP_M));

        let hints = panel.height() >= t.px(HINTS_FROM);
        let below = if hints {
            t.px(2.0 * HINT_HEIGHT + HINT_GAP + GAP_M)
        } else {
            0.0
        };
        let room = page.bottom() - ui_page.cursor().top() - below - 2.0 * card_inset(t);
        let height = room.max(LEAST_ROWS * t.px(SYNC_ROW + SYNC_ROW_GAP));
        let choice = self.sync_list(&mut ui_page, t, live, clock, height.floor());
        if hints {
            ui_page.add_space(t.px(GAP_M));
            key_hints(&mut ui_page, t, SYNC_LINE_HINTS);
            ui_page.add_space(t.px(HINT_GAP));
            key_hints(&mut ui_page, t, SYNC_OTHER_HINTS);
        }

        let said = self.sync_note(t);
        let [mut apply, mut cancel] = [false; 2];
        let layout = Layout::right_to_left(Align::Center);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(foot).layout(layout));
        ui.spacing_mut().item_spacing.x = t.px(GAP_S);
        let button = |ui: &mut Ui, emphasis, text: &str, tip: &str| {
            let button = button(ui, t, emphasis, text, true);
            button.on_hover_text(tip).clicked()
        };
        let tip = "Write the times into the editor; Save keeps them";
        apply |= button(&mut ui, Emphasis::Primary, "Apply", tip);
        let tip = "Back to the editor without the times (Esc)";
        cancel |= button(&mut ui, Emphasis::Secondary, "Cancel", tip);
        if let Some((text, color)) = said {
            ui.add_space(t.px(GAP_S));
            note(&mut ui, t, &text, color);
        }
        if apply {
            self.apply_sync();
        } else if cancel {
            self.cancel_sync();
        }
        choice
    }

    /// What there is to say about the lines, or what went wrong.
    fn sync_note(&self, t: &PanelTheme) -> Option<(String, egui::Color32)> {
        let doc = &self.sync.as_ref()?.session.doc;
        let early = doc.out_of_order().iter().filter(|&&early| early).count();
        let open = doc.unstamped();
        if let Some(error) = &self.error {
            Some((error.clone(), t.warning))
        } else if early > 0 {
            let s = if early == 1 { " is" } else { "s are" };
            let text = format!("{early} line{s} earlier than the line before");
            Some((text, t.warning))
        } else if open > 0 && doc.stamped() > 0 {
            let s = if open == 1 { "" } else { "s" };
            let text = format!("{open} line{s} without a time stay unsynced");
            Some((text, t.muted))
        } else {
            None
        }
    }

    /// Where the song is, how many lines have times, and what else can be done to them.
    fn sync_controls(&mut self, ui: &mut Ui, t: &PanelTheme, live: &Live<'_>, clock: Clock) {
        let Some(sync) = self.sync.as_mut() else {
            return;
        };
        card(ui, t, |ui| {
            ui.horizontal(|ui| {
                ui.set_height(t.px(ACTION_HEIGHT));
                let (text, color) = match live.elapsed {
                    Some(at) => (fmt_position(at), t.heading),
                    None => (NO_TIME.to_owned(), t.muted),
                };
                let time = TimeText::large(ui.painter(), t, &text, color, READOUT);
                let size = Vec2::new(time.width(), t.px(ACTION_HEIGHT));
                let (place, _) = ui.allocate_exact_size(size, Sense::hover());
                time.paint(ui.painter(), place);
                ui.add_space(t.px(GAP_S));
                let doc = &sync.session.doc;
                let lines = doc.lines.iter().filter(|line| !line.is_gap());
                let done = lines.clone().filter(|line| line.time.is_some()).count();
                let count = format!("{done} of {} lines timed", lines.count());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let clear = chip(ui, t, "Clear", false, sync.session.doc.stamped() > 0)
                        .on_hover_text("Remove every line's time");
                    if clear.clicked() {
                        sync.session.doc.clear();
                        sync.session.next = sync.session.doc.first_open();
                        sync.scroll = true;
                    }
                    let gap = chip(ui, t, "Gap", false, live.elapsed.is_some())
                        .on_hover_text("Mark an instrumental break before the next line now (G)");
                    if let (true, Some(at)) = (gap.clicked(), live.elapsed) {
                        sync.session.gap(clock.file_time(at));
                        sync.scroll = true;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        note(ui, t, &count, t.body);
                    });
                });
            });
        });
    }

    /// Every line with its time; the next line to stamp is outlined and the line showing at the
    /// playback position is in the accent colour.
    fn sync_list(
        &mut self,
        ui: &mut Ui,
        t: &PanelTheme,
        live: &Live<'_>,
        clock: Clock,
        height: f32,
    ) -> Option<Choice> {
        let duration = self.song().duration;
        let sync = self.sync.as_mut()?;
        let early = sync.session.doc.out_of_order();
        let active = live
            .elapsed
            .and_then(|at| clock.active(&sync.session.doc, at));
        let mut action = None;
        card(ui, t, |ui| {
            let area = ScrollArea::vertical()
                .id_salt("lyrics-sync")
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink(false);
            area.show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = t.px(SYNC_ROW_GAP);
                let width = ui.available_width();
                let lines = &sync.session.doc.lines;
                for (i, (line, &early)) in lines.iter().zip(&early).enumerate() {
                    let row = SyncRow {
                        index: i,
                        time: line.time,
                        text: &line.text,
                        next: sync.session.next == Some(i),
                        active: active == Some(i),
                        early,
                    };
                    let (rect, asked) = sync_row(ui, t, &row, width, live.elapsed.is_some());
                    let last = i + 1 == lines.len() && sync.session.next.is_none();
                    if sync.scroll && (row.next || last) {
                        ui.scroll_to_rect(rect, Some(Align::Center));
                    }
                    if let Some(asked) = asked {
                        action = Some((i, asked));
                    }
                }
                sync.scroll = false;
            });
        });
        let (i, action) = action?;
        let session = &mut sync.session;
        match action {
            RowAction::Select => session.select(i),
            RowAction::Seek => {
                let at = clock.song_time(session.doc.lines[i].time?);
                let to = clamp_seek(at.saturating_sub(LEAD_IN), duration);
                return Some(Choice::Playback(Command::SeekTo(to)));
            }
            RowAction::Nudge(ms) => session.doc.nudge(i, ms),
            RowAction::StampNow => {
                let at = clock.file_time(live.elapsed?);
                session.doc.set(i, Some(at));
            }
        }
        None
    }

    /// Shifts and stretches the lyrics in use. What does not fit scrolls above the way back.
    pub(super) fn timing_view(&mut self, ui: &mut Ui, t: &PanelTheme, live: &Live<'_>) {
        let (page, foot) = column(t, live.place.panel);
        let mut inside = part(ui, "timing", page.expand(t.px(GAP_S)));
        let mut inside = inside.new_child(UiBuilder::new().max_rect(page));
        let area = ScrollArea::vertical().id_salt("timing").auto_shrink(false);
        area.show(&mut inside, |ui| {
            let name = "Timing";
            ui.label(RichText::new(name).font(title_font(t)).color(t.heading));
            ui.add_space(t.px(GAP_L));
            self.timing_card(ui, t, live);
        });
        let layout = Layout::right_to_left(Align::Center);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(foot).layout(layout));
        ui.spacing_mut().item_spacing.x = t.px(GAP_S);
        if button(&mut ui, t, Emphasis::Secondary, "Back", true).clicked() {
            self.timing = false;
            self.error = None;
            ui.ctx().request_repaint();
        } else if let Some(error) = &self.error {
            note(&mut ui, t, error, t.warning);
        }
    }

    fn timing_card(&mut self, ui: &mut Ui, t: &PanelTheme, live: &Live<'_>) {
        let info = live.shown.info.as_deref();
        let synced = info.is_some_and(|info| info.synced);
        let adj = live.shown.adjustments;
        let mut next = adj;
        card(ui, t, |ui| {
            let title = [self.song().title.trim(), self.song().artist.trim()];
            let title = title.into_iter().filter(|part| !part.is_empty());
            heading(ui, t, &title.collect::<Vec<_>>().join(", "));
            live_lines(ui, t, &live.shown.state, live.elapsed);
            let small = |text: &str| Label::new(muted(t, text, small_font(t)));
            if !live.place.lyrics_visible {
                ui.add(small(
                    "Lyrics are hidden on the display. Close the window and press Y to show them.",
                ));
            }
            kit::wrapping(ui, t, |ui| {
                let mut steps = |ui: &mut Ui, steps: &[(i64, &str)]| {
                    for &(step, label) in steps {
                        if chip(ui, t, label, false, synced).clicked() {
                            next.offset_ms = nudged(adj.offset_ms, step);
                        }
                    }
                };
                steps(ui, &OFFSET_STEPS[..2]);
                let size = Vec2::new(t.px(OFFSET_WIDTH), t.px(CONTROL_HEIGHT));
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let color = if synced { t.heading } else { t.disabled_text() };
                let (text, font) = (fmt_offset(adj.offset_ms), control_font(t));
                let painter = ui.painter();
                painter.text(rect.center(), Align2::CENTER_CENTER, text, font, color);
                steps(ui, &OFFSET_STEPS[2..]);
                // At the end of the line, or on the next one when it is full.
                let spare = ui.available_size_before_wrap().x - kit::chip_width(ui, t, "Reset");
                ui.add_space(spare.max(0.0));
                let reset = chip(ui, t, "Reset", false, adj.offset_ms != 0)
                    .on_hover_text("Back to the file's own timing");
                if reset.clicked() {
                    next.offset_ms = 0;
                }
            });
            ui.add(small(if synced {
                "Positive values show every line later, negative earlier."
            } else {
                "Timing applies to synced lyrics."
            }));
            let blocker = stretch_blocker(info, self.song().duration);
            let setting = Setting::full(
                Icon::Stretch,
                "Stretch to song length",
                "For a sped-up or slowed version of the song",
            );
            let row = settings(ui, |ui| {
                switch_row(ui, t, &setting.blocked(blocker), adj.stretch)
            });
            let row = if blocker.is_none() {
                row.on_hover_text(
                    "Scales line times by the song's length over the lyrics' [length:] tag",
                )
            } else {
                row
            };
            if row.clicked() {
                next.stretch = !adj.stretch;
            }
            ui.add(small("Changes show at once and are kept for this song."));
        });
        if next != adj {
            match live.place.provider.set_adjustments(self.key(), next) {
                Ok(()) => self.error = None,
                Err(e) => self.error = Some(format!("Couldn't save the timing: {e}")),
            }
        }
    }
}

/// The previous, active and next lyric lines at the playback position, with their times.
fn live_lines(ui: &mut Ui, t: &PanelTheme, state: &LyricsState, elapsed: Option<Duration>) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, t.px(LIVE_HEIGHT)), Sense::hover());
    let painter = ui.painter();
    kit::fill_well(painter, t, rect);
    let lines = match state {
        LyricsState::Found(l) => match l.as_ref() {
            Lyrics::Synced(lines) if !lines.is_empty() => Some((l, lines)),
            _ => None,
        },
        _ => None,
    };
    let message = match (lines, elapsed) {
        (None, _) => Some("No synced lyrics to time"),
        (Some(_), None) => Some("The song isn't playing"),
        _ => None,
    };
    if let Some(message) = message {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            message,
            body_font(t),
            t.muted,
        );
        return;
    }
    let (Some((lyrics, lines)), Some(elapsed)) = (lines, elapsed) else {
        return;
    };
    let current = lyrics.current_line(elapsed);
    let pad = t.px(GAP_M);
    let text_left = rect.left() + t.px(LIVE_TEXT);
    let text_width = rect.right() - pad - text_left;
    let rows: [(Option<usize>, bool); 3] = [
        (current.and_then(|i| i.checked_sub(1)), false),
        (current, true),
        (current.map_or(Some(0), |i| Some(i + 1)), false),
    ];
    for (row, (index, active)) in rows.into_iter().enumerate() {
        let y = rect.top() + t.px(LIVE_FIRST + row as f32 * LIVE_STEP);
        let Some(line) = index.and_then(|i| lines.get(i)) else {
            if active {
                painter.text(
                    Pos2::new(text_left, y),
                    Align2::LEFT_CENTER,
                    "• • •",
                    control_font(t),
                    t.muted,
                );
            }
            continue;
        };
        let text = match line.text.trim() {
            "" => "• • •",
            text => text,
        };
        let (font, color) = if active {
            (control_font(t), t.heading)
        } else {
            (body_font(t), t.muted)
        };
        painter.text(
            Pos2::new(rect.left() + pad, y),
            Align2::LEFT_CENTER,
            fmt_time(line.time),
            small_font(t),
            if active { t.accent } else { t.muted },
        );
        let galley = elided(painter, text, font, color, text_width);
        painter.galley(
            Pos2::new(text_left, y - galley.size().y / 2.0),
            galley,
            color,
        );
    }
}

/// What a sync row shows.
struct SyncRow<'a> {
    index: usize,
    time: Option<Duration>,
    text: &'a str,
    /// The next line to stamp.
    next: bool,
    /// Showing at the playback position.
    active: bool,
    /// Earlier than the line before.
    early: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowAction {
    Select,
    /// Play from just before the line.
    Seek,
    Nudge(i64),
    StampNow,
}

/// One line of the sync list: its time, which seeks there; its text, which selects it as the
/// next line to stamp; and, on the hovered and the next line, ± nudges and a stamp button.
/// `live` is whether the song is the player's, which seeking and stamping need.
fn sync_row(
    ui: &mut Ui,
    t: &PanelTheme,
    row: &SyncRow<'_>,
    width: f32,
    live: bool,
) -> (Rect, Option<RowAction>) {
    let (rect, response) = hit(ui, Vec2::new(width, t.px(SYNC_ROW)), true);
    let response = response.on_hover_text("Stamp this line next");
    let painter = ui.painter().clone();
    let hovered = ui.rect_contains_pointer(rect);
    let mut action = response.clicked().then_some(RowAction::Select);

    let radius = t.px(CONTROL_RADIUS);
    if row.next {
        painter.rect(
            rect,
            radius,
            t.wash(NEXT_TINT),
            Stroke::new(t.px(NEXT_EDGE), t.accent),
            StrokeKind::Inside,
        );
    } else if hovered {
        painter.rect_filled(rect, radius, t.layer(HOVER_TINT));
    }
    if row.active {
        let bar = Rect::from_center_size(
            Pos2::new(rect.left() + t.px(SUNG_AT), rect.center().y),
            SUNG_BAR * t.scale,
        );
        painter.rect_filled(bar, bar.width() / 2.0, t.accent);
    }

    // Time: seeks to just before the line.
    let time_rect = Rect::from_min_size(
        rect.min + Vec2::new(t.px(GAP_M), (rect.height() - t.px(CONTROL_HEIGHT)) / 2.0),
        Vec2::new(t.px(TIME_COLUMN - GAP_M), t.px(CONTROL_HEIGHT)),
    );
    let seekable = live && row.time.is_some();
    let time_id = Id::unique(("lyrics-sync-time", row.index));
    let mut time_resp = hit_at(ui, time_rect, time_id, seekable);
    if seekable {
        time_resp = time_resp.on_hover_text("Play from 1 s before this line");
        if time_resp.hovered() {
            painter.rect_filled(time_rect, radius, t.layer(TIME_TINT));
        }
        if time_resp.clicked() {
            action = Some(RowAction::Seek);
        }
    }
    if row.early {
        time_resp.on_hover_text("Earlier than the line before");
    }
    let time_color = if row.early {
        t.warning
    } else if row.active {
        t.accent
    } else if row.time.is_some() {
        t.text
    } else {
        t.muted
    };
    let time_text = row.time.map_or_else(|| NO_TIME.to_owned(), fmt_position);
    painter.text(
        time_rect.center(),
        Align2::CENTER_CENTER,
        time_text,
        mono_font(t),
        time_color,
    );

    // Buttons from the right: stamp now, +, −.
    let controls = hovered || row.next;
    let mut right = rect.right() - t.px(GAP_S);
    if controls {
        let side = Vec2::splat(t.px(CONTROL_HEIGHT));
        let mut button = |id: &str, icon: Icon, tip: &str, enabled: bool| {
            let r = Align2::RIGHT_CENTER.anchor_size(Pos2::new(right, rect.center().y), side);
            right = r.left() - t.px(GAP_S);
            kit::nudge(ui, t, r, Id::unique((id, row.index)), icon, enabled)
                .on_hover_text(tip)
                .clicked()
        };
        if button(
            "sync-stamp",
            Icon::Timer,
            "Set to the playback position",
            live,
        ) {
            action = Some(RowAction::StampNow);
        }
        let timed = row.time.is_some();
        if button("sync-later", Icon::Plus, "0.1 s later", timed) {
            action = Some(RowAction::Nudge(LINE_NUDGE_MS));
        }
        if button("sync-earlier", Icon::Minus, "0.1 s earlier", timed) {
            action = Some(RowAction::Nudge(-LINE_NUDGE_MS));
        }
    }

    // Text.
    let gap = row.text.trim().is_empty();
    let text = if gap { "• • •" } else { row.text };
    let (font, color) = if row.active {
        (control_font(t), t.accent)
    } else if gap {
        (control_font(t), t.muted)
    } else if row.time.is_some() || row.next {
        (body_font(t), t.heading)
    } else {
        (body_font(t), t.body)
    };
    let left = rect.left() + t.px(TIME_COLUMN + GAP_M);
    let galley = elided(&painter, text, font, color, right - left);
    painter.galley(
        Pos2::new(left, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    (rect, action)
}

/// Key caps and what they do, for [`key_hints`].
type Hints = [(&'static [&'static str], &'static str)];

/// The sync view's keys that act on its lines. Its keys are too wide for one row.
const SYNC_LINE_HINTS: &Hints = &[
    (&["Space"], "stamp"),
    (&["Bksp"], "back"),
    (&["J", "K", "↓", "↑"], "line"),
    (&["G"], "gap"),
];

/// The sync view's other keys.
const SYNC_OTHER_HINTS: &Hints = &[
    (&["←", "→"], "3 s"),
    (&["P"], "play/pause"),
    (&["Esc"], "cancel"),
];

/// A centred row of outlined key caps with what they do.
fn key_hints(ui: &mut Ui, t: &PanelTheme, hints: &Hints) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, t.px(HINT_HEIGHT)), Sense::hover());
    let painter = ui.painter();
    let (group_gap, cap_gap, text_gap) = (t.px(GAP_L), t.px(HINT_CAP_GAP), t.px(HINT_TEXT_GAP));
    // Laid out once to centre the row.
    let measure = |painter: &Painter| {
        let mut x = 0.0;
        for (i, (caps, label)) in hints.iter().enumerate() {
            if i > 0 {
                x += group_gap;
            }
            for cap in caps.iter() {
                let off = Pos2::new(-10_000.0, -10_000.0);
                x += paint_key_cap(painter, t, cap, off) + cap_gap;
            }
            x += text_gap
                + painter
                    .layout_no_wrap((*label).to_owned(), small_font(t), t.body)
                    .size()
                    .x;
        }
        x
    };
    let total = measure(painter);
    let mut x = rect.center().x - total / 2.0;
    let mid = rect.center().y;
    for (i, (caps, label)) in hints.iter().enumerate() {
        if i > 0 {
            x += group_gap;
        }
        for cap in caps.iter() {
            x += paint_key_cap(painter, t, cap, Pos2::new(x, mid)) + cap_gap;
        }
        x += text_gap;
        let galley = painter.layout_no_wrap((*label).to_owned(), small_font(t), t.body);
        let w = galley.size().x;
        painter.galley(Pos2::new(x, mid - galley.size().y / 2.0), galley, t.body);
        x += w;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use egui::Modifiers;
    use encore::lyrics::{Adjustments, Origin};

    use super::*;

    #[test]
    fn sync_view_keys() {
        for (key, does) in [
            (Key::Space, SyncKey::Stamp),
            (Key::Enter, SyncKey::Stamp),
            (Key::Backspace, SyncKey::Back),
            (Key::P, SyncKey::TogglePause),
            (Key::G, SyncKey::Gap),
            (Key::Escape, SyncKey::Cancel),
            (Key::J, SyncKey::LineDown),
            (Key::ArrowDown, SyncKey::LineDown),
            (Key::K, SyncKey::LineUp),
            (Key::ArrowUp, SyncKey::LineUp),
        ] {
            assert_eq!(sync_key(key), Some(does), "{key:?}");
        }
        for key in [Key::Y, Key::Tab, Key::F11] {
            assert_eq!(sync_key(key), None, "{key:?}");
        }
    }

    #[test]
    fn offsets_have_an_end() {
        assert_eq!(nudged(59_900, 500), MAX_OFFSET_MS);
        assert_eq!(nudged(-100, -100), -200);
    }

    #[test]
    fn sync_keys_leave_the_input_and_only_line_moves_repeat() {
        let press = |key, repeat, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers,
        };
        let none = Modifiers::NONE;
        let mut events = vec![
            press(Key::J, false, none),
            press(Key::J, true, none),
            press(Key::ArrowDown, true, none),
            press(Key::K, true, none),
            press(Key::ArrowUp, true, none),
            Event::Key {
                key: Key::J,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: none,
            },
        ];
        assert_eq!(
            take_sync_keys(&mut events),
            vec![
                SyncKey::LineDown,
                SyncKey::LineDown,
                SyncKey::LineDown,
                SyncKey::LineUp,
                SyncKey::LineUp,
            ]
        );
        assert!(events.is_empty());
        // Every other key acts once per press, and its repeats are still taken.
        for key in [
            Key::Space,
            Key::Enter,
            Key::Backspace,
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::P,
            Key::G,
            Key::Escape,
        ] {
            let mut events = vec![press(key, true, none)];
            assert_eq!(take_sync_keys(&mut events), vec![], "{key:?}");
            assert!(events.is_empty(), "{key:?}");
        }
        // Keys of other views stay in the input, as do the view's keys with Ctrl or Alt.
        let mut events = vec![
            press(Key::Y, false, none),
            press(Key::J, false, Modifiers::CTRL),
            press(Key::ArrowDown, false, Modifiers::ALT),
        ];
        assert_eq!(take_sync_keys(&mut events), vec![]);
        assert_eq!(events.len(), 3);
    }

    #[test]
    fn stretch_needs_a_length_tag() {
        let info = |synced, length: Option<u64>, can_stretch| LyricsInfo {
            origin: Origin::Manual,
            synced,
            text: Arc::from(""),
            adjustments: Adjustments::default(),
            length: length.map(Duration::from_secs),
            can_stretch,
            singers: None,
        };
        let d = Some(Duration::from_secs(200));
        assert_eq!(stretch_blocker(Some(&info(true, Some(200), true)), d), None);
        assert!(stretch_blocker(None, d).is_some());
        assert_eq!(
            stretch_blocker(Some(&info(false, None, false)), d),
            Some("Only synced lyrics can be stretched")
        );
        assert_eq!(
            stretch_blocker(Some(&info(true, None, false)), d),
            Some("The lyrics have no [length:] tag")
        );
        assert_eq!(
            stretch_blocker(Some(&info(true, Some(200), false)), None),
            Some("The song's length is unknown")
        );
    }
}
