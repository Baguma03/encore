//! What an export draws on each frame.

use egui::ColorImage;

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
            notes: None,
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
    use std::sync::Arc;
    use std::time::Duration;

    use egui::{FontFamily, Pos2, RawInput, Rect, Shape, Vec2};
    use encore::lyrics::{lrc::parse_lrc, LyricsState, Singers};

    use super::*;
    use crate::config::TextSizes;
    use crate::export::{Aspect, Quality};
    use crate::player::Origin;
    use crate::ui::fonts::{DisplayFont, UP_NEXT_BOLD};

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
