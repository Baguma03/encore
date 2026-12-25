pub mod backdrop;
#[cfg(test)]
mod bench;
pub mod blend;
pub mod classic;
pub mod doodles;
pub mod encore_classic;
pub mod export_panel;
pub mod flowing_lyrics;
pub mod fonts;
pub mod handwritten;
pub mod icons;
pub mod kit;
pub mod lyrics_column;
pub mod lyrics_panel;
pub mod notes;
pub mod pages;
pub mod panel_theme;
pub mod scheme;
pub mod toasts;
pub mod up_next;
pub mod vibrant;
pub mod wavy;
pub mod widgets;
pub mod window;

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, Galley, Painter, Pos2, Rect, Vec2};

use encore::genius::Page;
use encore::lyrics::{LyricsState, Singers};

use crate::art::{ArtTextures, Thumb, ART_FADE};
use crate::config::{LyricsAlign, LyricsFlow, LyricsWriting, TextSizes};
use crate::player::PlayerState;
use scheme::{Ink, Scheme};

/// Album art to draw, with the previous song's art kept for the cross-fade.
#[derive(Clone, Copy, Default)]
pub struct ArtView<'a> {
    pub current: Option<&'a ArtTextures>,
    pub previous: Option<&'a ArtTextures>,
    /// Opacity of `current` over `previous`; 1.0 once the cross-fade is over.
    pub fade: f32,
    /// The album colours come from the artist image wherever it is available, because it is
    /// the background; otherwise from the cover. See [`ArtTextures::colours`].
    pub artist_colours: bool,
    /// The colours shown before the colour source last switched, and how far the cross-fade
    /// from them has got; see [`ColourSource`].
    pub switch: Option<(Scheme, f32)>,
}

impl ArtView<'_> {
    /// The album colours of the current art, cross-fading from the previous song's and from
    /// the colours shown before the colour source switched.
    pub fn scheme(&self) -> Scheme {
        let of = |art: Option<&ArtTextures>| {
            art.map_or_else(Scheme::default, |a| a.colours(self.artist_colours))
        };
        let current = of(self.current);
        let songs = match self.previous.filter(|_| self.fade < 1.0) {
            Some(prev) => of(Some(prev)).lerp(&current, self.fade),
            None => current,
        };
        match self.switch {
            Some((from, t)) if t < 1.0 => from.lerp(&songs, t),
            _ => songs,
        }
    }
}

/// Where the album colours come from, the cover or the artist image, and the cross-fade
/// between the two after a switch: toggling the artist background or changing to a layout
/// with the other setting.
#[derive(Clone, Copy, Debug)]
pub struct ColourSource {
    artist: bool,
    /// The colours shown when the source last switched, and when it did.
    switched: Option<(Scheme, Instant)>,
}

impl ColourSource {
    pub fn new(artist: bool) -> Self {
        Self {
            artist,
            switched: None,
        }
    }

    /// Whether the colours come from the artist image when it is available.
    pub fn artist(&self) -> bool {
        self.artist
    }

    /// Takes the colours from the artist image when `artist` is set, else from the cover. On a
    /// switch the colours cross-fade from `shown`, those shown until `now`, over [`ART_FADE`].
    pub fn set(&mut self, artist: bool, shown: Scheme, now: Instant) {
        if artist != self.artist {
            self.artist = artist;
            self.switched = Some((shown, now));
        }
    }

    /// The colours shown before the last switch and the progress of the cross-fade from them,
    /// in `0.0..1.0`; `None` once it is over.
    pub fn switch(&self, now: Instant) -> Option<(Scheme, f32)> {
        let (from, at) = self.switched?;
        let t = now.saturating_duration_since(at).as_secs_f32() / ART_FADE.as_secs_f32();
        (t < 1.0).then_some((from, t))
    }
}

/// The lyrics of a song and who sings which of their lines.
#[derive(Clone, Debug)]
pub struct SongLyrics {
    pub state: LyricsState,
    pub singers: Option<Arc<Singers>>,
}

/// Everything a layout needs to draw one frame. Animations read egui's input time, so a frame
/// depends only on this and the `RawInput` it is drawn with.
pub struct View<'a> {
    pub player: &'a PlayerState,
    pub art: ArtView<'a>,
    /// Cover thumbnail of a queued song, possibly not the current `player.next` yet.
    pub next_cover: Option<&'a Thumb>,
    pub show_clock: bool,
    pub lyrics_enabled: bool,
    /// Lyrics of the current song; `NotFound` when disabled or nothing is playing.
    pub lyrics: LyricsState,
    /// Who sings which line of `lyrics`, when that is known.
    pub singers: Option<&'a Singers>,
    /// The annotations and the About text of the song, for the layouts that show them.
    pub notes: Option<&'a Page>,
    /// Whether it is known that Genius has neither for the song.
    pub notes_missing: bool,
    /// Wall-clock time shown by the clock.
    pub now: chrono::DateTime<chrono::Local>,
    /// Off-screen rendering for exports: no clock, no hover effects and no interaction, grain
    /// over a blurred-art backdrop against banding in the encoded video, and growing lyric lines
    /// laid out at every size instead of scaled.
    pub capture: bool,
    /// Animated backdrop: the art drifts and turns behind the Classic and Vibrant layouts.
    pub motion: bool,
    /// Use the artist image as the background when the song's artist has one.
    pub artist_bg: bool,
    /// Text, icons and bars take their colours from the album art; plain white when off.
    pub tint: bool,
    /// Previous and next buttons at the ends of the Encore Classic layout's progress bar.
    pub skip_buttons: bool,
    /// Alignment of the lyrics in the layouts that follow it.
    pub lyrics_align: LyricsAlign,
    /// How synced lyrics move in the layouts that follow it.
    pub lyrics_flow: LyricsFlow,
    /// When lines are written in the layouts that write their lyrics out.
    pub lyrics_writing: LyricsWriting,
    /// Multipliers of the text sizes, from the display font's list entry.
    pub sizes: TextSizes,
    /// Multiplier of the Up next card's text size.
    pub up_next_size: f32,
}

impl View<'_> {
    /// Colours adapted to the art, or the neutral scheme with album colours off.
    pub fn scheme(&self) -> Scheme {
        if self.tint {
            self.art.scheme()
        } else {
            Scheme::plain()
        }
    }

    /// Text and control colours over a dark backdrop.
    pub fn ink_on_dark(&self) -> Ink {
        if self.tint {
            Ink::on_dark(&self.art.scheme())
        } else {
            Ink::WHITE
        }
    }
}

/// Installs the interface font and the bundled display font; see [`fonts`].
pub fn install_fonts(ctx: &egui::Context) {
    fonts::install(ctx, &fonts::DisplayFont::bundled(), None);
}

/// The interface font's regular face, for panels, overlays and notifications.
pub fn font_light(size: f32) -> FontId {
    FontId::proportional(size)
}

/// The interface font's bold face.
pub fn font_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(fonts::INTERFACE_BOLD.into()))
}

/// The display font's regular face, for the now playing display and exported clips.
pub fn display_light(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(fonts::DISPLAY_REGULAR.into()))
}

/// The display font's bold face.
pub fn display_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(fonts::DISPLAY_BOLD.into()))
}

/// The Up next font's bold face, for the Up next card.
pub fn up_next_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(fonts::UP_NEXT_BOLD.into()))
}

/// Formats a duration as `m:ss`.
pub fn fmt_time(d: Duration) -> String {
    let secs = d.as_secs();
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// How far a step back or forward seeks, and how far it does while lyrics are synced.
pub const SEEK_STEP: Duration = Duration::from_secs(5);
pub const SYNC_STEP: Duration = Duration::from_secs(3);
/// Seeks stop this far before the end of the song: reaching the end finishes it, and the player
/// moves on to the next one.
const END_GUARD: Duration = Duration::from_secs(1);
/// A seek shows its target until the player reports a position this close to it, or for at
/// most `SEEK_HOLD`.
const SEEK_SETTLE: Duration = Duration::from_millis(400);
pub const SEEK_HOLD: Duration = Duration::from_secs(1);

/// `to` kept within the song: from its start to `END_GUARD` before its end.
pub fn clamp_seek(to: Duration, duration: Option<Duration>) -> Duration {
    match duration {
        Some(d) => to.min(d.saturating_sub(END_GUARD)),
        None => to,
    }
}

/// The position a `step` back or forward from `elapsed` seeks to, within the song. A step
/// forward never goes back, even within `END_GUARD` of the end.
pub fn seek_target(
    elapsed: Duration,
    step: Duration,
    forward: bool,
    duration: Option<Duration>,
) -> Duration {
    if forward {
        clamp_seek(elapsed + step, duration).max(elapsed)
    } else {
        elapsed.saturating_sub(step)
    }
}

/// The position to show while a seek to `to`, asked for `since` ago, is on its way to the
/// player, or None once the player reports `elapsed` near it or the seek is too old to wait for.
pub fn pending_position(
    elapsed: Duration,
    playing: bool,
    to: Duration,
    since: Duration,
) -> Option<Duration> {
    let expected = if playing { to + since } else { to };
    (since < SEEK_HOLD && elapsed.abs_diff(expected) >= SEEK_SETTLE).then_some(expected)
}

/// Lays out `text` on one line, shrinking the font by 5% steps until it is narrower than `max_width`.
pub fn fit_text(
    painter: &Painter,
    text: &str,
    font: fn(f32) -> FontId,
    size: f32,
    max_width: f32,
    color: Color32,
) -> Arc<Galley> {
    let mut size = size;
    loop {
        let galley = painter.layout_no_wrap(text.to_owned(), font(size), color);
        if galley.size().x < max_width || size < 4.0 {
            return galley;
        }
        size *= 0.95;
    }
}

/// Top of a row in `font` down to its baseline, and the row's height.
fn row_metrics(painter: &Painter, font: FontId) -> (f32, f32) {
    let row = painter.layout_no_wrap("x".to_owned(), font, Color32::WHITE);
    let height = row.size().y;
    let glyph = row.rows.first().and_then(|r| r.glyphs.first());
    (glyph.map_or(height, |g| g.pos.y), height)
}

/// Lays out `lead` and `rest`, each a text with its font size, on one line sharing a baseline,
/// shrinking both by 5% steps until the line is narrower than `max_width`.
pub fn fit_text_pair(
    painter: &Painter,
    lead: (&str, f32),
    rest: (&str, f32),
    font: fn(f32) -> FontId,
    max_width: f32,
    color: Color32,
) -> Arc<Galley> {
    let mut scale = 1.0;
    loop {
        let sizes = [lead.1 * scale, rest.1 * scale];
        let (big, small) = (sizes[0].max(sizes[1]), sizes[0].min(sizes[1]));
        let (big_baseline, row) = row_metrics(painter, font(big));
        let (small_baseline, small_row) = row_metrics(painter, font(small));
        let mut job = LayoutJob::default();
        for (text, size) in [(lead.0, sizes[0]), (rest.0, sizes[1])] {
            let mut format = TextFormat::simple(font(size), color);
            // egui puts the bottoms of a row's fonts together. It centres a line height, so this
            // one moves the smaller font's baseline to the larger one's.
            if size == small && big != small {
                let line = 2.0 * (small_baseline + row - big_baseline) - small_row;
                format.line_height = Some(line);
            }
            job.append(text, 0.0, format);
        }
        let galley = painter.layout_job(job);
        if galley.size().x < max_width || small < 4.0 {
            return galley;
        }
        scale *= 0.95;
    }
}

/// Rect that makes an image of `image_size` cover `target` completely, centred and cropped by the clip.
pub fn cover_rect(image_size: Vec2, target: Rect) -> Rect {
    if image_size.x <= 0.0 || image_size.y <= 0.0 {
        return target;
    }
    let scale = (target.width() / image_size.x).max(target.height() / image_size.y);
    Rect::from_center_size(target.center(), image_size * scale)
}

/// Full-texture UV rect.
pub const FULL_UV: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

/// Multiplies a tint by an opacity.
pub fn with_alpha(color: Color32, alpha: f32) -> Color32 {
    color.gamma_multiply(alpha.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::ArtImages;
    use egui::ColorImage;

    fn art(ctx: &egui::Context, file: &str, cover: Scheme, artist: Option<Scheme>) -> ArtTextures {
        let image = || ColorImage::new([1, 1], vec![Color32::GRAY]);
        crate::art::upload(
            ctx,
            file,
            ArtImages {
                cover: image(),
                small: image(),
                backdrop: image(),
                motion: image(),
                field: image(),
                field_tone: crate::art::Tone::default(),
                artist_bg: artist.map(|_| image()),
                artist_brightness: 0.5,
                artist_scheme: artist,
                dominant: Color32::GRAY,
                palette: vec![Color32::GRAY],
                brightness: 0.5,
                scheme: cover,
            },
        )
    }

    fn red() -> Scheme {
        Scheme::from_art(Color32::from_rgb(220, 40, 60))
    }

    fn blue() -> Scheme {
        Scheme::from_art(Color32::from_rgb(30, 60, 200))
    }

    fn green() -> Scheme {
        Scheme::from_art(Color32::from_rgb(40, 200, 120))
    }

    #[test]
    fn art_view_takes_colours_from_the_background_image() {
        let ctx = egui::Context::default();
        let with_artist = art(&ctx, "a", red(), Some(blue()));
        let without = art(&ctx, "b", green(), None);
        let view = |current, artist_colours| ArtView {
            current: Some(current),
            fade: 1.0,
            artist_colours,
            ..Default::default()
        };
        assert_eq!(view(&with_artist, true).scheme(), blue());
        assert_eq!(view(&with_artist, false).scheme(), red());
        assert_eq!(view(&without, true).scheme(), green());
    }

    #[test]
    fn art_view_cross_fades_between_songs_and_sources() {
        let ctx = egui::Context::default();
        let prev = art(&ctx, "a", red(), Some(blue()));
        let cur = art(&ctx, "b", green(), None);
        // A song change fades from the previous song's artist colours to the new cover's.
        let songs = ArtView {
            current: Some(&cur),
            previous: Some(&prev),
            fade: 0.5,
            artist_colours: true,
            switch: None,
        };
        assert_eq!(songs.scheme(), blue().lerp(&green(), 0.5));
        // A source switch fades from what was shown to the new source's colours.
        let switched = ArtView {
            current: Some(&prev),
            fade: 1.0,
            artist_colours: true,
            switch: Some((red(), 0.25)),
            ..Default::default()
        };
        assert_eq!(switched.scheme(), red().lerp(&blue(), 0.25));
        let done = ArtView {
            switch: Some((red(), 1.0)),
            ..switched
        };
        assert_eq!(done.scheme(), blue());
    }

    #[test]
    fn colour_source_cross_fades_after_a_switch() {
        let start = Instant::now();
        let mut source = ColourSource::new(false);
        assert!(!source.artist());
        assert!(source.switch(start).is_none());
        // Setting the same source starts no fade.
        source.set(false, red(), start);
        assert!(source.switch(start).is_none());

        source.set(true, red(), start);
        assert!(source.artist());
        let (from, t) = source.switch(start + ART_FADE / 2).expect("fading");
        assert_eq!(from, red());
        assert!((t - 0.5).abs() < 1e-3, "{t}");
        assert!(source.switch(start + ART_FADE).is_none());

        // Switching back takes over from the colours shown at that moment.
        source.set(false, blue(), start + ART_FADE * 2);
        assert!(!source.artist());
        let (from, t) = source.switch(start + ART_FADE * 2).expect("fading");
        assert_eq!(from, blue());
        assert_eq!(t, 0.0);
    }

    /// Runs `check` with a painter whose context has the app's fonts.
    fn with_painter(check: impl FnOnce(&Painter)) {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let mut check = Some(check);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            if let Some(check) = check.take() {
                check(ui.painter());
            }
        });
        output.textures_delta.clear();
    }

    /// Height of the baseline of the glyph at `index` of `galley`'s first row.
    fn baseline(galley: &Galley, index: usize) -> f32 {
        galley.rows[0].glyphs[index].pos.y
    }

    #[test]
    fn a_text_pair_shares_a_baseline() {
        with_painter(|painter| {
            for (lead, rest) in [(24.0, 40.0), (40.0, 24.0), (10.0, 80.0), (32.0, 32.0)] {
                let galley = fit_text_pair(
                    painter,
                    ("Ab", lead),
                    ("Cd", rest),
                    display_light,
                    f32::INFINITY,
                    Color32::WHITE,
                );
                let (a, c) = (baseline(&galley, 0), baseline(&galley, 2));
                assert!((a - c).abs() <= 1.0, "{lead} {rest}: {a} {c}");
                // The row is as tall as the larger font alone.
                let alone = painter.layout_no_wrap(
                    "Ab".into(),
                    display_light(lead.max(rest)),
                    Color32::WHITE,
                );
                assert_eq!(galley.size().y, alone.size().y, "{lead} {rest}");
            }
        });
    }

    #[test]
    fn a_text_pair_shrinks_to_fit_keeping_its_proportions() {
        with_painter(|painter| {
            let lead = "A long enough name";
            let rest = " — and an album";
            let fit = |width| {
                fit_text_pair(
                    painter,
                    (lead, 24.0),
                    (rest, 48.0),
                    display_light,
                    width,
                    Color32::WHITE,
                )
            };
            let full = fit(f32::INFINITY);
            let narrow = fit(full.size().x / 2.0);
            assert!(narrow.size().x < full.size().x / 2.0);
            let size = |g: &Galley, section: usize| g.job.sections[section].format.font_id.size;
            assert_eq!(size(&full, 0), 24.0);
            assert_eq!(size(&full, 1), 48.0);
            assert!(size(&narrow, 1) < 48.0);
            assert!((size(&narrow, 0) / size(&narrow, 1) - 0.5).abs() < 1e-3);
            // Too narrow for any size, it stops at the smallest.
            assert!(fit(1.0).size().x > 1.0);
        });
    }

    /// Renders a layout to the PNG named by `ENCORE_LAYOUT_SNAPSHOT`, or `layout.png` in the temp
    /// folder, late in a song so the Up next card shows, in `ENCORE_LAYOUT_SNAPSHOT_STYLE`
    /// (a layout's id, `encore-classic` by default) at `ENCORE_LAYOUT_SNAPSHOT_FRAME`
    /// (`<width>x<height>`, default `1920x1080`). `ENCORE_LAYOUT_SNAPSHOT_FLOW` sets the lyrics
    /// flow, `ENCORE_LAYOUT_SNAPSHOT_LYRICS=plain` shows plain lyrics, and
    /// `ENCORE_LAYOUT_SNAPSHOT_TITLE`, `_ARTIST` and `_ALBUM` replace the song's tags. The text
    /// follows `ENCORE_LAYOUT_SNAPSHOT_FONT`, `_UP_NEXT_FONT` (font list entries), `_TITLE_SIZE`,
    /// `_ARTIST_SIZE`, `_LYRICS_SIZE`, `_CLOCK_SIZE` and `_UP_NEXT_SIZE` (multipliers).
    /// `_COVER` and `_PREVIOUS_COVER` name image files to use as the album art, the latter half faded
    /// out; `_CAPTURE=1` draws the frame as in an export, `_TINT=1` uses the album colours and
    /// `_LYRICS=off` hides the lyrics.
    #[test]
    #[ignore = "needs a GPU"]
    fn layout_snapshot() {
        use crate::config::LyricsFlow;
        use crate::export::render::Renderer;
        use crate::layout::Layout;
        use crate::player::{Origin, PlayState, SongInfo};
        use crate::ui::fonts::{load_up_next, resolve, FontSpec, TextLook};

        let env = |name: &str| std::env::var(format!("ENCORE_LAYOUT_SNAPSHOT_{name}")).ok();
        let layout = env("STYLE")
            .and_then(|id| Layout::from_id(&id))
            .unwrap_or_default();
        let size = |name: &str| env(name).map_or(1.0, |v| v.parse().expect("multiplier"));
        let out = std::env::var_os("ENCORE_LAYOUT_SNAPSHOT")
            .map_or_else(|| std::env::temp_dir().join("layout.png"), Into::into);
        let (w, h) = env("FRAME").map_or((1920, 1080), |frame| {
            let (w, h) = frame.split_once('x').expect("<width>x<height>");
            (w.parse().expect("width"), h.parse().expect("height"))
        });
        let tag = |name: &str, default: &str| env(name).unwrap_or_else(|| default.to_owned());
        let song = SongInfo {
            id: 1,
            file: "x.flac".into(),
            title: tag("TITLE", "All The Stars"),
            artist: tag("ARTIST", "Kendrick Lamar & SZA"),
            album: tag("ALBUM", "Black Panther"),
            duration: Some(Duration::from_secs(100)),
            origin: Origin::Mpd,
        };
        let next = SongInfo {
            id: 2,
            file: "y.flac".into(),
            title: "Pray For Me".into(),
            artist: "The Weeknd".into(),
            album: "Black Panther".into(),
            duration: Some(Duration::from_secs(200)),
            origin: Origin::Mpd,
        };
        let lines = [
            "Love, let's talk about love",
            "Is it anything and everything you hoped for?",
            "",
            "Or do the feeling haunt you?",
            "I know the feeling haunt you",
        ];
        let lyrics = if env("LYRICS").as_deref() == Some("plain") {
            encore::lyrics::Lyrics::Plain(lines.iter().map(|l| (*l).to_owned()).collect())
        } else {
            let lrc: String = (0..30)
                .map(|i| format!("[01:{:02}.00]{}\n", 2 + i * 2, lines[i % lines.len()]))
                .collect();
            encore::lyrics::lrc::parse_lrc(&lrc)
        };
        let look = TextLook {
            font: env("FONT").map_or_else(Default::default, |entry| {
                resolve(&FontSpec::parse(&entry, None)).expect("display font")
            }),
            sizes: TextSizes {
                title: size("TITLE_SIZE"),
                artist: size("ARTIST_SIZE"),
                lyrics: size("LYRICS_SIZE"),
                clock: size("CLOCK_SIZE"),
            },
            up_next_font: load_up_next(env("UP_NEXT_FONT").as_deref(), None),
            up_next_size: size("UP_NEXT_SIZE"),
        };
        let mut player = PlayerState::snapshot(song, Duration::from_secs(95), PlayState::Playing);
        player.next = Some(next);

        let mut r = Renderer::new([w, h]).expect("renderer");
        look.install(r.ctx());
        let load = |name: &str| {
            env(name).map(|path| {
                let cover = image::open(path).expect("cover");
                crate::art::upload(r.ctx(), "x.flac", crate::art::cover_images(cover, None))
            })
        };
        let (cover, previous) = (load("COVER"), load("PREVIOUS_COVER"));
        let art = ArtView {
            current: cover.as_ref(),
            fade: if previous.is_some() { 0.5 } else { 1.0 },
            previous: previous.as_ref(),
            ..Default::default()
        };
        let now = chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2026, 3, 14, 12, 34, 0)
            .single()
            .expect("date");
        let mut pixels = Vec::new();
        for i in 0..45 {
            let px = r
                .render_frame(f64::from(i) / 30.0, 1.0 / 30.0, |ui| {
                    let view = View {
                        player: &player,
                        art,
                        next_cover: None,
                        show_clock: env("CAPTURE").is_none(),
                        lyrics_enabled: env("LYRICS").as_deref() != Some("off"),
                        lyrics: LyricsState::Found(Arc::new(lyrics.clone())),
                        singers: None,
                        notes: None,
                        notes_missing: false,
                        now,
                        capture: env("CAPTURE").is_some(),
                        motion: false,
                        artist_bg: false,
                        tint: env("TINT").is_some(),
                        skip_buttons: true,
                        lyrics_align: layout.lyrics_align,
                        lyrics_writing: LyricsWriting::Ahead,
                        lyrics_flow: match env("FLOW").as_deref() {
                            Some("classic") => LyricsFlow::Classic,
                            Some("scrolling") => LyricsFlow::Scrolling,
                            _ => LyricsFlow::Stacked,
                        },
                        sizes: look.sizes,
                        up_next_size: look.up_next_size,
                    };
                    (layout.draw)(ui, &view);
                })
                .expect("frame");
            pixels = px.to_vec();
        }
        image::RgbaImage::from_raw(w, h, pixels)
            .expect("image")
            .save(&out)
            .expect("save");
    }

    #[test]
    fn formats_time() {
        assert_eq!(fmt_time(Duration::from_secs(0)), "0:00");
        assert_eq!(fmt_time(Duration::from_secs(65)), "1:05");
        assert_eq!(fmt_time(Duration::from_millis(599_999)), "9:59");
        assert_eq!(fmt_time(Duration::from_secs(3600)), "60:00");
    }

    #[test]
    fn seeks_stay_within_the_song() {
        let s = Duration::from_secs;
        let ms = Duration::from_millis;
        // Forward stops short of the end, which would finish the song.
        assert_eq!(seek_target(s(197), SEEK_STEP, true, Some(s(200))), s(199));
        // Within the guard a step forward stays put rather than going back.
        assert_eq!(
            seek_target(ms(199_500), SEEK_STEP, true, Some(s(200))),
            ms(199_500)
        );
        assert_eq!(seek_target(s(2), SEEK_STEP, false, Some(s(200))), s(0));
        assert_eq!(seek_target(s(10), SEEK_STEP, false, None), s(5));
        assert_eq!(seek_target(s(10), SEEK_STEP, true, None), s(15));
        assert_eq!(seek_target(s(10), SYNC_STEP, false, None), s(7));
        assert_eq!(seek_target(s(10), SYNC_STEP, true, Some(s(200))), s(13));
        assert_eq!(clamp_seek(s(200), Some(s(200))), s(199));
        assert_eq!(clamp_seek(s(50), Some(s(200))), s(50));
        assert_eq!(clamp_seek(s(500), None), s(500));
        assert_eq!(clamp_seek(s(5), Some(ms(500))), s(0));
    }

    #[test]
    fn seeks_show_their_target_until_the_player_reports_it() {
        let ms = Duration::from_millis;
        // Paused: the target until the player is there.
        assert_eq!(
            pending_position(ms(10_000), false, ms(30_000), ms(50)),
            Some(ms(30_000))
        );
        assert_eq!(
            pending_position(ms(30_000), false, ms(30_000), ms(50)),
            None
        );
        // Playing: the target moves on with time.
        assert_eq!(
            pending_position(ms(10_000), true, ms(30_000), ms(200)),
            Some(ms(30_200))
        );
        assert_eq!(
            pending_position(ms(30_150), true, ms(30_000), ms(200)),
            None
        );
        // A seek the player never reports is let go.
        assert_eq!(
            pending_position(ms(10_000), false, ms(30_000), ms(1_500)),
            None
        );
    }

    #[test]
    fn cover_rect_fills_target() {
        let target = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let wide = cover_rect(Vec2::new(3000.0, 1000.0), target);
        assert_eq!(wide.height(), 1080.0);
        assert!(wide.width() >= 1920.0);
        assert!((wide.center() - target.center()).length() < 1e-3);

        let tall = cover_rect(Vec2::new(500.0, 1000.0), target);
        assert_eq!(tall.width(), 1920.0);
        assert!(tall.height() >= 1080.0);
    }
}
