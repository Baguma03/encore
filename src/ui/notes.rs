//! Notes about the song beside the handwritten lyrics, printed small in Crimson Pro: an
//! annotation level with the line it explains, or the About text. What shows depends only on the
//! playback position, like the writing.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use egui::epaint::TextShape;
use egui::text::{LayoutJob, TextFormat};
use egui::{FontFamily, FontId, Galley, Painter, Pos2, Rect};
use encore::genius::schedule::{self, Entry, Kind};
use encore::genius::Paragraph;
use encore::lyrics::LyricsState;

use super::fonts::{BOOK, BOOK_ITALIC};
use super::handwritten::{baseline, hash_lyrics, keep_writing, kept, ramp, INK};
use super::{display_light, View};

/// Size of the text, relative to the window's shorter side.
const TEXT_SIZE: f32 = 0.0306;
/// The rest is relative to the size of the text: the credit, the distance between lines, the
/// space under the heading and above the credit, and the indent of later paragraphs.
const CREDIT_SIZE: f32 = 0.0204 / TEXT_SIZE;
const LEADING: f32 = 1.39;
const HEADING_GAP: f32 = 0.36;
const CREDIT_GAP: f32 = 0.5;
const INDENT: f32 = 1.4;
/// Sizes to try for a text that is too tall, relative to the usual one.
const SCALES: [f32; 5] = [1.0, 0.95, 0.9, 0.85, 0.8];
/// Least height for notes, relative to the window's shorter side.
const MIN_HEIGHT: f32 = 0.2;

/// Opacity of the heading, the text and the credit.
const HEADING_INK: f32 = 0.72;
pub(super) const TEXT_INK: f32 = 0.92;
const CREDIT_INK: f32 = 0.55;

/// Seconds for a note to appear and to go.
pub(super) const FADE_IN: f64 = 0.6;
const FADE_OUT: f64 = 0.35;

/// Paints the note for the playback position in `area` at opacity `alpha`. `level` is the
/// baseline of the line being sung, where an annotation starts. `unit` is the window's shorter
/// side.
pub fn paint(
    painter: &Painter,
    area: Rect,
    level: Option<f32>,
    unit: f32,
    view: &View,
    alpha: f32,
) {
    let (Some(page), Some(song)) = (view.notes, view.player.current.as_ref()) else {
        return;
    };
    if area.height() < unit * MIN_HEIGHT {
        return;
    }
    let lyrics = match &view.lyrics {
        LyricsState::Found(lyrics) if view.lyrics_enabled => Some(lyrics.as_ref()),
        _ => None,
    };
    let mut hasher = DefaultHasher::new();
    (page.id, song.duration, lyrics.is_some()).hash(&mut hasher);
    if let Some(lyrics) = lyrics {
        hash_lyrics(lyrics, &mut hasher);
    }
    let entries = kept(painter, "handwritten-notes", hasher.finish(), || {
        schedule::entries(page, lyrics, song.duration.map(|d| d.as_secs_f64()))
    });

    let now = view.player.elapsed().as_secs_f64();
    let on_show = |(_, entry): &(usize, &Entry)| (entry.from..entry.until).contains(&now);
    let Some((number, entry)) = entries.iter().enumerate().find(on_show) else {
        return;
    };
    let shown = opacity(entry, now);
    if shown < 1.0 {
        keep_writing(painter, view);
    }

    // The size of the display font's letters tells a change of it, which the text falls back to.
    let fallback = painter
        .layout_no_wrap("Ŋŋ漢".to_owned(), display_light(64.0), INK)
        .size();
    number.hash(&mut hasher);
    level.map(f32::to_bits).hash(&mut hasher);
    [
        area.left(),
        area.top(),
        area.right(),
        area.bottom(),
        unit,
        painter.pixels_per_point(),
        fallback.x,
        fallback.y,
    ]
    .map(f32::to_bits)
    .hash(&mut hasher);
    let fitted = kept(painter, "handwritten-note", hasher.finish(), || {
        Fitted::new(painter, entry, area, level, unit * TEXT_SIZE)
    });
    if let Some(fitted) = fitted.as_ref() {
        let note = Printed::new(
            painter,
            &entry.kind,
            &fitted.text,
            fitted.size,
            area.width(),
        );
        note.paint(painter, Pos2::new(area.left(), fitted.top), alpha * shown);
    }
}

/// How far an entry has faded in at `now`, or is left of it at its end.
fn opacity(entry: &Entry, now: f64) -> f32 {
    ramp(now, entry.from, FADE_IN) * (1.0 - ramp(now, entry.until - FADE_OUT, FADE_OUT))
}

/// The first `count` sentences.
fn first_sentences(text: &[Paragraph], count: usize) -> Vec<Paragraph> {
    let mut left = count;
    let mut out = Vec::new();
    for paragraph in text {
        let taken = paragraph.len().min(left);
        if taken > 0 {
            out.push(paragraph[..taken].to_vec());
        }
        left -= taken;
    }
    out
}

/// How an entry fits its area: the sentences there is room for, their font size and the top.
#[derive(Clone, Debug, PartialEq)]
struct Fitted {
    text: Vec<Paragraph>,
    size: f32,
    top: f32,
}

impl Fitted {
    /// Fits an entry set at `size`, or smaller. An annotation has its first line at `level` and
    /// moves up when there is no room below. It then leaves out sentences from the end before
    /// it shrinks. The About text starts at the top and shrinks first, because its next part
    /// goes on after the last sentence. None when it doesn't fit either way.
    fn new(
        painter: &Painter,
        entry: &Entry,
        area: Rect,
        level: Option<f32>,
        size: f32,
    ) -> Option<Self> {
        let count = entry.text.iter().map(Vec::len).sum::<usize>();
        if count == 0 {
            return None;
        }
        let level = level.filter(|_| entry.kind != Kind::About);
        let smallest = SCALES[SCALES.len() - 1];
        let choices: Vec<(usize, f32)> = match entry.kind {
            Kind::Note { .. } => {
                let whole = (2..=count).rev().map(|n| (n, 1.0));
                whole.chain(SCALES.map(|s| (1, s))).collect()
            }
            Kind::About => {
                let whole = SCALES.map(|s| (count, s)).into_iter();
                whole
                    .chain((1..count).rev().map(|n| (n, smallest)))
                    .collect()
            }
        };
        choices.into_iter().find_map(|(count, scale)| {
            let (text, size) = (first_sentences(&entry.text, count), size * scale);
            let note = Printed::new(painter, &entry.kind, &text, size, area.width());
            let room = area.height() - note.height();
            (room >= 0.0).then(|| {
                let down = level.map_or(0.0, |y| y - baseline(&note.parts[0].0) - area.top());
                let ppp = painter.pixels_per_point();
                let top = ((area.top() + down.min(room).max(0.0)) * ppp).round() / ppp;
                Self { text, size, top }
            })
        })
    }
}

/// An entry laid out: the heading, the text and the credit, each with its distance from the top
/// and its opacity.
struct Printed {
    parts: [(Arc<Galley>, f32, f32); 3],
}

impl Printed {
    fn new(painter: &Painter, kind: &Kind, text: &[Paragraph], size: f32, width: f32) -> Self {
        let format = |family: &'static str, font_size: f32| TextFormat {
            line_height: Some(size * LEADING),
            ..TextFormat::simple(FontId::new(font_size, FontFamily::Name(family.into())), INK)
        };
        let line = |text: &str, format: TextFormat| {
            let mut job = LayoutJob::single_section(text.to_owned(), format);
            job.wrap.max_width = width;
            painter.layout_job(job)
        };
        let heading = match kind {
            Kind::About => "About this song",
            Kind::Note { lemma } => lemma,
        };
        let heading = line(heading, format(BOOK_ITALIC, size));

        let mut job = LayoutJob::default();
        job.wrap.max_width = width;
        for (i, paragraph) in text.iter().enumerate() {
            if i > 0 {
                job.append("\n", 0.0, format(BOOK, size));
            }
            let indent = if i > 0 { size * INDENT } else { 0.0 };
            job.append(&paragraph.join(" "), indent, format(BOOK, size));
        }
        let text = painter.layout_job(job);
        let credit = line("Genius", format(BOOK, size * CREDIT_SIZE));

        let text_top = heading.size().y + size * HEADING_GAP;
        let credit_top = text_top + text.size().y + size * CREDIT_GAP;
        Self {
            parts: [
                (heading, 0.0, HEADING_INK),
                (text, text_top, TEXT_INK),
                (credit, credit_top, CREDIT_INK),
            ],
        }
    }

    fn height(&self) -> f32 {
        let [.., (credit, top, _)] = &self.parts;
        top + credit.size().y
    }

    fn paint(self, painter: &Painter, pos: Pos2, alpha: f32) {
        for (galley, top, ink) in self.parts {
            let shape = TextShape::new(Pos2::new(pos.x, pos.y + top), galley, INK);
            painter.add(shape.with_opacity_factor(ink * alpha));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fonts::{install, resolve, DisplayFont, FontSpec};
    use egui::Vec2;

    const UNIT: f32 = 1080.0;
    const SIZE: f32 = UNIT * TEXT_SIZE;

    /// Runs `check` with a painter whose context has the app's fonts.
    fn with_painter(check: impl Fn(&Painter)) {
        let ctx = egui::Context::default();
        crate::ui::install_fonts(&ctx);
        let mut output = ctx.run_ui(Default::default(), |ui| check(ui.painter()));
        output.textures_delta.clear();
    }

    fn entry(kind: Kind, sentences: usize) -> Entry {
        let sentence = |i| format!("Sentence {i} is about a boat that waits for the evening tide.");
        Entry {
            from: 0.0,
            until: 10.0,
            kind,
            text: vec![(0..sentences).map(sentence).collect()],
        }
    }

    fn annotation(sentences: usize) -> Entry {
        let lemma = "The evening tide".into();
        entry(Kind::Note { lemma }, sentences)
    }

    /// An area as wide as in a window of 1920x1080, from 300 down.
    fn area(height: f32) -> Rect {
        Rect::from_min_size(Pos2::new(1066.0, 300.0), Vec2::new(729.0, height))
    }

    /// Sentences, scale and top of a fitted entry, and the height it takes.
    type Fit = (usize, f32, f32, f32);

    /// How the entry fits an area of each height from 700 down to the least that has room for it.
    fn shrinking(painter: &Painter, entry: &Entry, level: f32) -> Vec<Fit> {
        let mut seen = Vec::new();
        for height in (1..=700).rev() {
            let area = area(height as f32);
            let Some(fitted) = Fitted::new(painter, entry, area, Some(level), SIZE) else {
                break;
            };
            let note = Printed::new(painter, &entry.kind, &fitted.text, fitted.size, 729.0);
            assert!(fitted.top >= area.top() - 0.5);
            assert!(fitted.top + note.height() <= area.bottom() + 0.5);
            let count = fitted.text.iter().map(Vec::len).sum();
            seen.push((count, fitted.size / SIZE, fitted.top, note.height()));
        }
        seen
    }

    #[test]
    fn a_tall_note_moves_up_then_loses_sentences_then_shrinks() {
        with_painter(|painter| {
            let seen = shrinking(painter, &annotation(5), 600.0);
            let place =
                |test: &dyn Fn(&Fit) -> bool| seen.iter().position(test).expect("such a height");
            let level = seen[0].2;
            let moved = place(&|s| s.2 < level);
            let shorter = place(&|s| s.0 < 5);
            let smaller = place(&|s| s.1 < 1.0);
            assert!(0 < moved && moved < shorter && shorter < smaller);
            // It is at the very top before it loses anything, and has one sentence left before
            // it shrinks.
            assert!(seen[shorter - 1].2 <= 301.0 && seen[smaller - 1].0 == 1);
            assert!(seen[smaller..].iter().all(|s| s.0 == 1));
            let last = seen[seen.len() - 1];
            assert!((last.1 - 0.8).abs() < 1e-4, "{last:?}");
            // Smaller areas are left empty.
            assert!(last.3 > 80.0 && seen.len() < 620, "{last:?}");
        });
    }

    #[test]
    fn a_tall_about_text_shrinks_before_it_loses_sentences() {
        with_painter(|painter| {
            let seen = shrinking(painter, &entry(Kind::About, 5), 600.0);
            assert!(seen.iter().all(|s| s.2 == 300.0), "it starts at the top");
            let shorter = seen.iter().position(|s| s.0 < 5).expect("fewer");
            assert!((seen[shorter - 1].1 - 0.8).abs() < 1e-4);
            assert!(seen[shorter..].iter().all(|s| (s.1 - 0.8).abs() < 1e-4));
            assert_eq!(seen[seen.len() - 1].0, 1);
        });
    }

    #[test]
    fn a_note_has_its_heading_on_the_level() {
        with_painter(|painter| {
            let at = |level: Option<f32>| {
                let fitted = Fitted::new(painter, &annotation(1), area(660.0), level, SIZE);
                let fitted = fitted.expect("room");
                let lemma = Printed::new(painter, &annotation(1).kind, &[], SIZE, 729.0);
                fitted.top + baseline(&lemma.parts[0].0)
            };
            let top = at(None);
            assert_eq!(at(Some(573.0)), 573.0);
            // A level above the area leaves the note at its top.
            assert_eq!(at(Some(200.0)), top);
            assert!(top > 300.0 && top < 300.0 + SIZE * LEADING);
        });
    }

    #[test]
    fn later_paragraphs_are_indented() {
        with_painter(|painter| {
            let long = "A boat that waits for the evening tide by the old pier.".to_owned();
            let text = vec![vec![long.clone(), long.clone()], vec![long.clone(), long]];
            let note = Printed::new(painter, &Kind::About, &text, SIZE, 729.0);
            let rows = &note.parts[1].0.rows;
            let starts: Vec<f32> = rows.iter().map(|r| r.glyphs[0].pos.x).collect();
            let opens: Vec<bool> = (0..rows.len())
                .map(|i| i > 0 && rows[i - 1].ends_with_newline)
                .collect();
            assert_eq!(opens.iter().filter(|o| **o).count(), 1);
            for (start, opens) in starts.iter().zip(&opens) {
                let indent = if *opens { SIZE * INDENT } else { 0.0 };
                assert!((start - indent).abs() <= 1.0, "{starts:?} {opens:?}");
            }
            assert!(note.parts.iter().all(|(g, ..)| g.size().x <= 729.0));
        });
    }

    #[test]
    fn a_new_display_font_lays_the_note_out_anew() {
        use crate::config::TextSizes;
        use encore::genius::Page;

        // Crimson Pro has no arrows, so these come from the fonts behind it.
        let page = Page {
            id: 1,
            about: vec![vec!["→ → → → → → → → → →.".into(); 22]],
            notes: vec![],
        };
        let song = crate::player::SongInfo {
            id: 1,
            file: "a.flac".into(),
            title: "Title".into(),
            artist: "Artist".into(),
            album: String::new(),
            duration: None,
            origin: crate::player::Origin::Mpd,
        };
        let player = crate::player::PlayerState::snapshot(
            song,
            std::time::Duration::from_secs(20),
            crate::player::PlayState::Paused,
        );
        let view = View {
            player: &player,
            art: Default::default(),
            next_cover: None,
            show_clock: true,
            lyrics_enabled: true,
            lyrics: LyricsState::NotFound,
            singers: None,
            notes: Some(&page),
            now: Default::default(),
            capture: false,
            motion: true,
            artist_bg: false,
            tint: true,
            skip_buttons: false,
            lyrics_align: crate::config::LyricsAlign::Left,
            lyrics_flow: crate::config::LyricsFlow::Stacked,
            lyrics_writing: crate::config::LyricsWriting::Ahead,
            sizes: TextSizes::default(),
            up_next_size: 1.0,
        };
        let sizes = |ctx: &egui::Context| -> Vec<(f32, usize)> {
            let mut output = ctx.run_ui(Default::default(), |ui| {
                let area = area(290.0);
                paint(ui.painter(), area, None, UNIT, &view, 1.0);
            });
            output.textures_delta.clear();
            let text = |shape: &egui::epaint::ClippedShape| match &shape.shape {
                egui::Shape::Text(text) => {
                    let job = &text.galley.job;
                    Some((job.sections[0].format.font_id.size, job.text.len()))
                }
                _ => None,
            };
            output.shapes.iter().filter_map(text).collect()
        };
        let lexend = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/font/LexendDeca-Regular.ttf"
        );
        let other = resolve(&FontSpec::parse(lexend, None)).expect("font file");
        let ctx = egui::Context::default();
        install(&ctx, &DisplayFont::bundled(), None);
        let before = sizes(&ctx);
        install(&ctx, &other, None);
        let after = sizes(&ctx);
        let fresh = egui::Context::default();
        install(&fresh, &other, None);
        assert_eq!(after, sizes(&fresh));
        assert_eq!(after.len(), 3);
        assert_ne!(before, after);
    }
}
