//! How large egui's glyph atlas may get, for the window and for exports.
//!
//! egui keeps every letter it has drawn, at every size, in one texture. That is as wide as the
//! largest texture the input allows, grows in height up to a square, and is cleared when it is
//! four fifths full. Animated font sizes fill it steadily, so its largest size is what it takes
//! up after a while.

use egui::{RawInput, ViewportId};

use crate::art::ARTIST_BG_MAX;
use crate::config::TextSizes;

/// Side of the atlas for frames with text of ordinary size, and for larger ones.
const SIDE: usize = 4096;
const LARGE_SIDE: usize = 8192;
/// Shorter side of a frame, in physical pixels at a text size of 1, up to which [`SIDE`] does.
const ORDINARY: f32 = 1440.0;
/// Largest side of a picture the app loads. egui holds pictures to the same limit as the atlas.
const LARGEST_PICTURE: usize = ARTIST_BG_MAX as usize;
/// Texels by which the narrow variant of the atlas is narrower. A row of 64 texels takes 256
/// bytes, the alignment of wgpu's copies, so rows of either variant are copied as they are.
const NARROWER: usize = 64;
/// Share of the atlas in use up to which a new song keeps it. The texture doubles in height as it
/// fills up. An ordinary song adds a few hundredths to a kept atlas, so it stays below an eighth,
/// where the texture would grow so large that the driver may need another block of memory for it.
const KEPT: f32 = 3.0 / 32.0;
/// Shorter side assumed before the first frame whose size is known.
const FIRST_FRAME: f32 = 1080.0;
/// Limit assumed for a device that has not said its own, as egui does.
const UNKNOWN_DEVICE: usize = 2048;

/// Side of the atlas for frames whose shorter side has `shorter` physical pixels, with text sizes
/// up to `text`, on a device with textures up to `device`.
///
/// Layouts derive their font sizes from the shorter side and multiply them by the text sizes. All
/// lines of a song have to fit into four fifths of the atlas, or it would be cleared on every
/// frame.
pub fn side(shorter: f32, text: f32, device: usize) -> usize {
    // Whole pixels, as scaling to points and back can miss them by a little.
    let ordinary = (shorter * text.max(1.0)).round() <= ORDINARY;
    let side = if ordinary { SIDE } else { LARGE_SIDE };
    side.min(device)
}

/// The largest of the text sizes, at least 1; `up_next` is the one of the Up next card.
pub fn largest_text(sizes: &TextSizes, up_next: f32) -> f32 {
    let TextSizes {
        title,
        artist,
        lyrics,
        clock,
    } = *sizes;
    [title, artist, lyrics, clock, up_next]
        .into_iter()
        .fold(1.0, f32::max)
}

/// Share of the atlas of `ctx` that is in use, 0 before the first pass.
pub fn filled(ctx: &egui::Context) -> f32 {
    // Without a pass there are no fonts to ask, and egui panics.
    if ctx.cumulative_pass_nr() == 0 {
        return 0.0;
    }
    ctx.fonts(|fonts| fonts.font_atlas_fill_ratio())
}

/// Sets the size of the window's atlas, and empties it for a new song when it is more than
/// [`KEPT`] full.
///
/// The first frame after that draws every letter of the song again, which can take longer than a
/// frame may. Songs have most letters and sizes in common, so a new one usually finds what it
/// needs in an atlas that is kept. Emptying it now and then keeps it from filling up in the
/// middle of a song.
///
/// egui has no call to empty the atlas. It builds a new one, with the fonts still parsed, when
/// its text options differ from those of the last pass, and the width is one of them. So the
/// width changes then, between the full one and one [`NARROWER`] texels less.
pub struct Atlas {
    /// The largest texture of the device, once an input has told it.
    device: Option<usize>,
    /// Shorter side of the last frame of known size, in physical pixels.
    shorter: f32,
    song: Option<String>,
    narrow: bool,
}

impl Default for Atlas {
    fn default() -> Self {
        Self {
            device: None,
            shorter: FIRST_FRAME,
            song: None,
            narrow: false,
        }
    }
}

impl Atlas {
    /// Sets `max_texture_side` of the input of the next pass. `zoom` is the zoom factor of the
    /// context, `filled` the share of its atlas in use (see [`filled`]), `text` the largest text
    /// size and `song` the file of the song playing.
    ///
    /// Before the pass is the right time to empty the atlas: the first frame of a new song then
    /// draws its letters into the new one, once.
    pub fn apply(
        &mut self,
        raw_input: &mut RawInput,
        zoom: f32,
        filled: f32,
        text: f32,
        song: Option<&str>,
    ) {
        // The device's limit comes once. An input that no pass has used comes back with the value
        // set here, which is never above that limit.
        self.device = self.device.max(raw_input.max_texture_side);

        let native = raw_input
            .viewports
            .get(&ViewportId::ROOT)
            .and_then(|viewport| viewport.native_pixels_per_point)
            .unwrap_or(1.0);
        let shorter = raw_input
            .screen_rect
            .map(|rect| rect.size().min_elem() * native * zoom);
        if let Some(shorter) = shorter {
            self.shorter = shorter;
        }

        if self.song.as_deref() != song {
            self.song = song.map(str::to_owned);
            if filled > KEPT {
                self.narrow = !self.narrow;
            }
        }

        let full = side(self.shorter, text, self.device.unwrap_or(UNKNOWN_DEVICE));
        // A device that would then be too small for the pictures keeps the full width.
        let narrow = self.narrow && full >= LARGEST_PICTURE + NARROWER;
        raw_input.max_texture_side = Some(if narrow { full - NARROWER } else { full });
    }
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use egui::{Color32, Pos2, Rect, Vec2, ViewportInfo};

    use super::*;
    use crate::ui::{display_bold, install_fonts};

    const DEVICE: usize = 16384;
    const NARROW: usize = SIDE - NARROWER;
    /// Share in use of an atlas that a new song empties.
    const FULL: f32 = 0.8;

    /// An input for a frame of `size` physical pixels on a screen with `native` and a context
    /// with `zoom` pixels per point, from a `device` that says its limit.
    fn input(size: [f32; 2], native: f32, zoom: f32, device: Option<usize>) -> RawInput {
        let viewport = ViewportInfo {
            native_pixels_per_point: Some(native),
            ..Default::default()
        };
        let points = Vec2::from(size) / (native * zoom);
        RawInput {
            viewports: std::iter::once((ViewportId::ROOT, viewport)).collect(),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, points)),
            max_texture_side: device,
            ..Default::default()
        }
    }

    fn full_hd() -> RawInput {
        input([1920.0, 1080.0], 1.0, 1.0, Some(DEVICE))
    }

    /// The value `atlas` sets on `raw_input` when the atlas is full.
    fn applied(atlas: &mut Atlas, mut raw_input: RawInput, text: f32, song: Option<&str>) -> usize {
        atlas.apply(&mut raw_input, 1.0, FULL, text, song);
        raw_input.max_texture_side.expect("a value")
    }

    #[test]
    fn the_side_follows_the_frame_and_the_device() {
        for (shorter, expected) in [(1080.0, 4096), (1440.0, 4096), (1441.0, 8192)] {
            assert_eq!(side(shorter, 1.0, DEVICE), expected, "{shorter}");
        }
        assert_eq!(side(2160.0, 1.0, DEVICE), 8192);
        assert_eq!(side(2160.0, 1.0, 4096), 4096);
        assert_eq!(side(1080.0, 1.0, 2048), 2048);
    }

    #[test]
    fn pictures_fit_on_every_device_that_can_show_them() {
        for device in [LARGEST_PICTURE, LARGEST_PICTURE + 1, 2623, 2624, 4096, 8192] {
            for shorter in [0.0, 1.0, 1080.0, 1440.0, 2160.0] {
                assert!(side(shorter, 1.0, device) >= LARGEST_PICTURE, "{device}");
                let mut atlas = Atlas::default();
                for song in ["a", "b", "c"] {
                    let raw_input = input([shorter, 4000.0], 1.0, 1.0, Some(device));
                    let set = applied(&mut atlas, raw_input, 1.0, Some(song));
                    assert!((LARGEST_PICTURE..=device).contains(&set), "{device}: {set}");
                }
            }
        }
    }

    #[test]
    fn larger_text_counts_like_a_larger_frame() {
        assert_eq!(side(1080.0, 1.33, DEVICE), 4096);
        assert_eq!(side(1080.0, 1.4, DEVICE), 8192);
        assert_eq!(side(1440.0, 0.5, DEVICE), side(1440.0, 1.0, DEVICE));
        assert_eq!(side(1441.0, 0.5, DEVICE), side(1441.0, 1.0, DEVICE));
    }

    #[test]
    fn the_largest_text_size_counts() {
        let plain = TextSizes::default();
        assert_eq!(largest_text(&plain, 1.0), 1.0);
        assert_eq!(largest_text(&plain, 0.5), 1.0);
        assert_eq!(largest_text(&plain, 1.5), 1.5);
        let set: [fn(&mut TextSizes); 4] = [
            |s| s.title = 2.0,
            |s| s.artist = 2.0,
            |s| s.lyrics = 2.0,
            |s| s.clock = 2.0,
        ];
        for set in set {
            let mut sizes = plain;
            set(&mut sizes);
            assert_eq!(largest_text(&sizes, 1.5), 2.0, "{sizes:?}");
        }
        let small = TextSizes {
            title: 0.5,
            artist: 0.5,
            lyrics: 0.5,
            clock: 0.5,
        };
        assert_eq!(largest_text(&small, 0.5), 1.0);
    }

    #[test]
    fn a_portrait_frame_counts_by_its_shorter_side() {
        let set = |size| {
            let raw_input = input(size, 1.0, 1.0, Some(DEVICE));
            applied(&mut Atlas::default(), raw_input, 1.0, None)
        };
        assert_eq!(set([1080.0, 1920.0]), 4096);
        assert_eq!(set([1440.0, 2560.0]), 4096);
        assert_eq!(set([2160.0, 3840.0]), 8192);
    }

    /// Points are pixels divided by a factor and come back a little above or below the pixels.
    #[test]
    fn a_frame_of_1440_pixels_is_ordinary_at_every_scale() {
        let mut above = 0;
        for native in [
            1.0, 1.1, 1.15, 1.25, 1.3333334, 1.5, 1.6, 1.75, 2.0, 2.25, 3.0,
        ] {
            for zoom in [0.5, 0.7, 0.9, 1.0, 1.1, 1.2, 1.3, 1.7, 2.3] {
                let set = |shorter: f32| {
                    let mut raw_input = input([2560.0, shorter], native, zoom, Some(DEVICE));
                    let points = raw_input.screen_rect.expect("size").height();
                    above += usize::from(points * native * zoom > shorter);
                    Atlas::default().apply(&mut raw_input, zoom, 0.0, 1.0, None);
                    raw_input.max_texture_side
                };
                assert_eq!([1440.0, 1441.0].map(set), [Some(4096), Some(8192)]);
            }
        }
        assert!(above > 0, "no frame came out too large");
    }

    #[test]
    fn an_input_without_a_size_keeps_the_last_one() {
        let mut atlas = Atlas::default();
        let nothing = RawInput::default;
        // Before anything is known, a small frame on a device like egui's own default.
        assert_eq!(applied(&mut atlas, nothing(), 1.0, None), UNKNOWN_DEVICE);

        let mut atlas = Atlas::default();
        let sizeless = || RawInput {
            max_texture_side: Some(DEVICE),
            ..Default::default()
        };
        assert_eq!(applied(&mut atlas, sizeless(), 1.0, None), 4096);
        assert_eq!(applied(&mut atlas, nothing(), 2.0, None), 8192);
        assert_eq!(applied(&mut atlas, nothing(), 1.0, None), 4096);

        let uhd = input([3840.0, 2160.0], 1.0, 1.0, None);
        assert_eq!(applied(&mut atlas, uhd, 1.0, None), 8192);
        assert_eq!(applied(&mut atlas, nothing(), 1.0, None), 8192);
        assert_eq!(applied(&mut atlas, full_hd(), 1.0, None), 4096);
        assert_eq!(applied(&mut atlas, nothing(), 1.0, None), 4096);
        assert_eq!(applied(&mut atlas, nothing(), 1.4, None), 8192);
    }

    #[test]
    fn a_device_that_tells_its_limit_late_is_believed() {
        let mut atlas = Atlas::default();
        assert_eq!(
            applied(&mut atlas, RawInput::default(), 1.0, None),
            UNKNOWN_DEVICE
        );
        assert_eq!(applied(&mut atlas, full_hd(), 1.0, None), 4096);

        // Also one below what is assumed.
        let mut atlas = Atlas::default();
        let raw_input = input([1920.0, 1080.0], 1.0, 1.0, Some(1024));
        assert_eq!(applied(&mut atlas, raw_input, 1.0, None), 1024);
    }

    /// An input that no pass has used is handed over again with the value set on it.
    #[test]
    fn its_own_value_changes_nothing() {
        for (songs, small, large) in [
            (&["a", "b"][..], SIDE, LARGE_SIDE),
            (&["a"][..], NARROW, LARGE_SIDE - NARROWER),
        ] {
            let mut atlas = Atlas::default();
            let mut raw_input = full_hd();
            for song in songs {
                atlas.apply(&mut raw_input, 1.0, FULL, 1.0, Some(song));
            }
            let song = songs.last().copied();
            for _ in 0..100 {
                atlas.apply(&mut raw_input, 1.0, FULL, 1.0, song);
                assert_eq!(raw_input.max_texture_side, Some(small));
            }
            // The device's limit is still known.
            atlas.apply(&mut raw_input, 1.0, FULL, 2.0, song);
            assert_eq!(raw_input.max_texture_side, Some(large));
        }
    }

    #[test]
    fn each_song_changes_the_value_of_a_full_atlas_once() {
        let mut atlas = Atlas::default();
        let mut set = |song| {
            let first = applied(&mut atlas, full_hd(), 1.0, Some(song));
            for _ in 0..3 {
                assert_eq!(applied(&mut atlas, full_hd(), 1.0, Some(song)), first);
            }
            first
        };
        let first = set("a");
        let second = set("b");
        assert_eq!(first.abs_diff(second), NARROWER);
        assert_eq!(first.max(second), SIDE);
        assert_eq!(set("c"), first);
    }

    #[test]
    fn a_new_song_changes_the_value_only_above_the_kept_share() {
        for (filled, changes) in [
            (0.0, false),
            (0.01, false),
            (KEPT, false),
            (KEPT + 0.001, true),
            (FULL, true),
        ] {
            let mut atlas = Atlas::default();
            let mut set = |song| {
                let mut raw_input = full_hd();
                atlas.apply(&mut raw_input, 1.0, filled, 1.0, Some(song));
                raw_input.max_texture_side.expect("a value")
            };
            let values = ["a", "b", "c"].map(&mut set);
            for pair in values.windows(2) {
                assert_eq!(pair[0] != pair[1], changes, "{filled}: {values:?}");
            }
        }
    }

    #[test]
    fn a_context_without_a_pass_has_an_empty_atlas() {
        let ctx = context();
        assert_eq!(filled(&ctx), 0.0);
        let (_, after) = pass(
            &ctx,
            &mut Atlas::default(),
            FULL_HD,
            "a",
            large_letters(300..320),
        );
        assert!(after > 0.0 && filled(&ctx) == after, "{after}");
    }

    /// Runs a pass as the app does and draws `letters`, each with its font size. Returns the size
    /// of the atlas afterwards and how full it is.
    fn pass(
        ctx: &egui::Context,
        atlas: &mut Atlas,
        (frame, text): ([f32; 2], f32),
        song: &str,
        letters: impl Iterator<Item = (&'static str, f32)>,
    ) -> ([usize; 2], f32) {
        let mut raw_input = input(frame, 1.0, 1.0, Some(DEVICE));
        atlas.apply(
            &mut raw_input,
            ctx.zoom_factor(),
            super::filled(ctx),
            text,
            Some(song),
        );
        let mut letters = Some(letters);
        let mut output = ctx.run_ui(raw_input, |ui| {
            for (letter, size) in letters.take().into_iter().flatten() {
                let font = display_bold(size);
                ui.painter().text(
                    Pos2::ZERO,
                    egui::Align2::LEFT_TOP,
                    letter,
                    font,
                    Color32::WHITE,
                );
            }
        });
        output.textures_delta.clear();
        ctx.fonts(|f| (f.font_image_size(), f.font_atlas_fill_ratio()))
    }

    const FULL_HD: ([f32; 2], f32) = ([1920.0, 1080.0], 1.0);

    fn context() -> egui::Context {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        ctx
    }

    /// The letter M at a different size for each of `sizes`, so that each takes up room.
    fn large_letters(sizes: Range<u16>) -> impl Iterator<Item = (&'static str, f32)> {
        sizes.map(|size| ("M", f32::from(size)))
    }

    #[test]
    fn a_new_song_empties_a_filled_atlas_before_it_is_drawn() {
        let (ctx, mut atlas) = (context(), Atlas::default());
        let mut draw = |song, letters| pass(&ctx, &mut atlas, FULL_HD, song, letters);
        let small = || large_letters(20..21);

        let ([width, height], filled) = draw("a", large_letters(300..370));
        assert!(filled > KEPT, "{filled}");
        // The letters stay in the atlas while other text is drawn.
        for _ in 0..3 {
            assert_eq!(draw("a", small()), ([width, height], filled));
        }
        let ([new_width, new_height], new_filled) = draw("b", small());
        assert!(new_height < height && new_filled < filled, "{new_height}");
        assert_eq!(width.abs_diff(new_width), NARROWER);
    }

    #[test]
    fn a_new_song_keeps_an_atlas_with_room() {
        let (ctx, mut atlas) = (context(), Atlas::default());
        let mut draw = |song, letters| pass(&ctx, &mut atlas, FULL_HD, song, letters);
        let letters = || large_letters(300..310);

        let drawn = draw("a", letters());
        assert!(drawn.1 > 0.02 && drawn.1 < KEPT, "{drawn:?}");
        // Neither the change nor the letters that are there already alter anything.
        assert_eq!(draw("b", large_letters(0..0)), drawn);
        assert_eq!(draw("c", letters()), drawn);
    }

    /// Songs that share no letters fill the atlas fastest.
    #[test]
    fn many_songs_leave_the_atlas_room_for_the_next() {
        let (ctx, mut atlas) = (context(), Atlas::default());
        let (mut before, mut emptied) = (0.0, 0);
        for song in 0..30 {
            let name = song.to_string();
            let from = 200 + 15 * song;
            let mut draw = |letters| pass(&ctx, &mut atlas, FULL_HD, &name, letters);
            let drawn = draw(large_letters(from..from + 15));
            // Nothing is cleared within the song.
            assert_eq!(draw(large_letters(0..0)), drawn, "{song}");
            let ([_, height], filled) = drawn;
            emptied += u32::from(filled < before);
            assert!(
                filled <= KEPT + 0.25 && height <= SIDE / 2,
                "{song}: {filled}"
            );
            before = filled;
        }
        assert!((3..30).contains(&emptied), "{emptied}");
    }

    #[test]
    fn the_atlas_never_grows_higher_than_its_full_width() {
        let (ctx, mut atlas) = (context(), Atlas::default());
        for (song, width) in [("a", SIDE), ("b", NARROW)] {
            let mut highest = 0;
            for frame in 0..4 {
                let from = 800 + 20 * frame;
                let letters = large_letters(from..from + 20);
                let (size, _) = pass(&ctx, &mut atlas, FULL_HD, song, letters);
                assert_eq!(size[0], width);
                highest = highest.max(size[1]);
            }
            assert_eq!(highest, SIDE, "at a width of {width}");
        }
    }

    /// The bundled fonts have no Chinese letters, so slightly different sizes of a wide one, as
    /// large as those, stand in for a song of 500 of them. The song follows one whose letters stay.
    #[test]
    fn the_letters_of_a_chinese_song_stay_in_the_atlas() {
        const LETTERS: u16 = 500;
        let ctx = context();
        let mut scale = 0.0;
        ctx.run_ui(RawInput::default(), |ui| {
            let galley =
                ui.painter()
                    .layout_no_wrap("M".to_owned(), display_bold(100.0), Color32::WHITE);
            let inked = galley.rows[0].glyphs[0].uv_rect.size;
            scale = 100.0 / inked.min_elem();
        })
        .textures_delta
        .clear();
        assert!((1.0..2.0).contains(&scale), "{scale}");

        // Font sizes relative to the shorter side: the active and the other lines of the layouts
        // with a column of lyrics, and the lines of Handwritten.
        let resting: [&[f32]; 2] = [&[1.0 / 22.0, 0.9 / 22.0], &[0.079]];
        for (frame, text) in [([2560.0, 1440.0], 1.0), ([1920.0, 1080.0], 2.0)] {
            for sizes in resting {
                let (ctx, mut atlas) = (context(), Atlas::default());
                // The song before has left as much as is kept, or nearly.
                let mut left = 0.0;
                for size in 100.. {
                    let letter = large_letters(size..size + 1);
                    left = pass(&ctx, &mut atlas, (frame, text), "before", letter).1;
                    if left > 0.8 * KEPT {
                        break;
                    }
                }
                assert!((0.8 * KEPT..=KEPT).contains(&left), "{left}");
                let mut draw = |letters: u16| {
                    let letters = sizes.iter().flat_map(|size| {
                        let size = size * frame[1] * text;
                        let near = move |i| size + 0.01 * (f32::from(i) - f32::from(LETTERS / 2));
                        (0..letters).map(move |i| ("M", near(i) * scale))
                    });
                    pass(&ctx, &mut atlas, (frame, text), "a", letters)
                };
                let drawn = draw(LETTERS);
                assert!(drawn.1 > left + 0.05, "{frame:?}, {sizes:?}: {drawn:?}");
                // An atlas that was cleared would be empty in a frame without text; with the same
                // letters drawn again it would look untouched.
                for letters in [0, LETTERS, 0] {
                    assert_eq!(draw(letters), drawn, "{frame:?}, {sizes:?}");
                }
            }
        }
    }
}
