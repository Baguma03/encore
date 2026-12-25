//! The two views of the Lyrics page that time lyrics while the song plays: one stamps the lines of
//! the editor's text one by one, the other shifts and stretches the lyrics in use.

use std::time::Duration;

use egui::{
    Align, Align2, Color32, Event, Id, Key, Label, Painter, Pos2, Rect, Response, ScrollArea,
    Sense, Ui, UiBuilder, Vec2,
};
use encore::lyrics::sync_edit::{tap_time, Clock, SyncSession};
use encore::lyrics::{LyricLine, Lyrics, LyricsInfo, LyricsState};

use super::super::export::{part, scrolled};
use super::super::Choice;
use super::draft::{Draft, Kind};
use super::{
    elided, fmt_offset, fmt_position, head_and_well, name_lyrics, one_line, page_place, row_facts,
    save_place, say, well_place, Live, Parts, PlaybackKey, Shown, HEAD, LINE_HEIGHT, LOW, NO_TIME,
    TEXT_PAD, WORDS_X,
};
use crate::player::Command;

use crate::ui::clamp_seek;
use crate::ui::kit::{
    beside_icons, body_font, control_font, hit_at, icon_button, key_cap_width, large_button,
    line_font, lyrics_well, main_button, muted, paint_key_cap, setting_row, settings, small_button,
    small_font, switch_row, text_button, text_button_size, Fade, Icon, Setting, TimeText,
    CONTROL_HEIGHT, CONTROL_RADIUS, EASE, GAP_L, GAP_M, GAP_S, GAP_XL, MAIN_HEIGHT, WELL_REACH,
};
use crate::ui::panel_theme::PanelTheme;

/// Height of a page below which the sync view leaves out its keys.
const HINTS_FROM: f32 = 420.0;

/// Offset nudges, in milliseconds, with their labels.
const OFFSET_STEPS: [(i64, &str); 4] = [
    (-500, "−0.5 s"),
    (-100, "−0.1 s"),
    (100, "+0.1 s"),
    (500, "+0.5 s"),
];
/// Largest offset the nudges reach either way.
const MAX_OFFSET_MS: i64 = 60_000;
/// Width of the offset at the end of its row.
const OFFSET_WIDTH: f32 = 72.0;
/// How long the lyrics take to get to the next line, in seconds.
const NEXT_LINE: f32 = 0.25;

/// Clicking a line's time plays from this long before the line, to hear the lead-in.
const LEAD_IN: Duration = Duration::from_secs(1);
/// Step of a line's ± nudges, in milliseconds.
const LINE_NUDGE_MS: i64 = 100;
/// The lyrics have room for at least this many lines, whatever else the page has room for.
const LEAST_LINES: f32 = 3.0;
/// Size of the time in the sync view, as a share of a time that is set.
const READOUT: f32 = 1.6;
/// Height of the buttons that stamp and step back, also on a low page, and the share of their line
/// that the first one has.
const STAMP_HEIGHTS: [f32; 2] = [72.0, 48.0];
const STAMP_SHARE: f32 = 0.64;
/// Height of a line of key caps, the gap after each cap and before what the keys do, and the width
/// of the caps in a list.
const HINT_HEIGHT: f32 = 28.0;
const HINT_CAP_GAP: f32 = 4.0;
const HINT_TEXT_GAP: f32 = 4.0;
const HINT_CAPS: f32 = 116.0;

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

    /// Stamps the lines of the editor's text, which are where the editor has them.
    pub(super) fn sync_view(
        &mut self,
        ui: &mut Ui,
        t: &PanelTheme,
        live: &Live<'_>,
    ) -> Option<Choice> {
        let clock = self.clock(&live.shown)?;
        let panel = live.place.panel;
        let page = page_place(t, panel);
        let hints = panel.height() >= t.px(HINTS_FROM);
        let large = t.px(STAMP_HEIGHTS[usize::from(panel.height() < t.px(LOW))]);
        let one = live.place.columns == 1;
        let mut parts = if one {
            Parts::column(t, page, page, t.px(MAIN_HEIGHT))
        } else {
            Parts::beside(ui, t, page)
        };

        // Where the song is, on the same line as the name of the lyrics.
        let top = parts.side.with_max_y(parts.side.top() + t.px(HEAD));
        self.progress(ui, t, live, top);
        let line = parts.side.with_min_y(top.bottom() + t.px(GAP_M));
        let line = line.with_max_y(line.top() + large);
        let mut keys = self.sync_buttons(ui, t, live, line, one);
        let mut below = parts.side.with_min_y(line.bottom() + t.px(GAP_M));
        if one {
            if hints {
                let height = flow_hints(ui, t, below, false);
                flow_hints(ui, t, below, true);
                below.min.y += height + t.px(GAP_M);
            }
            parts.text.min.y = below.top();
        } else {
            let line = below.with_max_y(below.top() + t.px(CONTROL_HEIGHT));
            keys = keys.or(self.side_buttons(ui, t, live, line.left_center() - gap(t)));
            below.min.y = line.bottom() + t.px(GAP_XL);
            if hints {
                list_hints(ui, t, below);
            }
        }

        // Before the list is drawn, which then shows it.
        if let Some(key) = keys {
            self.sync_key(key, live.elapsed, live.place.playing, &live.shown);
        }

        let least = t.px(LEAST_LINES * LINE_HEIGHT + 2.0 * TEXT_PAD);
        let (head, mut well) = head_and_well(t, parts.text);
        if one && well.height() < least {
            well = well_place(t, parts.text);
        } else {
            self.name_selected(ui, t, head);
        }
        let choice = lyrics_well(ui, t, live.place.material, well, |ui| {
            self.sync_list(ui, t, live, clock, well)
        });
        if let Some((text, color)) = self.sync_note(t) {
            say(ui, t, parts.said, &text, color);
        }

        let foot = parts.foot;
        let size = text_button_size(ui.painter(), t, "Cancel", false);
        let left = Pos2::new(foot.left(), foot.top() + t.px(MAIN_HEIGHT) / 2.0) - gap(t);
        let place = Align2::LEFT_CENTER.anchor_size(left, size);
        let id = ui.scope_id().with("cancel");
        let cancel = text_button(ui, t, place, id, "Cancel", false, true);
        let cancel = cancel.on_hover_text("Back to the editor without the times (Esc)");
        let place = save_place(ui, t, foot);
        let mut ui = ui.new_child(UiBuilder::new().id_salt("apply").max_rect(place));
        let apply = main_button(&mut ui, t, "Apply", None, true);
        let apply = apply.on_hover_text("Write the times into the editor; Save keeps them");
        if apply.clicked() {
            self.apply_sync();
        } else if cancel.clicked() {
            self.cancel_sync();
        }
        if self.sync.is_none() {
            ui.ctx().request_repaint();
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
            let text = format!("{early} line{s} earlier than the one before");
            Some((text, t.warning))
        } else if open > 0 && doc.stamped() > 0 {
            let s = if open == 1 { "" } else { "s" };
            let text = format!("{open} line{s} without a time will not show");
            Some((text, t.muted))
        } else {
            None
        }
    }

    /// Paints where the song is into `line`, and at its end how many lines have times.
    fn progress(&self, ui: &Ui, t: &PanelTheme, live: &Live<'_>, line: Rect) {
        let Some(sync) = &self.sync else {
            return;
        };
        let painter = ui.painter();
        let (text, color) = match live.elapsed {
            Some(at) => (fmt_position(at), t.heading),
            None => (NO_TIME.to_owned(), t.muted),
        };
        let time = TimeText::large(painter, t, &text, color, READOUT);
        let end = line.left() + time.width();
        time.paint(painter, line.with_max_x(end));
        let lines = sync.session.doc.lines.iter().filter(|line| !line.is_gap());
        let done = lines.clone().filter(|line| line.time.is_some()).count();
        let count = format!("{done} of {} lines timed", lines.count());
        let room = line.right() - end - t.px(GAP_L);
        let count = elided(painter, &count, body_font(t), t.body, room);
        let place = Align2::RIGHT_CENTER.align_size_within_rect(count.size(), line);
        painter.galley(place.min, count, t.body);
    }

    /// The two large buttons in `line`, with the others at its end if there is no line `below` for
    /// them. Returns the key that does what is clicked.
    fn sync_buttons(
        &mut self,
        ui: &Ui,
        t: &PanelTheme,
        live: &Live<'_>,
        line: Rect,
        others: bool,
    ) -> Option<SyncKey> {
        let session = &self.sync.as_ref()?.session;
        let stamps = live.elapsed.is_some() && session.next.is_some();
        let backs = can_step_back(session);
        let mut asked = None;
        let mut large = line;
        if others {
            let width: f32 = SIDE_BUTTONS
                .iter()
                .map(|text| side_size(ui, t, text).x)
                .sum();
            // The last word ends where the column does.
            let left = line.right() + t.px(GAP_S) - width;
            large.max.x = left - t.px(GAP_S);
            asked = self.side_buttons(ui, t, live, Pos2::new(left, line.center().y));
        }
        let width = ((large.width() - t.px(GAP_S)) * STAMP_SHARE).round();
        let stamp = large.with_max_x(large.left() + width);
        let back = large.with_min_x(stamp.right() + t.px(GAP_S));
        let id = ui.scope_id().with("stamp");
        let stamp = large_button(ui, t, stamp, id, "Stamp", true, stamps);
        let tip = "Give the marked line the time of now, and go on to the next (Space)";
        if tapped(ui, &stamp.on_hover_text(tip)) {
            asked = Some(SyncKey::Stamp);
        }
        let id = ui.scope_id().with("back");
        let back = large_button(ui, t, back, id, "Back", false, backs);
        let tip = "Go back a line and take its time away (Backspace)";
        if back.on_hover_text(tip).clicked() {
            asked = Some(SyncKey::Back);
        }
        asked
    }

    /// What else can be done to the lines, side by side from `left` on.
    fn side_buttons(
        &mut self,
        ui: &Ui,
        t: &PanelTheme,
        live: &Live<'_>,
        left: Pos2,
    ) -> Option<SyncKey> {
        let sync = self.sync.as_mut()?;
        let button = |text: &str, left: Pos2, enabled: bool| {
            let place = Align2::LEFT_CENTER.anchor_size(left, side_size(ui, t, text));
            let id = ui.scope_id().with(text);
            text_button(ui, t, place, id, text, true, enabled)
        };
        let [gap, clear] = SIDE_BUTTONS;
        let gap = button(gap, left, live.elapsed.is_some())
            .on_hover_text("Mark an instrumental break before the next line now (G)");
        let clear = button(
            clear,
            gap.rect.right_center(),
            sync.session.doc.stamped() > 0,
        )
        .on_hover_text("Remove every line's time");
        if clear.clicked() {
            sync.session.doc.clear();
            sync.session.next = sync.session.doc.first_open();
            sync.scroll = true;
        }
        tapped(ui, &gap).then_some(SyncKey::Gap)
    }

    /// Every line with its time, over `well`. The next line to stamp has a tint, and the one that
    /// is sung is bold and in the accent.
    fn sync_list(
        &mut self,
        ui: &mut Ui,
        t: &PanelTheme,
        live: &Live<'_>,
        clock: Clock,
        well: Rect,
    ) -> Option<Choice> {
        let duration = self.song().duration;
        let sync = self.sync.as_mut()?;
        let early = sync.session.doc.out_of_order();
        let active = live
            .elapsed
            .and_then(|at| clock.active(&sync.session.doc, at));
        let mut action = None;
        let area = ScrollArea::vertical()
            .id_salt("lyrics-sync")
            .auto_shrink(false);
        area.show_viewport(ui, |ui, shown| {
            let lines = &sync.session.doc.lines;
            let size = Vec2::new(well.width(), lines_height(t, lines.len()));
            let (whole, _) = ui.allocate_exact_size(size, Sense::hover());
            let fade = Fade::new(t, well, shown.min.y, size.y);
            if std::mem::take(&mut sync.scroll) {
                let next = sync.session.next.or(lines.len().checked_sub(1));
                if let Some(next) = next {
                    ui.scroll_to_rect(line_place(t, whole, next), Some(Align::Center));
                }
            }
            for (i, (line, &early)) in lines.iter().zip(&early).enumerate() {
                let place = line_place(t, whole, i);
                if !ui.is_rect_visible(place) {
                    continue;
                }
                let row = SyncRow {
                    index: i,
                    time: line.time,
                    text: &line.text,
                    next: sync.session.next == Some(i),
                    active: active == Some(i),
                    early,
                };
                let mut ui = ui.new_child(UiBuilder::new().id_salt(i).max_rect(place));
                ui.multiply_opacity(fade.at(place.center().y));
                let asked = sync_row(&ui, t, &row, place, live.elapsed.is_some());
                action = action.or(asked.map(|asked| (i, asked)));
            }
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
            // Not a tap: the line gets the very time that is shown.
            RowAction::StampNow => {
                let at = clock.file_time(live.elapsed?);
                session.doc.set(i, Some(at));
            }
        }
        None
    }

    /// Shifts and stretches the lyrics in use, which run along beside that or below it.
    pub(super) fn timing_view(&mut self, ui: &mut Ui, t: &PanelTheme, live: &Live<'_>) {
        let panel = live.place.panel;
        let page = page_place(t, panel);
        // Its first row is level with the name of the lyrics.
        let rise = (timing_setting().height(t) - t.px(HEAD)) / 2.0;
        let foot = if live.place.columns == 1 {
            let parts = Parts::column(t, page, page, t.px(MAIN_HEIGHT));
            let view = panel.with_max_y(parts.said.top());
            scrolled(ui, t, view, page.x_range(), |ui| {
                let top = ui.cursor().top();
                ui.add_space(page.top() - panel.top() - rise);
                self.timing_settings(ui, t, live);
                ui.add_space(t.px(GAP_XL));
                let used = ui.cursor().top() - top;
                let least = LEAST_LINES * LINE_HEIGHT + 2.0 * TEXT_PAD;
                let least = t.px(HEAD + GAP_M + least);
                let height = (view.height() - used).max(least).floor();
                let size = Vec2::new(ui.available_width(), height);
                let (place, _) = ui.allocate_exact_size(size, Sense::hover());
                self.lyrics_in_use(ui, t, live, place);
            });
            self.timing_error(ui, t, parts.said);
            parts.foot
        } else {
            let parts = Parts::beside(ui, t, page);
            let side = parts.side.with_min_y(parts.side.top() - rise);
            let mut inside = part(ui, "timing", side.expand(t.px(GAP_S)));
            let mut inside = inside.new_child(UiBuilder::new().max_rect(side));
            self.timing_settings(&mut inside, t, live);
            self.lyrics_in_use(ui, t, live, parts.text);
            self.timing_error(ui, t, parts.said);
            parts.foot
        };
        let place = save_place(ui, t, foot);
        let id = ui.scope_id().with("back");
        if large_button(ui, t, place, id, "Back", true, true).clicked() {
            self.timing = false;
            self.error = None;
            ui.ctx().request_repaint();
        }
    }

    fn timing_error(&self, ui: &Ui, t: &PanelTheme, place: Rect) {
        if let Some(error) = &self.error {
            say(ui, t, place, error, t.warning);
        }
    }

    /// The lyrics that the display has, with their name, over `place`.
    fn lyrics_in_use(&self, ui: &mut Ui, t: &PanelTheme, live: &Live<'_>, place: Rect) {
        let (head, well) = head_and_well(t, place);
        let used = self.rows().iter().find(|row| row.kind == Kind::Used);
        let timing = live.shown.info.as_deref();
        let timing = timing.map(|info| (info.adjustments, info.can_stretch));
        let facts = used.map_or("No lyrics".to_owned(), |row| row_facts(row, timing));
        name_lyrics(ui, t, head, &self.song().title, &facts, t.body);
        lyrics_well(ui, t, live.place.material, well, |ui| {
            running_lines(ui, t, &live.shown.state, live.elapsed, well);
        });
    }

    fn timing_settings(&mut self, ui: &mut Ui, t: &PanelTheme, live: &Live<'_>) {
        let info = live.shown.info.as_deref();
        let synced = info.is_some_and(|info| info.synced);
        let adj = live.shown.adjustments;
        let mut next = adj;
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        settings(ui, |ui| {
            let blocked = (!synced).then_some("Only synced lyrics have times");
            let setting = timing_setting().blocked(blocked);
            let reset = text_button_size(ui.painter(), t, "Reset", false);
            let shifted = adj.offset_ms != 0;
            let width = t.px(OFFSET_WIDTH) + if shifted { reset.x } else { 0.0 };
            setting_row(ui, t, &setting, width, |ui| {
                let place = ui.max_rect();
                if shifted {
                    let place = Align2::LEFT_CENTER.align_size_within_rect(reset, place);
                    let id = ui.scope_id().with("reset");
                    let reset = text_button(ui, t, place, id, "Reset", false, true);
                    if reset
                        .on_hover_text("Back to the file's own timing")
                        .clicked()
                    {
                        next.offset_ms = 0;
                    }
                }
                let color = if synced { t.heading } else { t.disabled_text() };
                let (text, font) = (fmt_offset(adj.offset_ms), control_font(t));
                let at = place.right_center();
                ui.painter()
                    .text(at, Align2::RIGHT_CENTER, text, font, color);
            });
            beside_icons(ui, t, |ui| {
                let size = Vec2::new(ui.available_width(), t.px(CONTROL_HEIGHT));
                let (line, _) = ui.allocate_exact_size(size, Sense::hover());
                let step = (line.width() + t.px(GAP_S)) / OFFSET_STEPS.len() as f32;
                for (i, (ms, label)) in OFFSET_STEPS.into_iter().enumerate() {
                    let left = line.left() + i as f32 * step;
                    let place = line.with_min_x(left).with_max_x(left + step - t.px(GAP_S));
                    let id = ui.scope_id().with(label);
                    if small_button(ui, t, place, id, label, synced).clicked() {
                        next.offset_ms = nudged(adj.offset_ms, ms);
                    }
                }
            });
            ui.add_space(t.px(GAP_M));

            let blocker = stretch_blocker(info, self.song().duration);
            let setting = Setting::full(
                Icon::Stretch,
                "Stretch to song length",
                "For a sped-up or slowed version of the song",
            );
            let mut row = switch_row(ui, t, &setting.blocked(blocker), adj.stretch);
            if blocker.is_none() {
                let tip = "Scales line times by the song's length over the lyrics' [length:] tag";
                row = row.on_hover_text(tip);
            }
            if row.clicked() {
                next.stretch = !adj.stretch;
            }
        });
        beside_icons(ui, t, |ui| {
            ui.spacing_mut().item_spacing.y = t.px(GAP_S);
            ui.add_space(t.px(GAP_S));
            let mut note = |text| {
                let text = muted(t, text, small_font(t));
                ui.add(Label::new(text).selectable(false).wrap());
            };
            note("Changes show at once and are kept for this song.");
            if !live.place.lyrics_visible {
                note("Lyrics are hidden on the display. Turn them on under Display.");
            }
        });
        if next != adj {
            match live.place.provider.set_adjustments(self.key(), next) {
                Ok(()) => self.error = None,
                Err(e) => self.error = Some(format!("Couldn't save the timing: {e}")),
            }
        }
    }
}

fn timing_setting() -> Setting<'static> {
    Setting::full(Icon::Timer, "Timing", "Minus is earlier, plus is later")
}

/// The buttons beside the two large ones of the sync view.
const SIDE_BUTTONS: [&str; 2] = ["Gap", "Clear"];

fn side_size(ui: &Ui, t: &PanelTheme, text: &str) -> Vec2 {
    text_button_size(ui.painter(), t, text, true)
}

/// From the left edge of a button that is a word to the word.
fn gap(t: &PanelTheme) -> Vec2 {
    Vec2::new(t.px(GAP_S), 0.0)
}

/// Whether the mouse goes down on `button` in this frame. What is timed by it counts from there, as
/// with a key, and not from when the mouse is let go.
fn tapped(ui: &Ui, button: &Response) -> bool {
    button.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed())
}

/// There is a line before the next one to go back to.
fn can_step_back(session: &SyncSession) -> bool {
    let from = session.next.unwrap_or(session.doc.lines.len());
    session.doc.prev_before(from).is_some()
}

/// Height of a list of `count` lines in the area for lyrics.
fn lines_height(t: &PanelTheme, count: usize) -> f32 {
    t.px(count as f32 * LINE_HEIGHT + 2.0 * TEXT_PAD)
}

/// The place of line `i` in the list over `whole`.
fn line_place(t: &PanelTheme, whole: Rect, i: usize) -> Rect {
    let top = whole.top() + t.px(TEXT_PAD + i as f32 * LINE_HEIGHT);
    whole.with_min_y(top).with_max_y(top + t.px(LINE_HEIGHT))
}

/// Where the times and the words of the lines over `place` begin.
fn line_edges(t: &PanelTheme, place: Rect) -> [f32; 2] {
    let left = place.left() + t.px(WELL_REACH);
    [left, left + t.px(WORDS_X)]
}

/// Paints the words of a line from `left` to `right`, or dots for one without any. The line that is
/// `sung` is bold.
fn paint_words(
    painter: &Painter,
    t: &PanelTheme,
    text: &str,
    [left, right]: [f32; 2],
    middle: f32,
    sung: bool,
    color: Color32,
) {
    let (text, color) = match text.trim() {
        "" if sung => ("• • •", color),
        "" => ("• • •", t.muted),
        text => (text, color),
    };
    let across = egui::Rangef::new(left, right);
    one_line(painter, text, line_font(t, sung), color, across, middle);
}

/// The lines of the lyrics that the display has, over `well`, with the one that is sung in the
/// middle where there are enough around it.
fn running_lines(
    ui: &Ui,
    t: &PanelTheme,
    state: &LyricsState,
    elapsed: Option<Duration>,
    well: Rect,
) {
    let painter = ui.painter();
    let say = |text: &str| {
        let (at, font) = (well.center(), body_font(t));
        painter.text(at, Align2::CENTER_CENTER, text, font, t.muted);
    };
    let found = match state {
        LyricsState::Found(found) => Some(found.as_ref()),
        _ => None,
    };
    let Some((lyrics, lines)) = found.and_then(|lyrics| match lyrics {
        Lyrics::Synced(lines) if !lines.is_empty() => Some((lyrics, lines)),
        _ => None,
    }) else {
        return say("No synced lyrics to time");
    };
    let Some(elapsed) = elapsed else {
        return say("The song isn't playing");
    };
    let current = lyrics.current_line(elapsed);
    let height = lines_height(t, lines.len());
    let whole = Rect::from_min_size(well.min, Vec2::new(well.width(), height));
    let middle = current.map_or(well.top(), |i| line_place(t, whole, i).center().y);
    let to = (middle - well.center().y).clamp(0.0, (height - well.height()).max(0.0));
    let id = ui.scope_id().with("offset");
    let offset = ui.ctx().animate_value_with_time(id, to, NEXT_LINE);
    let fade = Fade::new(t, well, offset, height);
    let whole = whole.translate(Vec2::new(0.0, -offset));
    for (i, LyricLine { time, text }) in lines.iter().enumerate() {
        let place = line_place(t, whole, i);
        if !well.intersects(place) {
            continue;
        }
        let mut painter = painter.clone();
        painter.multiply_opacity(fade.at(place.center().y));
        let sung = current == Some(i);
        let (ink, color) = if sung {
            (t.accent, t.heading)
        } else {
            (t.muted, t.body)
        };
        let [times, words] = line_edges(t, place);
        let middle = place.center().y;
        let (at, font) = (Pos2::new(times, middle), small_font(t));
        painter.text(at, Align2::LEFT_CENTER, fmt_position(*time), font, ink);
        let ends = [words, place.right() - t.px(WELL_REACH)];
        paint_words(&painter, t, text, ends, middle, sung, color);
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

/// One line of the sync list over `place`: its time, which seeks there; its words, which select it
/// as the next line to stamp; and, on the hovered and the next line, buttons that move its time and
/// set it. `live` is whether the song is the player's, which seeking and stamping need.
fn sync_row(
    ui: &Ui,
    t: &PanelTheme,
    row: &SyncRow<'_>,
    place: Rect,
    live: bool,
) -> Option<RowAction> {
    let rect = place.shrink2(Vec2::new(t.px(GAP_S), 0.0));
    let id = Id::unique(("lyrics-sync-row", row.index));
    let response = hit_at(ui, rect, id, true);
    let hovered = ui.rect_contains_pointer(rect);
    let lit = |id: Id, on| ui.ctx().animate_bool_with_time(id.with("lit"), on, EASE);
    let light = lit(id, hovered);
    let mut action = response.clicked().then_some(RowAction::Select);
    let painter = ui.painter();
    let fill = if row.next {
        t.lit(t.selected, light)
    } else {
        t.lit_step(light).gamma_multiply(light)
    };
    painter.rect_filled(rect, t.px(CONTROL_RADIUS), fill);
    if !row.next {
        response.on_hover_text("Stamp this line next");
    }

    // Time: seeks to just before the line.
    let [times, words] = line_edges(t, place);
    let middle = place.center().y;
    let text = row.time.map_or_else(|| NO_TIME.to_owned(), fmt_position);
    let ink = if row.early {
        t.warning
    } else if row.active {
        t.accent
    } else {
        t.quiet(row.next)
    };
    let seeks = live && row.time.is_some();
    let area = rect.with_max_x(words - t.px(GAP_M));
    let id = Id::unique(("lyrics-sync-time", row.index));
    let mut time = hit_at(ui, area, id, seeks);
    if seeks {
        time = time.on_hover_text("Play from 1 s before this line");
        if time.clicked() {
            action = Some(RowAction::Seek);
        }
    }
    let ink = ink.lerp_to_gamma(t.heading, lit(id, seeks && time.hovered()));
    if row.early {
        time.on_hover_text("Earlier than the line before");
    }
    let at = Pos2::new(times, middle);
    painter.text(at, Align2::LEFT_CENTER, text, small_font(t), ink);

    // Buttons from the right: the time of now, later, earlier.
    let mut right = rect.right();
    if hovered || row.next {
        let timed = row.time.is_some();
        let side = Vec2::splat(t.px(CONTROL_HEIGHT));
        for (icon, tip, shows, does) in [
            (
                Icon::Timer,
                "Set to the playback position",
                live,
                RowAction::StampNow,
            ),
            (
                Icon::Plus,
                "0.1 s later",
                timed,
                RowAction::Nudge(LINE_NUDGE_MS),
            ),
            (
                Icon::Minus,
                "0.1 s earlier",
                timed,
                RowAction::Nudge(-LINE_NUDGE_MS),
            ),
        ] {
            if !shows {
                continue;
            }
            let place = Align2::RIGHT_CENTER.anchor_size(Pos2::new(right, middle), side);
            right = place.left();
            let id = Id::unique(("lyrics-sync-button", row.index, icon));
            let button = icon_button(ui, t, place, id, icon, false, true);
            if button.on_hover_text(tip).clicked() {
                action = Some(does);
            }
        }
    }

    let color = if row.active {
        t.accent
    } else if row.time.is_some() || row.next {
        t.heading
    } else {
        t.body
    };
    let ends = [words, right.min(place.right() - t.px(WELL_REACH))];
    paint_words(painter, t, row.text, ends, middle, row.active, color);
    action
}

/// Keys of the sync view: their caps, what they do in a word, and in full.
type Hint = (&'static [&'static str], &'static str, &'static str);

const HINTS: [Hint; 7] = [
    (&["Space"], "Stamp", "Stamp the marked line"),
    (&["Bksp"], "Back", "Go back a line"),
    (&["J", "K", "↓", "↑"], "Line", "Mark another line"),
    (&["G"], "Gap", "Add an instrumental break"),
    (&["←", "→"], "3 s", "Go 3 seconds back or on"),
    (&["P"], "Pause", "Play or pause"),
    (&["Esc"], "Cancel", "Back to the editor"),
];

/// Paints the caps of `keys` from `at` on and returns where they end.
fn paint_caps(painter: &Painter, t: &PanelTheme, keys: &[&str], mut at: Pos2) -> f32 {
    for key in keys {
        at.x += paint_key_cap(painter, t, key, at) + t.px(HINT_CAP_GAP);
    }
    at.x - t.px(HINT_CAP_GAP)
}

/// The keys one below the other at the foot of `place`, or side by side where it is too low.
fn list_hints(ui: &Ui, t: &PanelTheme, place: Rect) {
    let row = t.px(HINT_HEIGHT);
    let height = row * HINTS.len() as f32;
    if height > place.height() {
        let top = place.bottom() - flow_hints(ui, t, place, false);
        flow_hints(ui, t, place.with_min_y(top), true);
        return;
    }
    let painter = ui.painter();
    // The last cap ends where the column does.
    let mut middle = place.bottom() - height + row / 2.0;
    for (keys, _, does) in HINTS {
        paint_caps(painter, t, keys, Pos2::new(place.left(), middle));
        let across = egui::Rangef::new(place.left() + t.px(HINT_CAPS), place.right());
        one_line(painter, does, small_font(t), t.body, across, middle);
        middle += row;
    }
}

/// The keys side by side from the top of `place` on, in as many lines as they need, drawn if they
/// are `shown`. Returns the height of the lines.
fn flow_hints(ui: &Ui, t: &PanelTheme, place: Rect, shown: bool) -> f32 {
    let row = t.px(HINT_HEIGHT);
    let mut painter = ui.painter().clone();
    if !shown {
        painter.set_invisible();
    }
    let mut at = Pos2::new(place.left(), place.top() + row / 2.0);
    for (keys, does, _) in HINTS {
        let caps: f32 = keys.iter().map(|key| key_cap_width(&painter, t, key)).sum();
        let caps = caps + t.px(HINT_CAP_GAP) * (keys.len() - 1) as f32;
        let text = painter.layout_no_wrap(does.to_owned(), small_font(t), t.body);
        let width = caps + t.px(HINT_TEXT_GAP) + text.size().x;
        if at.x > place.left() && at.x + width > place.right() {
            at = Pos2::new(place.left(), at.y + row);
        }
        let end = paint_caps(&painter, t, keys, at) + t.px(HINT_TEXT_GAP);
        painter.galley(Pos2::new(end, at.y - text.size().y / 2.0), text, t.body);
        at.x += width + t.px(GAP_L);
    }
    at.y + row / 2.0 - place.top()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use egui::Modifiers;
    use encore::lyrics::{Adjustments, Origin};

    use super::*;

    #[test]
    fn sync_view_keys() {
        let keys = [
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
            (Key::ArrowLeft, SyncKey::SeekBack),
            (Key::ArrowRight, SyncKey::SeekForward),
        ];
        // And no others.
        for &key in Key::ALL {
            let does = keys.iter().find(|(own, _)| *own == key);
            assert_eq!(sync_key(key), does.map(|(_, does)| *does), "{key:?}");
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
