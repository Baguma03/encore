//! Measures what the layouts cost and saves pictures of them, with invented songs and covers
//! made in code. Each test takes all of its input from here and from its variables, so two runs
//! draw the same frames. Run one at a time, optimised:
//!
//! `cargo test --release --locked --bin encore ui::bench::costs -- --ignored --exact --nocapture`

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use egui::epaint::Primitive;
use egui::{
    Color32, ColorImage, FontDefinitions, FontFamily, Pos2, RawInput, Rect, Vec2, ViewportId,
    ViewportInfo,
};
use encore::lyrics::{LyricLine, Lyrics, LyricsState};
use image::{DynamicImage, Rgb, RgbImage};

use super::fonts::{self, DisplayFont, FontSpec, DISPLAY_BOLD};
use super::scheme::Scheme;
use super::{install_fonts, ArtView, View};
use crate::art::{self, ArtTextures, Thumb, ART_FADE};
use crate::atlas::{self, Atlas};
use crate::config::{LyricsFlow, LyricsWriting};
use crate::export::render::Renderer;
use crate::gpu;
use crate::layout::Layout;
use crate::player::{Origin, PlayState, PlayerState, SongInfo};

const SIZE: [u32; 2] = [1920, 1080];
/// Side of the largest texture in [`costs`], which has no graphics device to ask.
const DEVICE_LIMIT: usize = 8192;
/// Seconds from one frame to the next after one that asked for the next at once, and after any
/// other while a song plays.
const IMMEDIATE_FRAME: f64 = 1.0 / 60.0;
const PLAYING_FRAME: f64 = 2.0 / 60.0;
/// The most seconds a frame comes early or late. On a perfectly regular clock animated font
/// sizes repeat, which hides how the font atlas grows.
const JITTER: f64 = 0.0007;
/// Frames at the start of a case that [`costs`] leaves out of its times, as they load the fonts.
const WARM_UP: usize = 3;

/// Seconds into a song when its first line begins, between two lines, and by how much more a line
/// comes late at most.
const FIRST_LINE: f64 = 2.0;
const LINE_GAP: f64 = 3.0;
const LINE_DELAY: f64 = 0.37;
/// Seconds by which lyrics that are [`Words::Late`] miss the end of the song, enough for no line
/// to be written ahead of its time before it.
const LATE: f64 = 10.0;
/// Lines a song has at least.
const MIN_LINES: usize = 60;
const WORDS: &[&str] = &[
    "quiet", "harbour", "lantern", "Moving", "over", "silver", "water", "tonight", "we", "keep",
    "falling", "back", "into", "Jungle", "zephyr", "quartz", "before", "the", "morning", "waves",
    "I", "know", "you", "hold", "my", "breath", "Every", "paper", "boat", "exits",
];

/// Lines of several lengths for [`stretch`]: an ordinary one, one that wraps, one in Japanese, a
/// very short one and another ordinary one.
const MIXED: &[&str] = &[
    "Paper boats are leaving the harbour",
    "Hold the lantern a little higher until every quiet window on the far shore has answered us",
    "静かな港に小さな舟を浮かべて夜明けを待つ",
    "Oh, hello",
    "Half of the morning is already ours",
];

#[derive(Clone, Copy, PartialEq)]
enum Words {
    Synced,
    /// Synced, with the first line only after the end of the time that is drawn.
    Late,
    Plain,
    Missing,
    /// Synced, the lines of [`MIXED`]: without the ones the bundled font cannot write if `false`.
    Mixed(bool),
}

/// A layout with the settings that change what it has to draw.
#[derive(Clone, Copy)]
struct Case {
    name: &'static str,
    layout: &'static str,
    flow: LyricsFlow,
    words: Words,
    motion: bool,
    notes_missing: bool,
}

const fn case(name: &'static str, layout: &'static str) -> Case {
    Case {
        name,
        layout,
        flow: LyricsFlow::Stacked,
        words: Words::Synced,
        motion: true,
        notes_missing: false,
    }
}

const CASES: &[Case] = &[
    case("encore-classic", "encore-classic"),
    Case {
        flow: LyricsFlow::Scrolling,
        ..case("encore-classic-scrolling", "encore-classic")
    },
    Case {
        flow: LyricsFlow::Classic,
        ..case("encore-classic-classic", "encore-classic")
    },
    case("blend", "blend"),
    case("classic", "classic"),
    case("vibrant", "vibrant"),
    Case {
        words: Words::Plain,
        ..case("vibrant-plain", "vibrant")
    },
    case("handwritten", "handwritten"),
    Case {
        motion: false,
        ..case("handwritten-still", "handwritten")
    },
    Case {
        words: Words::Late,
        ..case("handwritten-doodle", "handwritten")
    },
    Case {
        words: Words::Missing,
        notes_missing: true,
        ..case("handwritten-missing", "handwritten")
    },
];

/// The cases named in `ENCORE_BENCH_CASES`, or all of them.
fn chosen_cases() -> Vec<Case> {
    let Ok(names) = std::env::var("ENCORE_BENCH_CASES") else {
        return CASES.to_vec();
    };
    let find = |name: &str| {
        let found = CASES.iter().find(|case| case.name == name);
        *found.unwrap_or_else(|| {
            let known: Vec<_> = CASES.iter().map(|case| case.name).collect();
            panic!("no case {name:?}, only {}", known.join(", "))
        })
    };
    names.split(',').map(|name| find(name.trim())).collect()
}

/// A number from 0 to 1 that looks random, the same for the same `seed`.
fn noise(seed: u64) -> f64 {
    let mut x = seed.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// `count` words of a song, others for each `line`.
fn words(song: usize, line: usize, count: usize) -> String {
    let word = |k: usize| {
        let seed = ((song as u64) << 32) + ((line as u64) << 8) + k as u64;
        WORDS[(noise(seed) * WORDS.len() as f64) as usize]
    };
    (0..count).map(word).collect::<Vec<_>>().join(" ")
}

/// A line of the lyrics; now and then an empty one, as between verses.
fn line(song: usize, i: usize) -> String {
    if i % 12 == 7 {
        String::new()
    } else {
        words(song, i, 6 + i % 3)
    }
}

/// When line `i` of a song begins, in seconds.
fn line_time(song: usize, i: usize) -> f64 {
    let late = noise(((song as u64) << 32) + i as u64) * LINE_DELAY;
    FIRST_LINE + i as f64 * LINE_GAP + late
}

/// A song of `length` seconds; its file, title and artist are its own.
fn song_info(song: usize, length: f64) -> SongInfo {
    SongInfo {
        id: song as u32 + 1,
        file: format!("song-{song}.flac"),
        title: words(song, 1000, 4),
        artist: words(song, 1001, 2),
        album: words(song, 1002, 2),
        duration: Some(Duration::from_secs_f64(length)),
        origin: Origin::Mpd,
    }
}

fn lyrics(kind: Words, song: usize, length: f64) -> LyricsState {
    let count = MIN_LINES.max((length / LINE_GAP) as usize + 1);
    let synced = |delay: f64| {
        let line = |i| LyricLine {
            time: Duration::from_secs_f64(line_time(song, i) + delay),
            text: line(song, i),
        };
        Lyrics::Synced((0..count).map(line).collect())
    };
    LyricsState::Found(Arc::new(match kind {
        Words::Synced => synced(0.0),
        Words::Late => synced(length + LATE),
        Words::Plain => Lyrics::Plain((0..count).map(|i| line(song, i)).collect()),
        Words::Missing => return LyricsState::NotFound,
        Words::Mixed(all) => {
            let mixed: Vec<_> = MIXED.iter().filter(|text| all || text.is_ascii()).collect();
            let line = |i: usize| LyricLine {
                time: Duration::from_secs_f64(line_time(song, i)),
                text: mixed[i % mixed.len()].to_string(),
            };
            Lyrics::Synced((0..count).map(line).collect())
        }
    }))
}

/// Upright bands of the colours. Each is clearly wider than the next, so that the order of the
/// colours by area is never a tie, which `art::palette` would break at random.
fn bands([w, h]: [u32; 2], colours: [[u8; 3]; 4]) -> RgbImage {
    const ENDS: [f32; 3] = [0.46, 0.74, 0.9];
    RgbImage::from_fn(w, h, |x, y| {
        let across = x as f32 / w as f32;
        let band = ENDS.iter().filter(|end| across >= **end).count();
        let shade = 1.0 - 0.3 * y as f32 / h as f32;
        Rgb(colours[band].map(|c| (f32::from(c) * shade) as u8))
    })
}

/// The two covers that songs have in turn, and their artist images.
const COVERS: [[[u8; 3]; 4]; 2] = [
    [
        [36, 70, 168],
        [226, 120, 44],
        [60, 170, 120],
        [240, 220, 190],
    ],
    [[176, 40, 72], [70, 60, 140], [236, 190, 70], [30, 150, 170]],
];
const ARTISTS: [[[u8; 3]; 4]; 2] = [
    [[40, 110, 90], [190, 160, 90], [90, 40, 60], [220, 220, 210]],
    [
        [120, 80, 170],
        [40, 50, 80],
        [210, 130, 100],
        [240, 230, 160],
    ],
];

/// What a frame shows.
#[derive(Clone, Copy)]
struct Moment {
    song: usize,
    /// Seconds into the song.
    elapsed: f64,
    paused: bool,
    /// Whether the artist image is the background.
    artist: bool,
}

/// A case with everything its frames need, uploaded into one context.
struct Stage {
    case: Case,
    layout: Layout,
    /// Seconds each song lasts.
    length: f64,
    /// The art of the songs with an even and an odd number.
    art: [Option<ArtTextures>; 2],
    /// Seconds into the song from which its own art is there; until then that of the song before
    /// stays.
    art_from: f64,
    thumb: Thumb,
    song: usize,
    player: PlayerState,
    lyrics: LyricsState,
    now: chrono::DateTime<chrono::Local>,
}

impl Stage {
    /// Prepares songs of `length` seconds, with artist images if `artists`. The context needs its
    /// fonts already.
    fn new(ctx: &egui::Context, case: Case, length: f64, artists: bool) -> Self {
        let art = [0, 1].map(|i| {
            let cover = DynamicImage::ImageRgb8(bands([600, 600], COVERS[i]));
            let mut images = art::cover_images(cover, None);
            if artists {
                let image = bands(SIZE, ARTISTS[i]);
                let size = SIZE.map(|side| side as usize);
                let [r, g, b] = ARTISTS[i][0];
                images.artist_bg = Some(ColorImage::from_rgb(size, image.as_raw()));
                images.artist_brightness = 0.3;
                images.artist_scheme = Some(Scheme::from_art(Color32::from_rgb(r, g, b)));
            }
            Some(art::upload(ctx, &format!("cover-{i}"), images))
        });
        let thumb = ColorImage::from_rgb([192, 192], bands([192, 192], COVERS[1]).as_raw());
        let now = chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2026, 3, 14, 12, 34, 0);
        let mut stage = Self {
            case,
            layout: Layout::from_id(case.layout).expect("layout"),
            length,
            art,
            art_from: 0.0,
            thumb: art::upload_thumb(ctx, "", thumb),
            song: 0,
            player: PlayerState::default(),
            lyrics: LyricsState::NotFound,
            now: now.single().expect("date"),
        };
        stage.start(0);
        stage
    }

    fn start(&mut self, song: usize) {
        let next = song_info(song + 1, self.length);
        self.song = song;
        if let Some(art) = &mut self.art[song % 2] {
            art.song_file = song_info(song, self.length).file;
        }
        self.thumb.song_file.clone_from(&next.file);
        self.lyrics = lyrics(self.case.words, song, self.length);
    }

    /// Makes the next [`Stage::draw`] show `moment`.
    fn set(&mut self, moment: Moment) {
        if moment.song != self.song {
            self.start(moment.song);
        }
        let state = if moment.paused {
            PlayState::Paused
        } else {
            PlayState::Playing
        };
        let elapsed = Duration::from_secs_f64(moment.elapsed);
        self.player = PlayerState::snapshot(song_info(self.song, self.length), elapsed, state);
        self.player.next = Some(song_info(self.song + 1, self.length));
    }

    /// Draws a frame. Each song but the first begins with the cross-fade from the cover before.
    fn draw(&self, ui: &mut egui::Ui, artist: bool) {
        let since = self.player.elapsed().as_secs_f32() - self.art_from as f32;
        let (shown, fade) = if self.song == 0 {
            (self.song, 1.0)
        } else if since < 0.0 {
            (self.song + 1, 1.0)
        } else {
            (self.song, (since / ART_FADE.as_secs_f32()).min(1.0))
        };
        let view = View {
            player: &self.player,
            art: ArtView {
                current: self.art[shown % 2].as_ref(),
                previous: self.art[(shown + 1) % 2].as_ref().filter(|_| fade < 1.0),
                fade,
                artist_colours: artist && self.layout.artist_image,
                switch: None,
            },
            next_cover: Some(&self.thumb),
            show_clock: true,
            lyrics_enabled: true,
            lyrics: self.lyrics.clone(),
            singers: None,
            notes: None,
            notes_missing: self.case.notes_missing,
            now: self.now,
            capture: false,
            motion: self.case.motion,
            artist_bg: artist && self.layout.artist_image,
            tint: true,
            skip_buttons: true,
            lyrics_align: self.layout.lyrics_align,
            lyrics_flow: self.case.flow,
            lyrics_writing: LyricsWriting::Highlight,
            sizes: Default::default(),
            up_next_size: 1.0,
        };
        (self.layout.draw)(ui, &view);
    }
}

/// The time frames are drawn at.
#[derive(Default)]
struct Clock {
    time: f64,
    frames: u64,
    immediate: u64,
}

impl Clock {
    /// Moves on to the next frame after one that did or did not ask for it at once.
    fn advance(&mut self, immediate: bool) {
        self.frames += 1;
        self.immediate += u64::from(immediate);
        let step = if immediate {
            IMMEDIATE_FRAME
        } else {
            PLAYING_FRAME
        };
        self.time += step + JITTER * (2.0 * noise(self.frames) - 1.0);
    }

    fn summary(&self) -> String {
        format!(
            "{:4.1} fps, {:3.0}% immediate",
            self.frames as f64 / self.time,
            100.0 * self.immediate as f64 / self.frames as f64
        )
    }
}

/// How long [`costs`] and [`memory`] draw a case, and how many songs share that time.
struct Playback {
    seconds: f64,
    songs: usize,
}

impl Playback {
    fn from_env() -> Self {
        let var = |name: &str| std::env::var(name).ok();
        let seconds = var("ENCORE_BENCH_SECONDS").map_or(60.0, |v| v.parse().expect("seconds"));
        let songs = var("ENCORE_BENCH_SONGS").map_or(1, |v| v.parse().expect("songs"));
        assert!(seconds > 0.0 && songs > 0, "nothing to draw");
        Self { seconds, songs }
    }

    fn per_song(&self) -> f64 {
        self.seconds / self.songs as f64
    }

    /// Length of the songs, a little more than is played of them.
    fn length(&self) -> f64 {
        self.per_song() + 2.0
    }

    fn at(&self, time: f64) -> Moment {
        let song = ((time / self.per_song()) as usize).min(self.songs - 1);
        Moment {
            song,
            elapsed: (time - song as f64 * self.per_song()).max(0.0),
            paused: false,
            artist: false,
        }
    }
}

/// A [`Renderer`] that knows whether a frame asked for the next one at once.
struct Screen {
    renderer: Renderer,
    asked: Arc<AtomicBool>,
}

impl Screen {
    fn new() -> Self {
        let screen = Self {
            renderer: Renderer::new(SIZE).expect("renderer"),
            asked: Arc::default(),
        };
        screen.listen();
        screen
    }

    /// Starts over with a fresh context.
    fn reset(&mut self) {
        self.renderer.reset(SIZE).expect("reset");
        self.listen();
    }

    fn listen(&self) {
        let asked = self.asked.clone();
        let note = move |info: egui::RequestRepaintInfo| {
            if info.delay.is_zero() {
                asked.store(true, Ordering::Relaxed);
            }
        };
        self.renderer.ctx().set_request_repaint_callback(note);
    }

    /// Draws `moment` at `time`; returns the pixels and whether the next frame is due at once.
    fn draw(&mut self, stage: &mut Stage, moment: Moment, time: f64) -> (&[u8], bool) {
        self.asked.store(false, Ordering::Relaxed);
        stage.set(moment);
        let draw = |ui: &mut egui::Ui| stage.draw(ui, moment.artist);
        let frame = self
            .renderer
            .render_frame(time, IMMEDIATE_FRAME as f32, draw);
        (frame.expect("frame"), self.asked.load(Ordering::Relaxed))
    }
}

/// The input of a pass at `time`, with the font atlas set as in the app; without `reset` a new
/// song never empties it.
fn window_input(
    ctx: &egui::Context,
    atlas: &mut Atlas,
    stage: &Stage,
    time: f64,
    reset: bool,
) -> RawInput {
    let screen = Vec2::new(SIZE[0] as f32, SIZE[1] as f32);
    let viewport = ViewportInfo {
        native_pixels_per_point: Some(1.0),
        ..Default::default()
    };
    let mut input = RawInput {
        viewports: std::iter::once((ViewportId::ROOT, viewport)).collect(),
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen)),
        max_texture_side: Some(DEVICE_LIMIT),
        time: Some(time),
        predicted_dt: IMMEDIATE_FRAME as f32,
        ..Default::default()
    };
    let text = atlas::largest_text(&Default::default(), 1.0);
    let song = stage.player.current.as_ref().filter(|_| reset);
    let song = song.map(|song| song.file.as_str());
    let filled = atlas::filled(ctx);
    atlas.apply(&mut input, ctx.zoom_factor(), filled, text, song);
    input
}

/// Median, mean and 99th percentile of times in microseconds.
fn spread(mut times: Vec<f64>) -> String {
    if times.is_empty() {
        return "no frames".to_owned();
    }
    times.sort_by(f64::total_cmp);
    let count = times.len();
    let mean = times.iter().sum::<f64>() / count as f64;
    let (median, high) = (times[count / 2], times[count * 99 / 100]);
    format!("{median:5.0} median {mean:5.0} mean {high:6.0} p99")
}

/// Median of times in milliseconds.
fn middle(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times.get(times.len() / 2).copied().unwrap_or(0.0)
}

fn mib(bytes: usize) -> f64 {
    bytes as f64 / f64::from(1 << 20)
}

/// Prints what frames of the layouts cost the processor, one line per case: frames per second and
/// the share of them that asked for the next one at once, times in microseconds of the layout and
/// of the tessellation, the slowest frame of both together, the vertices of a frame on average,
/// the largest font atlas and how often it was cleared. The times leave out the first frames,
/// which load the fonts. Needs no GPU.
///
/// A second line tells what a song change and a full font atlas cost, in milliseconds of layout
/// and tessellation: the medians, over the new songs, of their first frame, of their second and
/// of the slower of the two, with the slowest of all, how many of the other frames cleared the
/// atlas and the longest of those, and the largest share of the atlas in use.
///
/// `ENCORE_BENCH_CASES` names the cases to draw, separated by commas (names in [`CASES`], all by
/// default), `ENCORE_BENCH_SECONDS` sets how long each plays (60 by default) and
/// `ENCORE_BENCH_SONGS` how many songs share that time (1 by default), each with a file, a title
/// and lyrics of its own. The font atlas has the size it has in the app, which also empties it for
/// a new song once it is filled beyond a share; `ENCORE_BENCH_RESET=off` leaves it as it is then.
///
/// The allocator has the settings of the app, here and in [`memory`].
#[test]
#[ignore = "a measurement"]
fn costs() {
    assert!(crate::give_back_large_blocks());
    let playback = Playback::from_env();
    let reset = std::env::var("ENCORE_BENCH_RESET").map_or(true, |v| v != "off");
    for case in chosen_cases() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let mut stage = Stage::new(&ctx, case, playback.length(), false);
        let mut clock = Clock::default();
        let (mut layout, mut tessellation, mut worst) = (Vec::new(), Vec::new(), 0.0f64);
        let (mut vertices, mut largest, mut clears) = (0, 0, 0);
        let mut atlas = Atlas::default();
        // Width and share in use of the font atlas after the last frame.
        let mut before = (0, 0.0);
        let mut fullest = 0.0f32;
        // Milliseconds of the first and the second frame of each song, and of the others that
        // cleared the atlas.
        let (mut starts, mut within) = (Vec::<Vec<f64>>::new(), Vec::new());
        let mut playing = None;
        while clock.time < playback.seconds {
            let moment = playback.at(clock.time);
            stage.set(moment);
            let input = window_input(&ctx, &mut atlas, &stage, clock.time, reset);
            let started = Instant::now();
            let mut output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| stage.draw(ui, moment.artist));
            });
            let laid_out = started.elapsed().as_secs_f64() * 1e6;
            output.textures_delta.clear();
            let started = Instant::now();
            let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
            let tessellated = started.elapsed().as_secs_f64() * 1e6;

            if clock.frames >= WARM_UP as u64 {
                layout.push(laid_out);
                tessellation.push(tessellated);
                worst = worst.max(laid_out + tessellated);
            }
            for primitive in &primitives {
                if let Primitive::Mesh(mesh) = &primitive.primitive {
                    vertices += mesh.vertices.len();
                }
            }
            let ([w, h], filled) = ctx.fonts(|f| (f.font_image_size(), f.font_atlas_fill_ratio()));
            largest = largest.max(w * h * 4);
            // Only clearing the atlas makes it emptier, and one of another width is a new one.
            let cleared = clock.frames > 0 && (w != before.0 || filled < before.1);
            clears += u32::from(cleared);
            before = (w, filled);
            fullest = fullest.max(filled);

            let took = (laid_out + tessellated) / 1e3;
            if playing.replace(moment.song) != Some(moment.song) {
                starts.push(Vec::new());
            }
            let start = starts.last_mut().expect("a song");
            if start.len() < 2 {
                start.push(took);
            } else if cleared {
                within.push(took);
            }
            clock.advance(
                output.viewport_output[&ViewportId::ROOT]
                    .repaint_delay
                    .is_zero(),
            );
        }
        println!(
            "{:<24} {} | layout {} | tessellation {} | worst {:5.1} ms | {:6} vertices | \
             atlas {:3.0} MiB, cleared {clears} times",
            case.name,
            clock.summary(),
            spread(layout),
            spread(tessellation),
            worst / 1e3,
            vertices as u64 / clock.frames,
            mib(largest),
        );
        // The first song starts with the fonts still to be loaded.
        let starts: Vec<_> = starts
            .into_iter()
            .skip(1)
            .filter(|s| s.len() == 2)
            .collect();
        let slower: Vec<_> = starts.iter().map(|s| s[0].max(s[1])).collect();
        println!(
            "{:<24} {} song changes: first frame {:.1} ms, second {:.1} ms, slower of the two \
             {:.1} ms, at most {:.1} ms | cleared within a song {} times, longest \
             {:.1} ms | atlas at most {:.0}% full",
            "",
            starts.len(),
            middle(starts.iter().map(|s| s[0]).collect()),
            middle(starts.iter().map(|s| s[1]).collect()),
            middle(slower.clone()),
            slower.into_iter().fold(0.0, f64::max),
            within.len(),
            within.iter().copied().fold(0.0, f64::max),
            100.0 * fullest,
        );
    }
}

/// Part of what [`frames`] draws: a song played from `start` on, or paused there.
struct Part {
    song: usize,
    /// Seconds into the song.
    start: f64,
    paused: bool,
    artist: bool,
    /// When to take pictures, in seconds since the start of the part.
    pictures: Vec<f64>,
}

/// Seconds the songs of [`frames`] last. The Up next card shows in the last tenth.
const PICTURE_SONG: f64 = 40.0;

/// What is drawn of a case, the pictures in the order of their numbers.
fn script(case: Case) -> Vec<Part> {
    let part = |song, start, pictures| Part {
        song,
        start,
        paused: false,
        artist: false,
        pictures,
    };
    let first = if case.words == Words::Synced {
        // The active line growing, halfway, almost done and at rest, and one several lines later.
        let begins = line_time(0, 2);
        [0.12, 0.22, 0.34, 1.7, 11.0].map(|after| begins + after)
    } else {
        // Drawings appear at 0.4 s and move six times a second: twice within one step, then later.
        [3.42, 3.52, 3.9, 5.6, 19.0]
    };
    vec![
        part(0, 0.0, first.to_vec()),
        // Halfway from the cover of the song before.
        part(1, 0.0, vec![ART_FADE.as_secs_f64() / 2.0]),
        Part {
            artist: true,
            ..part(1, 0.2, vec![4.5])
        },
        Part {
            paused: true,
            ..part(1, 6.0, vec![1.5])
        },
        // With the Up next card.
        part(1, PICTURE_SONG * 0.88, vec![2.6]),
    ]
}

/// Saves pictures of every case at 1920x1080 as `<case>-<n>.png` in the folder
/// `ENCORE_BENCH_FRAMES`, which is created if needed. For each case: 1 to 4 a line change, or
/// moments spread over the time where no synced lyrics are on the page, 5 long after it, 6 the
/// cross-fade from another cover, 7 the artist image, 8 paused and 9 the Up next card. Every run
/// gives the same files. The moments of the pictures do not depend on how often a layout asks for
/// frames.
#[test]
#[ignore = "needs a GPU"]
fn frames() {
    let folder = std::env::var_os("ENCORE_BENCH_FRAMES").expect("ENCORE_BENCH_FRAMES, a folder");
    let folder = PathBuf::from(folder);
    std::fs::create_dir_all(&folder).expect("folder");
    let mut screen = Screen::new();
    for &case in CASES {
        screen.reset();
        let mut stage = Stage::new(screen.renderer.ctx(), case, PICTURE_SONG, true);
        let mut clock = Clock::default();
        let mut number = 0;
        for part in script(case) {
            let begins = clock.time;
            for after in &part.pictures {
                let due = begins + after;
                loop {
                    // The clock stops at each picture.
                    clock.time = clock.time.min(due);
                    let time = clock.time;
                    let played = if part.paused { 0.0 } else { time - begins };
                    let moment = Moment {
                        song: part.song,
                        elapsed: part.start + played,
                        paused: part.paused,
                        artist: part.artist,
                    };
                    let (pixels, immediate) = screen.draw(&mut stage, moment, time);
                    if time >= due {
                        number += 1;
                        save(&folder.join(format!("{}-{number}.png", case.name)), pixels);
                    }
                    clock.advance(immediate);
                    if time >= due {
                        break;
                    }
                }
            }
        }
        println!("{:<24} {number} pictures", case.name);
    }
}

/// Seconds that [`stretch`] draws before its first picture, for the animations to settle.
const LEAD: f64 = 2.0;

/// Saves every frame of a stretch of a song at 60 frames per second, at 1920x1080, as
/// `<case>-<n>.png` in the folder `ENCORE_BENCH_FRAMES`, which is created if needed. The lyrics
/// have short and long lines, some of which wrap. Every run gives the same files.
///
/// `ENCORE_BENCH_CASES` names the cases, as for [`costs`], `ENCORE_BENCH_FROM` sets where in the
/// song the stretch begins (0 by default) and `ENCORE_BENCH_SECONDS` how long it is (10 by
/// default). `ENCORE_BENCH_FONT` is an entry of the display font list, a font that writes what the
/// bundled one lacks; without it the line in Japanese is left out.
#[test]
#[ignore = "needs a GPU"]
fn stretch() {
    let folder = std::env::var_os("ENCORE_BENCH_FRAMES").expect("ENCORE_BENCH_FRAMES, a folder");
    let folder = PathBuf::from(folder);
    std::fs::create_dir_all(&folder).expect("folder");
    let seconds = |name: &str, default: f64| {
        std::env::var(name).map_or(default, |value| value.parse().expect("seconds"))
    };
    let from = seconds("ENCORE_BENCH_FROM", 0.0);
    let count = (seconds("ENCORE_BENCH_SECONDS", 10.0) / IMMEDIATE_FRAME).round() as usize;
    let lead = (from.min(LEAD) / IMMEDIATE_FRAME).round() as usize;
    let fonts = mixed_fonts();
    let words = Words::Mixed(fonts.is_some());
    let mut screen = Screen::new();
    for case in chosen_cases() {
        screen.reset();
        if let Some(fonts) = &fonts {
            screen.renderer.ctx().set_fonts(fonts.clone());
        }
        let length = from + count as f64 * IMMEDIATE_FRAME + LATE;
        let mut stage = Stage::new(screen.renderer.ctx(), Case { words, ..case }, length, false);
        for frame in 0..lead + count {
            let time = frame as f64 * IMMEDIATE_FRAME;
            let moment = Moment {
                song: 0,
                elapsed: from + time - lead as f64 * IMMEDIATE_FRAME,
                paused: false,
                artist: false,
            };
            let (pixels, _) = screen.draw(&mut stage, moment, time);
            if let Some(number) = frame.checked_sub(lead) {
                let name = format!("{}-{number:04}.png", case.name);
                save(&folder.join(name), pixels);
            }
        }
        println!("{:<24} {count} pictures", case.name);
    }
}

/// The app's fonts with the one named in `ENCORE_BENCH_FONT` behind the bundled display font.
fn mixed_fonts() -> Option<FontDefinitions> {
    const EXTRA: &str = "extra";
    let entry = std::env::var("ENCORE_BENCH_FONT").ok()?;
    let extra = fonts::resolve(&FontSpec::parse(&entry, None)).expect("ENCORE_BENCH_FONT");
    let bold = fonts::definitions(&extra, None)
        .font_data
        .remove(DISPLAY_BOLD);
    let mut fonts = fonts::definitions(&DisplayFont::bundled(), None);
    fonts
        .font_data
        .insert(EXTRA.to_owned(), bold.expect("a bold face"));
    let family = FontFamily::Name(DISPLAY_BOLD.into());
    let chain = fonts.families.get_mut(&family).expect("the display font");
    chain.insert(1, EXTRA.to_owned());
    Some(fonts)
}

fn save(path: &Path, pixels: &[u8]) {
    let [w, h] = SIZE;
    image::save_buffer(path, pixels, w, h, image::ColorType::Rgba8).expect("save");
}

/// Prints the memory of the process after each case has been drawn off-screen: its proportional
/// set size, swap and private memory, the largest total a GPU driver lists for it, its threads,
/// and whether the Gallium driver is loaded. The figures include what earlier cases have left
/// behind, so compare runs with the same cases. The font atlas has the size it has in an export,
/// where a new song does not empty it.
///
/// Takes `ENCORE_BENCH_CASES`, `ENCORE_BENCH_SECONDS` and `ENCORE_BENCH_SONGS`, as [`costs`]
/// does.
#[test]
#[ignore = "needs a GPU"]
fn memory() {
    assert!(crate::give_back_large_blocks());
    let playback = Playback::from_env();
    let mut screen = Screen::new();
    println!("drawn by {}", screen.renderer.adapter_name());
    for case in chosen_cases() {
        screen.reset();
        let mut stage = Stage::new(screen.renderer.ctx(), case, playback.length(), false);
        let mut clock = Clock::default();
        while clock.time < playback.seconds {
            let moment = playback.at(clock.time);
            let (_, immediate) = screen.draw(&mut stage, moment, clock.time);
            clock.advance(immediate);
        }
        println!("{:<24} {} | {}", case.name, clock.summary(), usage());
    }
}

/// The graphics side of the window without a window: a device with the settings of
/// [`gpu::window_configuration`], egui's renderer and a picture to draw to.
struct Canvas {
    device: wgpu::Device,
    queue: wgpu::Queue,
    egui: egui_wgpu::Renderer,
    view: wgpu::TextureView,
}

impl Canvas {
    fn new() -> Self {
        let attempt = gpu::attempts()[0];
        let egui_wgpu::WgpuSetup::CreateNew(setup) = gpu::window_configuration(attempt).wgpu_setup
        else {
            panic!("the window opens its own device");
        };
        let instance = wgpu::Instance::new(setup.instance_descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: setup.power_preference,
            ..Default::default()
        }))
        .expect("adapter");
        let mut descriptor = (setup.device_descriptor)(&adapter);
        if let Ok(blocks) = std::env::var("ENCORE_BENCH_BLOCKS") {
            let (least, most) = blocks
                .split_once('-')
                .expect("ENCORE_BENCH_BLOCKS, as 8-64");
            let size = |mib: &str| mib.parse::<u64>().expect("MiB") << 20;
            descriptor.memory_hints = wgpu::MemoryHints::Manual {
                suballocated_device_memory_block_size: size(least)..size(most),
            };
        }
        println!(
            "{:?} {:?}",
            adapter.get_info().name,
            descriptor.memory_hints
        );
        let (device, queue) =
            pollster::block_on(adapter.request_device(&descriptor)).expect("device");
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: SIZE[0],
                height: SIZE[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        Self {
            egui: egui_wgpu::Renderer::new(&device, format, Default::default()),
            view: target.create_view(&Default::default()),
            device,
            queue,
        }
    }

    /// Draws what a pass of egui gave, in the order of eframe, and adds to `steps` how long each
    /// step took, in milliseconds. The last one is the wait for the graphics card.
    fn paint(
        &mut self,
        ctx: &egui::Context,
        mut textures: egui::TexturesDelta,
        primitives: &[egui::ClippedPrimitive],
        steps: &mut Vec<(String, f64)>,
    ) {
        let mut lap = Instant::now();
        let mut step = |name: String| {
            steps.push((name, lap.elapsed().as_secs_f64() * 1e3));
            lap = Instant::now();
        };
        for (id, deltas) in textures.set.drain() {
            for delta in &deltas {
                self.egui
                    .update_texture(&self.device, &self.queue, id, delta);
                let name = ctx
                    .tex_manager()
                    .read()
                    .meta(id)
                    .map(|meta| meta.name.clone());
                let name = name.unwrap_or_default();
                let kind = name.split(':').next().unwrap_or_default();
                let [w, h] = delta.image.size();
                let part = if delta.pos.is_some() { " part" } else { "" };
                step(format!("{kind}{part} {w}x{h}"));
            }
        }
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: SIZE,
            pixels_per_point: 1.0,
        };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut commands =
            self.egui
                .update_buffers(&self.device, &self.queue, &mut encoder, primitives, &screen);
        step("buffers".to_owned());
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            self.egui.render(&mut pass, primitives, &screen);
        }
        commands.push(encoder.finish());
        step("encode".to_owned());
        self.queue.submit(commands);
        step("submit".to_owned());
        for id in textures.free.drain() {
            self.egui.free_texture(&id);
        }
        step("free".to_owned());
        let waited = self.device.poll(wgpu::PollType::wait_indefinitely());
        waited.expect("wait");
        step("card".to_owned());
    }
}

/// Encoded covers of the size many files have, larger than what is shown, with some grain, as
/// smooth pictures decode faster.
fn encoded_cover(song: usize) -> Vec<u8> {
    let mut cover = bands([1400, 1400], COVERS[song % 2]);
    for (i, px) in cover.pixels_mut().enumerate() {
        let grain = (noise((i + song * 7919) as u64) * 24.0) as u8;
        px.0 = px.0.map(|c| c.saturating_add(grain));
    }
    let mut bytes = std::io::Cursor::new(Vec::new());
    let encoded = cover.write_to(&mut bytes, image::ImageFormat::Jpeg);
    encoded.expect("cover");
    bytes.into_inner()
}

/// What the loader of [`changes`] hands over: the art of a song, or the thumbnail of the next.
enum Ready {
    Art(usize, Box<art::ArtImages>),
    Thumb(ColorImage),
}

/// Loads the art of the songs it is asked for on a thread of its own, as the app does.
fn start_loader(songs: usize) -> (mpsc::Sender<usize>, mpsc::Receiver<Ready>) {
    let covers: Vec<_> = (0..songs + 1).map(encoded_cover).collect();
    let (ask, asked) = mpsc::channel::<usize>();
    let (give, ready) = mpsc::channel();
    std::thread::spawn(move || {
        let decode = |song: usize| image::load_from_memory(&covers[song]).expect("cover");
        for song in asked {
            let images = art::cover_images(decode(song), None);
            let _ = give.send(Ready::Art(song, Box::new(images)));
            let small = decode(song + 1).thumbnail(192, 192).to_rgb8();
            let size = [small.width() as usize, small.height() as usize];
            let _ = give.send(Ready::Thumb(ColorImage::from_rgb(size, small.as_raw())));
        }
    });
    (ask, ready)
}

/// Seconds after a song change in which [`changes`] looks for its longest frame. The art comes
/// within them.
const CHANGE: f64 = 1.0;

/// A frame of [`changes`].
struct Timed {
    song: usize,
    elapsed: f64,
    /// Milliseconds of each step.
    steps: Vec<(String, f64)>,
    /// MiB the driver lists for the process after the frame.
    card: f64,
    /// Share of the font atlas in use after the frame.
    filled: f32,
}

impl Timed {
    fn total(&self) -> f64 {
        self.steps.iter().map(|(_, took)| took).sum()
    }
}

impl std::fmt::Display for Timed {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let (elapsed, total) = (self.elapsed, self.total());
        let (card, filled) = (self.card, 100.0 * self.filled);
        write!(
            f,
            "{total:6.1} ms at {elapsed:5.3} s, {card:4.0} MiB, atlas {filled:.0}% full:"
        )?;
        for (name, took) in self.steps.iter().filter(|(_, took)| *took >= 0.3) {
            write!(f, " {name} {took:.1},")?;
        }
        Ok(())
    }
}

/// Prints what song changes cost with the graphics side, which [`costs`] leaves out. Frames come
/// at the pace of the window, as a processor that rests between them runs slower than one that
/// draws them in a row, and art is decoded on another thread and uploaded when it is ready.
///
/// One line per case for the frames outside changes, and one per new song: the longest of its
/// first three frames, then the longest within [`CHANGE`] seconds with its steps in milliseconds.
/// Those are the layout, the tessellation, each texture by its kind and size, the vertex buffers,
/// the commands, handing them to the driver, freeing textures and the wait for the graphics card,
/// and only those of 0.3 ms or more are listed. A window does not wait for the card, so there the
/// frame can take less than the sum.
///
/// Takes `ENCORE_BENCH_CASES`, `ENCORE_BENCH_SECONDS`, `ENCORE_BENCH_SONGS` and
/// `ENCORE_BENCH_RESET`, as [`costs`] does. `ENCORE_BENCH_COVERS=off` shows the same two covers
/// all the time, `ENCORE_BENCH_BLOCKS` sets the smallest and the largest block of graphics memory
/// in MiB (as `128-256`), and `ENCORE_BENCH_TRACE=on` lists more of the frames after a change:
/// those over 8 ms and those with an upload.
#[test]
#[ignore = "needs a GPU"]
fn changes() {
    assert!(crate::give_back_large_blocks());
    let playback = Playback::from_env();
    let on = |name: &str| std::env::var(name).map_or(true, |v| v != "off");
    let (reset, covers) = (on("ENCORE_BENCH_RESET"), on("ENCORE_BENCH_COVERS"));
    let trace = std::env::var("ENCORE_BENCH_TRACE").is_ok_and(|v| v == "on");
    let mut canvas = Canvas::new();
    for case in chosen_cases() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let mut stage = Stage::new(&ctx, case, playback.length(), false);
        let (ask, ready) = start_loader(playback.songs);
        let mut atlas = Atlas::default();
        let mut frames = Vec::<Timed>::new();
        let mut playing = 0;
        let begun = Instant::now();
        let mut due = begun;
        while begun.elapsed().as_secs_f64() < playback.seconds {
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            let started = Instant::now();
            let time = begun.elapsed().as_secs_f64();
            let moment = playback.at(time);
            if covers {
                if moment.song != playing {
                    playing = moment.song;
                    stage.art_from = f64::INFINITY;
                    ask.send(playing).expect("loader");
                }
                for loaded in ready.try_iter() {
                    match loaded {
                        Ready::Art(song, images) => {
                            let file = song_info(song, playback.length()).file;
                            stage.art[song % 2] = Some(art::upload(&ctx, &file, *images));
                            stage.art_from = moment.elapsed;
                        }
                        Ready::Thumb(image) => stage.thumb = art::upload_thumb(&ctx, "", image),
                    }
                }
                let faded = moment.elapsed - stage.art_from >= ART_FADE.as_secs_f64();
                if playing > 0 && faded {
                    stage.art[(playing + 1) % 2] = None;
                }
            }
            stage.set(moment);
            let input = window_input(&ctx, &mut atlas, &stage, time, reset);
            let mut output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| stage.draw(ui, false));
            });
            let mut steps = vec![("layout".to_owned(), started.elapsed().as_secs_f64() * 1e3)];
            let lap = Instant::now();
            let textures = std::mem::take(&mut output.textures_delta);
            let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
            steps.push(("tessellation".to_owned(), lap.elapsed().as_secs_f64() * 1e3));
            canvas.paint(&ctx, textures, &primitives, &mut steps);
            frames.push(Timed {
                song: moment.song,
                elapsed: moment.elapsed,
                steps,
                card: card_memory(),
                filled: ctx.fonts(|f| f.font_atlas_fill_ratio()),
            });
            let delay = output.viewport_output[&ViewportId::ROOT].repaint_delay;
            let step = if delay.is_zero() {
                IMMEDIATE_FRAME
            } else {
                PLAYING_FRAME
            };
            due = (started + Duration::from_secs_f64(step)).max(Instant::now());
        }
        let longest = |frames: &[&Timed]| frames.iter().map(|f| f.total()).fold(0.0, f64::max);
        let settled: Vec<_> = frames.iter().filter(|f| f.elapsed > CHANGE).collect();
        println!(
            "{:<24} {} frames outside changes: {} us, longest {:.1} ms",
            case.name,
            settled.len(),
            spread(settled.iter().map(|f| f.total() * 1e3).collect()),
            longest(&settled)
        );
        for song in 1..playback.songs {
            let of: Vec<_> = frames.iter().filter(|f| f.song == song).collect();
            let near: Vec<_> = of.iter().copied().filter(|f| f.elapsed < CHANGE).collect();
            let worst = near.iter().max_by(|a, b| a.total().total_cmp(&b.total()));
            println!(
                "{:<24} song {song}: first three {:5.1} | {}",
                "",
                longest(&of[..3]),
                worst.expect("a frame")
            );
            if trace {
                near.iter()
                    .filter(|f| {
                        f.total() > 8.0 || f.steps.iter().any(|(name, _)| name.contains('x'))
                    })
                    .for_each(|f| println!("    {f}"));
            }
        }
    }
}

/// The largest total a GPU driver lists for this process, in MiB.
fn card_memory() -> f64 {
    let largest = std::fs::read_dir("/proc/self/fdinfo")
        .expect("proc")
        // The folder's own descriptor is closed by the time it is read.
        .filter_map(|entry| std::fs::read_to_string(entry.ok()?.path()).ok())
        .flat_map(|info| {
            let totals = info.lines().filter(|line| line.starts_with("drm-total-"));
            totals.filter_map(bytes).collect::<Vec<_>>()
        })
        .max();
    mib(largest.unwrap_or(0))
}

/// Bytes in a line of a `/proc` file such as `Pss:   12 kB`; without a unit they are bytes.
fn bytes(line: &str) -> Option<usize> {
    let mut parts = line.split_once(':')?.1.split_whitespace();
    let number: usize = parts.next()?.parse().ok()?;
    let unit = match parts.next() {
        None => 1,
        Some("kB" | "KiB") => 1 << 10,
        Some("MiB") => 1 << 20,
        Some(_) => return None,
    };
    Some(number * unit)
}

/// The memory, threads and driver of this process.
fn usage() -> String {
    let read = |name: &str| std::fs::read_to_string(format!("/proc/self/{name}")).expect("proc");
    let rollup = read("smaps_rollup");
    let sum = |keys: &[&str]| {
        let lines = rollup.lines().filter(|line| {
            line.split(':')
                .next()
                .is_some_and(|key| keys.contains(&key))
        });
        mib(lines.filter_map(bytes).sum())
    };
    let threads = std::fs::read_dir("/proc/self/task").expect("proc").count();
    let gallium = if read("maps").contains("libgallium") {
        "loaded"
    } else {
        "not loaded"
    };
    format!(
        "Pss {:4.0} MiB, swap {:4.0} MiB, private {:4.0} MiB, GPU {:4.0} MiB, {threads} threads, \
         libgallium {gallium}",
        sum(&["Pss"]),
        sum(&["Swap"]),
        sum(&["Private_Clean", "Private_Dirty"]),
        card_memory(),
    )
}
