//! What an export draws on each frame.

use std::sync::Arc;

use egui::ColorImage;
use encore::genius::Page;

use super::{ExportRequest, FrameInputs};
use crate::art::{self, ArtImages, ArtTextures, Thumb};
use crate::config::{Config, LyricsAlign, LyricsFlow, LyricsWriting};
use crate::layout::Layout;
use crate::player::{PlayState, PlayerState, SongInfo};
use crate::ui::fonts::TextLook;
use crate::ui::{ArtView, View};

/// Draws export frames. Lives on the export thread.
pub trait Scene: Send {
    /// Called with a fresh egui context before the first frame of each format;
    /// textures used by `draw` must be uploaded into this context.
    fn prepare(&mut self, ctx: &egui::Context);

    /// Draws one frame filling `ui.max_rect()`.
    fn draw(&mut self, ui: &mut egui::Ui, frame: &FrameInputs<'_>);
}

/// The scene used by [`super::spawn`]: the request's layout as a non-interactive
/// capture.
pub fn default_scene(cfg: &Config, req: &ExportRequest) -> Box<dyn Scene> {
    Box::new(LayoutScene::new(cfg.clone(), req))
}

/// A [`Layout`] with the request's text look, without clock, hover effects or
/// interaction. Art is loaded on
/// the export thread on first use and uploaded into each format's context.
pub struct LayoutScene {
    cfg: Config,
    song: SongInfo,
    next: Option<SongInfo>,
    layout: Layout,
    motion: bool,
    artist_bg: bool,
    tint: bool,
    skip_buttons: bool,
    lyrics_align: LyricsAlign,
    lyrics_flow: LyricsFlow,
    lyrics_writing: LyricsWriting,
    text: TextLook,
    notes: Option<Arc<Page>>,
    images: Option<ArtImages>,
    art: Option<ArtTextures>,
    next_image: Option<ColorImage>,
    next_cover: Option<Thumb>,
}

impl LayoutScene {
    /// The scene for the song, layout and look of `req`.
    pub fn new(cfg: Config, req: &ExportRequest) -> Self {
        Self {
            cfg,
            song: req.song.clone(),
            next: req.next.clone(),
            layout: req.layout,
            motion: req.motion,
            artist_bg: req.artist_bg,
            tint: req.tint,
            skip_buttons: req.skip_buttons,
            lyrics_align: req.lyrics_align,
            lyrics_flow: req.lyrics_flow,
            lyrics_writing: req.lyrics_writing,
            text: req.text.clone(),
            notes: req.notes.clone(),
            images: None,
            art: None,
            next_image: None,
            next_cover: None,
        }
    }
}

impl Scene for LayoutScene {
    fn prepare(&mut self, ctx: &egui::Context) {
        // The text is set in the fonts the request was made with, as on screen.
        self.text.install(ctx);
        let images = self
            .images
            .get_or_insert_with(|| art::load_art_images(&self.cfg, &self.song));
        self.art = Some(art::upload(ctx, &self.song.file, images.clone()));
        if let Some(next) = &self.next {
            let image = self
                .next_image
                .get_or_insert_with(|| art::load_thumb_image(&self.cfg, next));
            self.next_cover = Some(art::upload_thumb(ctx, &next.file, image.clone()));
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui, frame: &FrameInputs<'_>) {
        let mut player =
            PlayerState::snapshot(frame.song.clone(), frame.elapsed, PlayState::Playing);
        player.next = self.next.clone();
        let view = View {
            player: &player,
            art: ArtView {
                current: self.art.as_ref(),
                previous: None,
                fade: 1.0,
                // The export's background is the artist image whenever it has one, so its colours
                // follow the same rule as the live display.
                artist_colours: self.artist_bg,
                switch: None,
            },
            next_cover: self.next_cover.as_ref(),
            show_clock: false,
            lyrics_enabled: true,
            lyrics: frame.lyrics.clone(),
            singers: frame.singers,
            notes: self.notes.as_deref(),
            notes_missing: false,
            now: chrono::Local::now(),
            capture: true,
            motion: self.motion,
            artist_bg: self.artist_bg,
            tint: self.tint,
            skip_buttons: self.skip_buttons,
            lyrics_align: self.lyrics_align,
            lyrics_flow: self.lyrics_flow,
            lyrics_writing: self.lyrics_writing,
            sizes: self.text.sizes,
            up_next_size: self.text.up_next_size,
        };
        (self.layout.draw)(ui, &view);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use egui::epaint::{ClippedShape, TextShape};
    use egui::{FontFamily, Pos2, RawInput, Rect, Shape, Vec2};
    use encore::genius::Note;
    use encore::lyrics::{lrc::parse_lrc, LyricsState, Singers};

    use super::*;
    use crate::config::TextSizes;
    use crate::export::{frame_time, pre_roll_frames, Aspect, Quality};
    use crate::player::Origin;
    use crate::ui::fonts::{DisplayFont, BOOK, BOOK_ITALIC, UP_NEXT_BOLD};

    fn song(file: &str, title: &str) -> SongInfo {
        SongInfo {
            id: 1,
            file: file.into(),
            artist: format!("{title} artist"),
            title: title.into(),
            album: "Album".into(),
            duration: Some(Duration::from_secs(100)),
            origin: Origin::Mpd,
        }
    }

    fn request(text: TextLook) -> ExportRequest {
        let lyrics = parse_lrc("[01:30.00]The active line\n");
        ExportRequest {
            song: song("x.flac", "Current"),
            next: Some(song("y.flac", "Next")),
            lyrics: LyricsState::Found(Arc::new(lyrics)),
            singers: None,
            notes: None,
            start: Duration::ZERO,
            end: Duration::from_secs(10),
            formats: vec![Aspect::Square],
            with_audio: false,
            fps: 30,
            layout: Layout::from_id("encore-classic").expect("encore-classic"),
            motion: false,
            artist_bg: false,
            tint: false,
            skip_buttons: true,
            lyrics_align: LyricsAlign::Right,
            lyrics_flow: LyricsFlow::Stacked,
            lyrics_writing: LyricsWriting::Ahead,
            text,
            quality: Quality::default(),
        }
    }

    /// The fonts of the text in a frame of the clip, by the text they set, with the Up next card
    /// in place.
    fn frame_fonts(req: &ExportRequest) -> Vec<(String, egui::FontId)> {
        let mut scene = LayoutScene::new(Config::from_lookup(|_| None), req);
        let ctx = egui::Context::default();
        // What `prepare` does with the text; art stays out, which would need MPD.
        scene.text.install(&ctx);
        let frame = FrameInputs {
            elapsed: Duration::from_secs(95),
            song: &req.song,
            lyrics: &req.lyrics,
            singers: req.singers.as_deref(),
        };
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let mut fonts = Vec::new();
        for i in 0..30 {
            let input = RawInput {
                screen_rect: Some(screen),
                time: Some(f64::from(i) / 30.0),
                predicted_dt: 1.0 / 30.0,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| scene.draw(ui, &frame));
            });
            output.textures_delta.clear();
            fonts = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    Shape::Text(text) => Some(&text.galley),
                    _ => None,
                })
                .map(|galley| {
                    let font = galley.job.sections[0].format.font_id.clone();
                    (galley.text().to_owned(), font)
                })
                .collect();
        }
        fonts
    }

    fn font_of(fonts: &[(String, egui::FontId)], text: &str) -> egui::FontId {
        let found = fonts.iter().find(|(t, _)| t == text);
        found
            .unwrap_or_else(|| panic!("{text} in {fonts:?}"))
            .1
            .clone()
    }

    #[test]
    fn clips_are_signed_by_the_performers_of_the_request() {
        let mut req = request(TextLook::default());
        req.layout = Layout::from_id("handwritten").expect("handwritten");
        font_of(&frame_fonts(&req), "~ Current artist");
        let LyricsState::Found(lyrics) = &req.lyrics else {
            panic!("no lyrics");
        };
        let singers = Singers::from_pasted("[Verse: Ana]\nThe active line", lyrics);
        req.singers = Some(Arc::new(singers.expect("performers")));
        font_of(&frame_fonts(&req), "~ Ana");
    }

    const SUNG: &str = "[00:10.00]Lanterns over water\n[00:20.00]Harbour bells are ringing\n\
        [00:30.00]Paper boats go sailing\n";

    /// A request for a clip from `start` seconds on, with an About text that shows until 0:20 and
    /// an annotation after it.
    fn with_notes(start: f64) -> ExportRequest {
        let note = Note {
            line: 1,
            lemma: "Harbour bells".into(),
            text: vec![vec!["They ring for the evening ferry.".into()]],
            verified: false,
            votes: 0,
        };
        let page = Page {
            id: 1,
            url: Some("https://genius.com/Current-lyrics".into()),
            about: vec![vec!["The harbour was drawn from memory.".into()]],
            notes: vec![note],
        };
        ExportRequest {
            lyrics: LyricsState::Found(Arc::new(parse_lrc(SUNG))),
            notes: Some(Arc::new(page)),
            start: Duration::from_secs_f64(start),
            layout: Layout::from_id("handwritten").expect("handwritten"),
            ..request(TextLook::default())
        }
    }

    /// A text of the notes: what it says, its rows, font size, place and opacity.
    #[derive(Debug, PartialEq)]
    struct Printed {
        text: String,
        rows: Vec<Rect>,
        size: f32,
        pos: Pos2,
        opacity: f32,
    }

    /// The texts of the notes in a frame.
    fn notes_in(shapes: Vec<ClippedShape>) -> Vec<Printed> {
        let printed = |text: &TextShape| {
            let family = &text.galley.job.sections[0].format.font_id.family;
            [BOOK, BOOK_ITALIC]
                .map(|name| FontFamily::Name(name.into()))
                .contains(family)
        };
        let texts = shapes
            .into_iter()
            .filter_map(|clipped| match clipped.shape {
                Shape::Text(text) => Some(text),
                _ => None,
            });
        let texts = texts.filter(printed).map(|text| Printed {
            text: text.galley.text().to_owned(),
            rows: text.galley.rows.iter().map(|row| row.rect()).collect(),
            size: text.galley.job.sections[0].format.font_id.size,
            pos: text.pos,
            opacity: text.opacity_factor,
        });
        texts.collect()
    }

    fn frame(
        ctx: &egui::Context,
        size: (u32, u32),
        time: f64,
        draw: impl FnMut(&mut egui::Ui),
    ) -> Vec<ClippedShape> {
        let mut draw = draw;
        let size = Vec2::new(size.0 as f32, size.1 as f32);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(time),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            egui::CentralPanel::no_frame().show(ui, &mut draw);
        });
        output.textures_delta.clear();
        output.shapes
    }

    /// The notes in frame `number` of the clip in `aspect`, after the frames that are not
    /// written, and the song position of that frame.
    fn notes_of_clip(req: &ExportRequest, aspect: Aspect, number: u32) -> (Vec<Printed>, Duration) {
        let mut scene = LayoutScene::new(Config::from_lookup(|_| None), req);
        let ctx = egui::Context::default();
        scene.text.install(&ctx);
        let pre_roll = pre_roll_frames(req.fps);
        let mut last = None;
        for i in 0..=pre_roll + number {
            let (time, elapsed) = frame_time(i, pre_roll, req.fps, req.start);
            let inputs = FrameInputs {
                elapsed,
                song: &req.song,
                lyrics: &req.lyrics,
                singers: None,
            };
            let shapes = frame(&ctx, aspect.size(), time, |ui| scene.draw(ui, &inputs));
            last = Some((shapes, elapsed));
        }
        let (shapes, elapsed) = last.expect("a frame");
        (notes_in(shapes), elapsed)
    }

    /// The notes on the display in a window of the size of a 16:9 clip.
    fn notes_of_display(req: &ExportRequest, elapsed: Duration) -> Vec<Printed> {
        let ctx = egui::Context::default();
        req.text.install(&ctx);
        let mut player = PlayerState::snapshot(req.song.clone(), elapsed, PlayState::Paused);
        player.next = req.next.clone();
        let view = View {
            player: &player,
            art: ArtView::default(),
            next_cover: None,
            show_clock: true,
            lyrics_enabled: true,
            lyrics: req.lyrics.clone(),
            singers: None,
            notes: req.notes.as_deref(),
            notes_missing: false,
            now: chrono::Local::now(),
            capture: false,
            motion: req.motion,
            artist_bg: req.artist_bg,
            tint: req.tint,
            skip_buttons: req.skip_buttons,
            lyrics_align: req.lyrics_align,
            lyrics_flow: req.lyrics_flow,
            lyrics_writing: req.lyrics_writing,
            sizes: req.text.sizes,
            up_next_size: req.text.up_next_size,
        };
        let size = Aspect::Landscape.size();
        notes_in(frame(&ctx, size, 0.0, |ui| {
            (req.layout.draw)(ui, &view);
        }))
    }

    #[test]
    fn wide_clips_have_the_notes_of_the_display() {
        // The start of the clip, the frame, the heading, and how far the note has faded in.
        for (start, number, heading, shown) in [
            (0.0, 0, "About this song", 0.0),
            (0.0, 9, "About this song", 0.5),
            (5.0, 0, "About this song", 1.0),
            (19.825, 0, "About this song", 0.5),
            (20.3, 0, "Harbour bells", 0.5),
            (19.0, 39, "Harbour bells", 0.5),
            (25.0, 0, "Harbour bells", 1.0),
            (24.0, 30, "Harbour bells", 1.0),
        ] {
            let req = with_notes(start);
            let (clip, elapsed) = notes_of_clip(&req, Aspect::Landscape, number);
            let case = format!("frame {number} from {start}");
            assert_eq!(clip, notes_of_display(&req, elapsed), "{case}");
            let [head, text, credit] = &clip[..] else {
                panic!("{} texts in {case}", clip.len());
            };
            assert_eq!(head.text, heading, "{case}");
            assert_eq!(credit.text, "Genius", "{case}");
            let ink = text.opacity / 0.92;
            assert!((ink - shown).abs() < 1e-2, "{ink} in {case}");
        }
    }

    #[test]
    fn other_clips_have_no_notes() {
        let req = with_notes(25.0);
        for aspect in [Aspect::Portrait, Aspect::Square] {
            assert_eq!(notes_of_clip(&req, aspect, 0).0, [], "{aspect:?}");
        }
        for layout in Layout::all().filter(|l| !l.shows_notes) {
            let req = ExportRequest {
                layout,
                ..req.clone()
            };
            assert_eq!(
                notes_of_clip(&req, Aspect::Landscape, 0).0,
                [],
                "{layout:?}"
            );
        }
        let without = ExportRequest { notes: None, ..req };
        assert_eq!(notes_of_clip(&without, Aspect::Landscape, 0).0, []);
    }

    #[test]
    fn clips_take_the_text_look_of_the_request() {
        let plain = frame_fonts(&request(TextLook::default()));
        let sized = frame_fonts(&request(TextLook {
            font: DisplayFont::default(),
            sizes: TextSizes {
                title: 0.5,
                artist: 0.75,
                lyrics: 0.6,
                clock: 2.0,
            },
            up_next_font: Some(DisplayFont::default()),
            up_next_size: 2.0,
        }));
        let ratio = |text: &str| font_of(&sized, text).size / font_of(&plain, text).size;
        assert_eq!(ratio("Current"), 0.5);
        assert_eq!(ratio("Current artist"), 0.75);
        assert!((ratio("The active line") - 0.6).abs() < 1e-3);
        assert_eq!(ratio("Next"), 2.0);
        assert_eq!(ratio("Next artist"), 2.0);
        assert_eq!(
            font_of(&sized, "Next").family,
            FontFamily::Name(UP_NEXT_BOLD.into())
        );
    }
}
