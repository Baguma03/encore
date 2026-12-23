//! Notes about the song beside the handwritten lyrics, printed small in Crimson Pro: an
//! annotation level with the line it explains, or the About text. What shows depends only on the
//! playback position, like the writing.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use egui::epaint::TextShape;
use egui::text::{LayoutJob, TextFormat};
use egui::{CursorIcon, FontFamily, FontId, Galley, Id, Painter, Pos2, Rect, Sense, Vec2};
use encore::genius::schedule::{self, Entry, Kind};
use encore::genius::Paragraph;
use encore::lyrics::LyricsState;

use super::fonts::{semibold, BOOK, BOOK_ITALIC};
use super::handwritten::{baseline, hash_lyrics, keep_writing, kept, ramp, INK};
use super::{display_light, View};

/// Size of the text, relative to the window's shorter side.
const TEXT_SIZE: f32 = 0.034;
/// The rest is relative to the size of the text: the lyric line that heads an annotation, the
/// credit, the distance between lines, the space under the heading and above the credit, and the
/// indent of later paragraphs. The lyric line's rows are apart by its own size.
const LEMMA_SIZE: f32 = 1.15;
const CREDIT_SIZE: f32 = 2.0 / 3.0;
const LEADING: f32 = 1.39;
const HEADING_GAP: f32 = 0.36;
const CREDIT_GAP: f32 = 0.5;
const INDENT: f32 = 1.4;
/// Sizes to try for a text that is too tall, relative to the usual one. An annotation is set at
/// one of the first [`NOTE_SCALES`] as long as it has a sentence to leave out.
const SCALES: [f32; 7] = [1.0, 0.95, 0.9, 0.855, 0.81, 0.765, 0.72];
const NOTE_SCALES: usize = 3;
/// Least height for notes, relative to the window's shorter side.
const MIN_HEIGHT: f32 = 0.2;

/// Opacity of an annotation's lyric line, the About text's heading, the text and the credit.
const LEMMA_INK: f32 = 1.0;
const HEADING_INK: f32 = 0.72;
pub(super) const TEXT_INK: f32 = 0.92;
const CREDIT_INK: f32 = 0.55;

/// Room beside the credit that belongs to it for the pointer, relative to the size of the text,
/// and the least size of that area in points.
const CREDIT_PAD: f32 = 0.25;
const CREDIT_AREA: Vec2 = Vec2::new(60.0, 32.0);

/// Seconds for a note to appear and to go.
pub(super) const FADE_IN: f64 = 0.6;
const FADE_OUT: f64 = 0.35;

/// Paints the note for the playback position in `area` at opacity `alpha`. `level` is the
/// baseline of the line being sung, where an annotation starts. `unit` is the window's shorter
/// side. Returns the address of the song's page when the credit was clicked, which a capture has
/// no area for.
pub fn paint<'a>(
    ui: &egui::Ui,
    area: Rect,
    level: Option<f32>,
    unit: f32,
    view: &View<'a>,
    alpha: f32,
) -> Option<&'a str> {
    let painter = &ui.painter_at(ui.max_rect());
    let (page, song) = (view.notes?, view.player.current.as_ref()?);
    if area.height() < unit * MIN_HEIGHT {
        return None;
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
    let (number, entry) = entries.iter().enumerate().find(on_show)?;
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
    let fitted = fitted.as_ref().as_ref()?;
    let note = Printed::new(
        painter,
        &entry.kind,
        &fitted.text,
        fitted.size,
        area.width(),
    );
    let pos = Pos2::new(area.left(), fitted.top);
    let alpha = alpha * shown;
    let can_click = alpha > 0.0 && !view.capture;
    let credit = page.url.as_deref().filter(|_| can_click).map(|url| {
        // A press on the credit of one page is no click on that of the next. It takes no
        // keyboard focus, as the keys belong to the display.
        let id = Id::unique("handwritten-credit").with(page.id);
        let response = ui
            .interact(note.credit_area(pos, fitted.size), id, Sense::CLICK)
            .on_hover_cursor(CursorIcon::PointingHand);
        (url, response)
    });
    let lit = credit.as_ref().is_some_and(|(_, r)| r.hovered());
    note.paint(painter, pos, alpha, lit);
    credit.filter(|(_, r)| r.clicked()).map(|(url, _)| url)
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
    /// moves up when there is no room below. It then shrinks a little, and leaves out sentences
    /// from the end before it shrinks further. The About text starts at the top and shrinks all
    /// the way first, because its next part goes on after the last sentence. None when it
    /// doesn't fit either way.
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
                let (large, small) = SCALES.split_at(NOTE_SCALES);
                let readable = (1..=count)
                    .rev()
                    .flat_map(|n| large.iter().map(move |&s| (n, s)));
                readable.chain(small.iter().map(|&s| (1, s))).collect()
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
        let (heading, heading_ink) = match kind {
            Kind::About => (
                line("About this song", format(BOOK_ITALIC, size)),
                HEADING_INK,
            ),
            Kind::Note { lemma } => {
                let lemma_size = size * LEMMA_SIZE;
                let format = TextFormat {
                    line_height: Some(lemma_size * LEADING),
                    coords: semibold(),
                    ..format(BOOK_ITALIC, lemma_size)
                };
                (line(lemma, format), LEMMA_INK)
            }
        };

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
                (heading, 0.0, heading_ink),
                (text, text_top, TEXT_INK),
                (credit, credit_top, CREDIT_INK),
            ],
        }
    }

    fn height(&self) -> f32 {
        let [.., (credit, top, _)] = &self.parts;
        top + credit.size().y
    }

    /// The area of the credit for the pointer when the note is at `pos`: the word with some room
    /// around it, but nothing of the text above.
    fn credit_area(&self, pos: Pos2, size: f32) -> Rect {
        let [_, (text, text_top, _), (credit, credit_top, _)] = &self.parts;
        let word = Rect::from_min_size(pos + Vec2::new(0.0, *credit_top), credit.size());
        let width = (word.width() + 2.0 * size * CREDIT_PAD).max(CREDIT_AREA.x);
        let text_bottom = pos.y + text_top + text.size().y;
        let top = word
            .top()
            .min(word.bottom() - CREDIT_AREA.y)
            .max(text_bottom);
        let bottom = word.bottom().max(top + CREDIT_AREA.y);
        let x = word.center().x;
        Rect::from_x_y_ranges(x - width / 2.0..=x + width / 2.0, top..=bottom)
    }

    /// Paints the note at `pos`, with the credit as clear as the text when it is `lit`.
    fn paint(self, painter: &Painter, pos: Pos2, alpha: f32, lit: bool) {
        let [heading, text, (credit, top, ink)] = self.parts;
        let credit = (credit, top, if lit { TEXT_INK } else { ink });
        for (galley, top, ink) in [heading, text, credit] {
            let shape = TextShape::new(Pos2::new(pos.x, pos.y + top), galley, INK);
            painter.add(shape.with_opacity_factor(ink * alpha));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    use crate::config::{LyricsAlign, LyricsFlow, LyricsWriting, TextSizes};
    use crate::player::{Origin, PlayState, PlayerState, SongInfo};
    use crate::ui::fonts::{install, resolve, DisplayFont, FontSpec};
    use crate::ui::handwritten;
    use crate::ui::up_next::UpNext;
    use egui::Vec2;
    use encore::genius::{Note, Page};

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
    fn a_tall_note_moves_up_then_shrinks_a_little_then_loses_sentences() {
        with_painter(|painter| {
            let seen = shrinking(painter, &annotation(5), 600.0);
            let place =
                |test: &dyn Fn(&Fit) -> bool| seen.iter().position(test).expect("such a height");
            let level = seen[0].2;
            let moved = place(&|s| s.2 < level);
            let smaller = place(&|s| s.1 < 1.0);
            let shorter = place(&|s| s.0 < 5);
            let small = place(&|s| s.1 < 0.899);
            assert!(0 < moved && moved < smaller && smaller < shorter && shorter < small);
            // It is at the very top before it shrinks, and as small as it gets with a sentence
            // to spare before it loses one.
            assert!(seen[smaller - 1].2 <= 301.0);
            assert!((seen[shorter - 1].1 - 0.9).abs() < 1e-4);
            assert!(seen[small - 1].0 == 1 && seen[small..].iter().all(|s| s.0 == 1));
            let last = seen[seen.len() - 1];
            assert!((last.1 - 0.72).abs() < 1e-4, "{last:?}");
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
            assert!((seen[shorter - 1].1 - 0.72).abs() < 1e-4);
            assert!(seen[shorter..].iter().all(|s| (s.1 - 0.72).abs() < 1e-4));
            assert_eq!(seen[seen.len() - 1].0, 1);
        });
    }

    #[test]
    fn texts_have_their_usual_and_smallest_size() {
        with_painter(|painter| {
            for entry in [annotation(1), entry(Kind::About, 1)] {
                let sizes: Vec<f32> = (1..=700)
                    .rev()
                    .map_while(|h| Fitted::new(painter, &entry, area(h as f32), None, SIZE))
                    .map(|fitted| fitted.size)
                    .collect();
                assert!((sizes[0] - 36.72).abs() < 0.01, "{}", sizes[0]);
                let last = sizes[sizes.len() - 1];
                assert!((last - 26.44).abs() < 0.01, "{last}");
                assert!(sizes.windows(2).all(|w| w[1] <= w[0] && w[1] > w[0] * 0.94));
                let note = Printed::new(painter, &entry.kind, &entry.text, SIZE, 729.0);
                let size = |part: usize| note.parts[part].0.job.sections[0].format.font_id.size;
                let heading = match entry.kind {
                    Kind::About => SIZE,
                    Kind::Note { .. } => SIZE * 1.15,
                };
                assert_eq!((size(0), size(1)), (heading, SIZE));
                assert!((size(2) - 24.48).abs() < 0.01, "{}", size(2));
            }
        });
    }

    #[test]
    fn a_note_shrinks_a_little_to_keep_its_sentences() {
        with_painter(|painter| {
            let entry = annotation(5);
            let height = |sentences: usize, scale: f32| {
                let text = first_sentences(&entry.text, sentences);
                Printed::new(painter, &entry.kind, &text, SIZE * scale, 729.0).height()
            };
            let fit = |height: f32| {
                let fitted = Fitted::new(painter, &entry, area(height), Some(600.0), SIZE);
                let fitted = fitted.expect("room");
                (fitted.text.concat().len(), fitted.size / SIZE)
            };
            let kept = |height: f32, sentences: usize, scale: f32| {
                let (seen, size) = fit(height);
                assert_eq!(seen, sentences, "at {height}");
                assert!((size - scale).abs() < 1e-4, "{size} at {height}");
            };
            kept(height(5, 1.0) + 1.0, 5, 1.0);
            // Room for the text at nine tenths, and at no larger size.
            assert!(height(5, 0.95) > height(5, 0.9) + 1.0);
            kept(height(5, 0.9) + 1.0, 5, 0.9);
            // With less room it leaves out a sentence, and the rest is as large as it can be.
            let room = height(5, 0.9) - 1.0;
            assert!(height(5, 0.855) < room);
            let scale = [1.0, 0.95, 0.9].into_iter().find(|&s| height(4, s) <= room);
            kept(room, 4, scale.expect("room for four sentences"));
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
    fn the_lyric_line_stands_out_from_its_annotation() {
        with_painter(|painter| {
            let parts =
                |entry: Entry| Printed::new(painter, &entry.kind, &entry.text, SIZE, 729.0).parts;
            let format = |part: &(Arc<Galley>, f32, f32)| part.0.job.sections[0].format.clone();
            let book = |family: &'static str| FontFamily::Name(family.into());

            let [lemma, text, credit] = parts(annotation(1));
            assert_eq!(lemma.0.text(), "The evening tide");
            assert_eq!((lemma.2, text.2, credit.2), (1.0, 0.92, 0.55));
            let (heading, body) = (format(&lemma), format(&text));
            assert!((heading.font_id.size / body.font_id.size - 1.15).abs() < 1e-4);
            assert_eq!(heading.font_id.family, book(BOOK_ITALIC));
            assert_eq!(heading.coords, semibold());
            assert_eq!(heading.color, INK);
            assert_eq!(body.coords, Default::default());

            // The About text's heading is no lyric line.
            let [title, about, credit] = parts(entry(Kind::About, 1));
            assert_eq!(title.0.text(), "About this song");
            assert_eq!((title.2, about.2, credit.2), (0.72, 0.92, 0.55));
            let heading = format(&title);
            assert_eq!(heading.font_id, FontId::new(SIZE, book(BOOK_ITALIC)));
            assert_eq!(heading.coords, Default::default());
            assert_eq!(heading.line_height, Some(SIZE * LEADING));
            assert_eq!(format(&about), body);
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

    /// A song paused at 0:20.
    fn player() -> PlayerState {
        let song = SongInfo {
            id: 1,
            file: "a.flac".into(),
            title: "Title".into(),
            artist: "Artist".into(),
            album: String::new(),
            duration: None,
            origin: Origin::Mpd,
        };
        PlayerState::snapshot(song, Duration::from_secs(20), PlayState::Paused)
    }

    /// A view of that song with `page` and without lyrics.
    fn view<'a>(player: &'a PlayerState, page: &'a Page) -> View<'a> {
        View {
            player,
            art: Default::default(),
            next_cover: None,
            show_clock: true,
            lyrics_enabled: true,
            lyrics: LyricsState::NotFound,
            singers: None,
            notes: Some(page),
            notes_missing: false,
            now: Default::default(),
            capture: false,
            motion: true,
            artist_bg: false,
            tint: true,
            skip_buttons: false,
            lyrics_align: LyricsAlign::Left,
            lyrics_flow: LyricsFlow::Stacked,
            lyrics_writing: LyricsWriting::Ahead,
            sizes: TextSizes::default(),
            up_next_size: 1.0,
        }
    }

    /// The heading, text and credit in a window of this size showing the layout, checked to lie
    /// beside the lyrics, below the Up next card and above the clock. The other texts come second.
    fn drawn(window: Vec2, view: &View) -> (Vec<TextShape>, Vec<TextShape>) {
        let ctx = egui::Context::default();
        crate::ui::install_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, window);
        let input = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        let mut card = Rect::NOTHING;
        let mut output = ctx.run_ui(input, |ui| {
            card = UpNext::new(ui, screen, view).rect();
            egui::CentralPanel::no_frame().show(ui, |ui| handwritten::draw(ui, view));
        });
        output.textures_delta.clear();
        let texts = output.shapes.into_iter().filter_map(|s| match s.shape {
            egui::Shape::Text(text) => Some(text),
            _ => None,
        });
        let book = [BOOK, BOOK_ITALIC].map(|name| FontFamily::Name(name.into()));
        let printed =
            |text: &TextShape| book.contains(&text.galley.job.sections[0].format.font_id.family);
        let (note, others): (Vec<_>, Vec<_>) = texts.partition(printed);
        let clock = others.iter().find(|t| t.galley.text().contains(':'));
        let clock = clock.expect("clock").visual_bounding_rect();
        assert_eq!(note.len(), 3, "{window}");
        for part in &note {
            let place = Rect::from_min_size(part.pos, part.galley.size());
            let case = format!("{window}: {place}, card {card}, clock {clock}");
            assert!(place.left() >= window.x * 0.55, "{case}");
            assert!(place.right() <= card.right() + 0.5, "{case}");
            assert!(place.top() > card.bottom(), "{case}");
            assert!(place.bottom() < clock.top(), "{case}");
        }
        (note, others)
    }

    /// `count` sentences of 39 characters in two paragraphs, which take 40 a sentence but the last.
    fn boats(count: usize) -> Vec<Paragraph> {
        let sentence = |i| format!("Part {i:02} tells of a boat and a calm bay.");
        let sentences: Vec<String> = (0..count).map(sentence).collect();
        assert!(sentences.iter().all(|s| s.len() == 39));
        let (first, second) = sentences.split_at(count / 2);
        vec![first.to_vec(), second.to_vec()]
    }

    #[test]
    fn long_about_texts_are_shown_whole() {
        let player = player();
        for window in [(1920.0, 1080.0), (1366.0, 768.0), (2560.0, 1080.0)] {
            // The most there is beside lyrics, and alone.
            for (characters, count) in [(560, 14), (1000, 25)] {
                let page = Page {
                    id: 1,
                    url: None,
                    about: boats(count),
                    notes: vec![],
                };
                assert_eq!(count * 40, characters);
                let (note, _) = drawn(window.into(), &view(&player, &page));
                let text = note[1].galley.text();
                for sentence in page.about.iter().flatten() {
                    assert!(text.contains(sentence), "{window:?}: {sentence} {text}");
                }
            }
        }
    }

    #[test]
    fn short_and_long_lyric_lines_are_level_and_wrap() {
        let player = player();
        let lyrics = encore::lyrics::lrc::parse_lrc("[00:10.00]Harbour bells are ringing\n");
        let long = "Harbour bells are ringing for the ferry that never comes";
        for window in [
            (1920.0, 1080.0),
            (1366.0, 768.0),
            (1440.0, 1080.0),
            (2560.0, 1080.0),
            (2560.0, 1440.0),
        ] {
            for (lemma, rows) in [("Harbour bells", 1), (long, 2)] {
                let page = Page {
                    id: 1,
                    url: None,
                    about: vec![],
                    notes: vec![Note {
                        line: 0,
                        lemma: lemma.into(),
                        text: boats(2),
                        verified: false,
                        votes: 0,
                    }],
                };
                let mut view = view(&player, &page);
                view.lyrics = LyricsState::Found(Arc::new(lyrics.clone()));
                let (note, others) = drawn(window.into(), &view);
                let case = format!("{window:?} {lemma}");
                let [heading, text, credit] = &note[..] else {
                    panic!("{case}");
                };
                assert_eq!(heading.galley.text(), lemma);
                assert_eq!(heading.galley.rows.len(), rows, "{case}");
                let bottom = |part: &TextShape| part.pos.y + part.galley.size().y;
                assert!(bottom(heading) < text.pos.y, "{case}");
                assert!(bottom(text) < credit.pos.y, "{case}");
                for sentence in page.notes[0].text.iter().flatten() {
                    assert!(text.galley.text().contains(sentence), "{case}");
                }
                let sung = others
                    .iter()
                    .find(|t| t.galley.text().starts_with("Harbour"));
                let line = |text: &TextShape| text.pos.y + baseline(&text.galley);
                let (sung, heading) = (line(sung.expect("line being sung")), line(heading));
                assert!((sung - heading).abs() <= 1.0, "{case}: {sung} {heading}");
            }
        }
    }

    #[test]
    fn long_texts_keep_clear_of_an_enlarged_card() {
        let player = player();
        let lyrics = encore::lyrics::lrc::parse_lrc("[00:10.00]Harbour bells are ringing\n");
        let explained = Page {
            id: 1,
            url: None,
            about: vec![],
            notes: vec![Note {
                line: 0,
                lemma: "Harbour bells".into(),
                text: boats(8),
                verified: false,
                votes: 0,
            }],
        };
        let about = Page {
            id: 2,
            url: None,
            about: boats(25),
            notes: vec![],
        };
        for window in [(1920.0, 1080.0), (1440.0, 1080.0)] {
            for card in [1.0, 2.0, 4.0] {
                for page in [&explained, &about] {
                    let mut view = view(&player, page);
                    view.up_next_size = card;
                    if !page.notes.is_empty() {
                        view.lyrics = LyricsState::Found(Arc::new(lyrics.clone()));
                    }
                    drawn(window.into(), &view);
                }
            }
        }
    }

    #[test]
    fn a_new_display_font_lays_the_note_out_anew() {
        // Crimson Pro has no arrows, so these come from the fonts behind it.
        let page = Page {
            id: 1,
            url: None,
            about: vec![vec!["→ → → → → → → → → →.".into(); 22]],
            notes: vec![],
        };
        let player = player();
        let view = view(&player, &page);
        let sizes = |ctx: &egui::Context| -> Vec<(f32, usize)> {
            let mut output = ctx.run_ui(Default::default(), |ui| {
                let area = area(290.0);
                paint(ui, area, None, UNIT, &view, 1.0);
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
