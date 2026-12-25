use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use egui::{Color32, ColorImage, TextureHandle, TextureOptions};
use image::imageops::{self, FilterType};
use image::{DynamicImage, RgbaImage};
use log::{debug, warn};

use base64::Engine;
use percent_encoding::percent_decode_str;

use encore::artists::{first_artist, ArtistConfig, ArtistFetcher, Fetched};

use crate::config::Config;
use crate::player::{file_url_path, Origin, SongInfo};
use crate::ui::scheme::Scheme;

const COVER_MAX: u32 = 1024;
/// Largest cover downloaded from an MPRIS player's `http(s)://` art URL.
const ART_DOWNLOAD_MAX: u64 = 20 * 1024 * 1024;
/// Longer side of the next song's cover thumbnail.
const THUMB_MAX: u32 = 192;
/// Size of the grey picture that stands for a cover that a song does not have.
pub const NO_COVER: [usize; 2] = [1, 1];
/// Longer side of the small copy of a cover.
const SMALL_COVER: u32 = 96;
/// Longer side of the artist image, and the largest side of any picture loaded as a texture.
/// The narrow glyph atlas is kept at least this large (`src/atlas.rs`), as egui panics on a
/// picture larger than its texture limit.
pub(crate) const ARTIST_BG_MAX: u32 = 2560;
const BACKDROP_SMALL: u32 = 64;
const BACKDROP_LARGE: u32 = 256;
const BACKDROP_BLUR_SIGMA: f32 = 7.0;
const BACKDROP_BRIGHTNESS: f32 = 0.55;
const MOTION_BLUR_SIGMA: f32 = 2.0;
const MOTION_SATURATION: f32 = 1.45;
/// Side of the colour field; its colours change slowly enough to be enlarged to any screen.
const FIELD_SIZE: u32 = 128;
/// Blur of the colour field relative to its side.
const FIELD_BLUR_SIGMA: f32 = 0.12;
/// Mirrored border the field is blurred with, relative to its side.
const FIELD_BORDER: f32 = 0.36;
const FIELD_SATURATION: f32 = 1.25;
/// Mean and lowest luma from which a field stays bright behind dark text.
const FIELD_LIGHT_MEAN: f32 = 165.0;
const FIELD_LIGHT_LOW: f32 = 120.0;
/// Mean and highest luma a field is darkened to behind light text.
const FIELD_DARK_MEAN: f32 = 88.0;
const FIELD_DARK_HIGH: f32 = 135.0;
const DOMINANT_SATURATION: f32 = 1.25;
const PALETTE_SAMPLE: u32 = 32;
const PALETTE_SIZE: usize = 5;
/// Colours with less saturation or value than this count as grey.
const GREY_SATURATION: f32 = 0.18;
const GREY_VALUE: f32 = 0.12;
/// Smallest share of the cover a palette colour must cover, unless nothing else qualifies.
const PALETTE_MIN_SHARE: f32 = 0.01;
/// Smallest RGB distance between two palette colours.
const PALETTE_MIN_DISTANCE: f32 = 64.0;

/// Length of the cross-fade between the previous and current art.
pub const ART_FADE: Duration = Duration::from_millis(400);

#[derive(Clone)]
pub struct ArtTextures {
    pub song_file: String,
    pub cover: TextureHandle,
    /// The cover for places so small that the full one would look rough.
    pub small: TextureHandle,
    pub backdrop: TextureHandle,
    /// Soft, full-brightness copy of the cover for the animated backdrop.
    pub motion: TextureHandle,
    /// The colour field around the cover in the Blend layout: a heavily blurred, slightly more
    /// saturated square crop of the cover that continues past its edges when mirrored.
    pub field: TextureHandle,
    pub field_tone: Tone,
    pub artist_bg: Option<TextureHandle>,
    /// Mean relative luminance of the artist image, `0.0..=1.0`; 0.5 without one.
    pub artist_brightness: f32,
    /// Colours adapted to the artist image, present together with `artist_bg`.
    pub artist_scheme: Option<Scheme>,
    pub dominant: Color32,
    /// Distinct vivid colours of the cover, most prominent first; never empty.
    pub palette: Vec<Color32>,
    /// Mean relative luminance of the cover, `0.0..=1.0`.
    pub brightness: f32,
    /// Colours adapted to the cover.
    pub scheme: Scheme,
}

/// Decoded images for one song, ready to upload as textures.
#[derive(Clone)]
pub struct ArtImages {
    pub cover: ColorImage,
    /// The cover for places so small that the full one would look rough.
    pub small: ColorImage,
    /// Blurred, darkened small copy of the cover.
    pub backdrop: ColorImage,
    /// Blurred, slightly more saturated square crop of the cover at full brightness.
    pub motion: ColorImage,
    /// The colour field around the cover in the Blend layout: a heavily blurred, slightly more
    /// saturated square crop of the cover that continues past its edges when mirrored.
    pub field: ColorImage,
    pub field_tone: Tone,
    pub artist_bg: Option<ColorImage>,
    /// Mean relative luminance of the artist image, `0.0..=1.0`; 0.5 without one.
    pub artist_brightness: f32,
    /// Colours adapted to the artist image, present together with `artist_bg`.
    pub artist_scheme: Option<Scheme>,
    pub dominant: Color32,
    /// Distinct vivid colours of the cover, most prominent first; never empty.
    pub palette: Vec<Color32>,
    /// Mean relative luminance of the cover, `0.0..=1.0`.
    pub brightness: f32,
    /// Colours adapted to the cover.
    pub scheme: Scheme,
}

/// How text goes over a colour field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    /// The field is bright enough for dark text.
    pub light: bool,
    /// Brightness the field is scaled to behind light text; 1.0 on a light field.
    pub dim: f32,
}

impl Default for Tone {
    fn default() -> Self {
        Self {
            light: false,
            dim: 1.0,
        }
    }
}

impl Tone {
    /// The tone of a field whose luma, in `0.0..=255.0`, is `mean` on average and between `low`
    /// and `high` everywhere.
    fn of(mean: f32, low: f32, high: f32) -> Self {
        let light = mean > FIELD_LIGHT_MEAN && low > FIELD_LIGHT_LOW;
        let dim = if light {
            1.0
        } else {
            (FIELD_DARK_MEAN / mean.max(1.0))
                .min(FIELD_DARK_HIGH / high.max(1.0))
                .min(1.0)
        };
        Self { light, dim }
    }
}

impl ArtTextures {
    /// The album colours: the artist image's when `artist_bg` is on and the song has an
    /// artist image, which is then the background, else the cover's.
    pub fn colours(&self, artist_bg: bool) -> Scheme {
        pick_scheme(self.scheme, self.artist_scheme, artist_bg)
    }
}

/// The colours of the image behind the layout: `artist`, the artist image's colours, when the
/// artist background is on and the image exists, else `cover`.
pub fn pick_scheme(cover: Scheme, artist: Option<Scheme>, artist_bg: bool) -> Scheme {
    match artist {
        Some(artist) if artist_bg => artist,
        _ => cover,
    }
}

/// An artist image decoded for display, with what is derived from it.
pub struct ArtistImage {
    image: ColorImage,
    /// Mean relative luminance, `0.0..=1.0`.
    brightness: f32,
    /// Colours adapted to the image, as [`ArtImages::scheme`] is to the cover.
    scheme: Scheme,
}

/// Small cover of the song queued after the current one.
pub struct Thumb {
    pub song_file: String,
    pub texture: TextureHandle,
}

/// Cover of a song beside the playing one, cut to a square.
pub struct Cover {
    key: ArtKey,
    /// A single pixel for a song that has none.
    pub texture: TextureHandle,
    /// The side in pixels that it was loaded for, or 0 for the texture that the song had while it
    /// played, which stands in until its own is loaded.
    side: u32,
}

impl Cover {
    pub fn is_of(&self, song: &SongInfo) -> bool {
        self.key.0 == song.file && self.key.1 == song.origin
    }

    /// Whether it is sharp at `side` pixels, and not much larger.
    fn suits(&self, side: u32) -> bool {
        self.side >= side && self.side <= 2 * side
    }
}

enum Request {
    Art(SongInfo),
    Thumb(SongInfo),
    /// The cover of a song beside the playing one, for a square with this side in pixels.
    Cover(SongInfo, u32),
    /// Reload only the artist image of the song with this art, for an image downloaded after
    /// its art was loaded.
    Artist(ArtKey, String),
}

/// What identifies a song's art: its file, and for an MPRIS player the art URL, which players
/// may send after the rest of the track's metadata.
type ArtKey = (String, Origin);

fn art_key(song: &SongInfo) -> ArtKey {
    (song.file.clone(), song.origin.clone())
}

enum Loaded {
    Art(ArtKey, Box<ArtImages>),
    Thumb(ArtKey, ColorImage),
    Cover(ArtKey, u32, ColorImage),
    Artist(ArtKey, Option<Box<ArtistImage>>),
}

/// Loads album art, artist backgrounds, the next song's cover and those of the songs beside the
/// playing one on a worker thread; textures are created on the UI thread. Artist images missing
/// locally are looked up online on a separate thread, see [`ArtistFetcher`].
pub struct ArtLoader {
    tx: mpsc::Sender<Request>,
    rx: mpsc::Receiver<Loaded>,
    requested: RefCell<Option<ArtKey>>,
    /// Artist tag of the song in `requested`.
    requested_artist: RefCell<String>,
    /// Online artist image lookups; `None` when they are turned off.
    artists: Option<ArtistFetcher>,
    requested_thumb: RefCell<Option<ArtKey>>,
    art: CrossFade<ArtTextures>,
    thumb: Option<Thumb>,
    covers: Vec<Cover>,
    /// The cover being loaded for `covers`, one at a time.
    requested_cover: Option<ArtKey>,
}

/// What is shown, with what it replaced kept while the cross-fade between them runs.
struct CrossFade<T> {
    current: Option<T>,
    previous: Option<T>,
    changed_at: Option<Instant>,
}

impl<T> CrossFade<T> {
    fn new() -> Self {
        Self {
            current: None,
            previous: None,
            changed_at: None,
        }
    }

    /// Shows `next` from `now` on, fading from what was shown until then.
    fn show(&mut self, next: T, now: Instant) {
        self.previous = self.current.replace(next);
        self.changed_at = Some(now);
    }

    /// Drops the previous one once the cross-fade is over.
    fn settle(&mut self, now: Instant) {
        if self
            .changed_at
            .is_some_and(|at| now.saturating_duration_since(at) >= ART_FADE)
        {
            self.previous = None;
        }
    }

    /// Opacity of the current one over the previous; 1.0 without a previous one.
    fn fade(&self, now: Instant) -> f32 {
        match self.changed_at {
            Some(at) if self.previous.is_some() => {
                let elapsed = now.saturating_duration_since(at);
                (elapsed.as_secs_f32() / ART_FADE.as_secs_f32()).min(1.0)
            }
            _ => 1.0,
        }
    }
}

/// The most recent request of each kind, which is all that matters after rapid skips, in the
/// order they are served: a song's art comes before the next thumbnail, whose cover replaces the
/// bytes kept for it, and the covers beside it come last.
fn latest_of_each(requests: impl Iterator<Item = Request>) -> impl Iterator<Item = Request> {
    let (mut art, mut thumb, mut cover, mut artist) = (None, None, None, None);
    for req in requests {
        match req {
            Request::Art(_) => art = Some(req),
            Request::Thumb(_) => thumb = Some(req),
            Request::Cover(..) => cover = Some(req),
            Request::Artist(..) => artist = Some(req),
        }
    }
    [art, artist, thumb, cover].into_iter().flatten()
}

impl ArtLoader {
    pub fn new(cfg: &Config, on_ready: Box<dyn Fn() + Send + Sync>) -> Self {
        let on_ready: Arc<dyn Fn() + Send + Sync> = Arc::from(on_ready);
        let artists = cfg.artists_online.then(|| {
            let on_ready = Arc::clone(&on_ready);
            ArtistFetcher::new(ArtistConfig::standard(true), Box::new(move || on_ready()))
        });
        let (req_tx, req_rx) = mpsc::channel::<Request>();
        let (res_tx, res_rx) = mpsc::channel();

        let mut worker = Worker::new(cfg);
        let spawned = thread::Builder::new()
            .name("art-loader".into())
            .spawn(move || {
                while let Ok(req) = req_rx.recv() {
                    for req in latest_of_each(std::iter::once(req).chain(req_rx.try_iter())) {
                        let loaded = match req {
                            Request::Art(song) => {
                                let images = worker.load(&song);
                                debug!("art ready for {}", song.file);
                                Loaded::Art(art_key(&song), Box::new(images))
                            }
                            Request::Thumb(song) => {
                                let image = worker.thumb(&song);
                                Loaded::Thumb(art_key(&song), image)
                            }
                            Request::Cover(song, side) => {
                                let image = worker.beside(&song, side);
                                Loaded::Cover(art_key(&song), side, image)
                            }
                            Request::Artist(key, artist) => {
                                Loaded::Artist(key, artist_image(&artist).map(Box::new))
                            }
                        };
                        if res_tx.send(loaded).is_err() {
                            return;
                        }
                        on_ready();
                    }
                }
            });
        if let Err(e) = spawned {
            warn!("failed to start art loader thread: {e}");
        }

        Self {
            tx: req_tx,
            rx: res_rx,
            requested: RefCell::new(None),
            requested_artist: RefCell::new(String::new()),
            artists,
            requested_thumb: RefCell::new(None),
            art: CrossFade::new(),
            thumb: None,
            covers: vec![],
            requested_cover: None,
        }
    }

    /// Queues art loading for `song`, ignoring repeated requests for the same art.
    pub fn request(&self, song: &SongInfo) {
        let mut requested = self.requested.borrow_mut();
        let key = art_key(song);
        if requested.as_ref() == Some(&key) {
            return;
        }
        *requested = Some(key);
        *self.requested_artist.borrow_mut() = song.artist.clone();
        if self.tx.send(Request::Art(song.clone())).is_err() {
            warn!("art loader thread is gone");
        }
    }

    /// Starts an online lookup of the artist image for `song` when online lookups are on and
    /// its art, once loaded, has none. The lookup runs once per artist; when it downloads an
    /// image while `song` is current, the image cross-fades in.
    pub fn want_artist_image(&self, song: &SongInfo) {
        let Some(artists) = &self.artists else {
            return;
        };
        let has_image = self
            .art
            .current
            .as_ref()
            .is_some_and(|art| art.song_file == song.file && art.artist_bg.is_some());
        if !has_image {
            artists.request(&song.artist);
        }
    }

    /// Queues the cover thumbnail of the queued `song`, ignoring repeated requests for the
    /// same art.
    pub fn request_next(&self, song: &SongInfo) {
        let mut requested = self.requested_thumb.borrow_mut();
        let key = art_key(song);
        if requested.as_ref() == Some(&key) {
            return;
        }
        *requested = Some(key);
        if self.tx.send(Request::Thumb(song.clone())).is_err() {
            warn!("art loader thread is gone");
        }
    }

    /// Keeps the covers of `songs`, those beside the playing one, and no others, and has the first
    /// that is missing loaded for a square of `side` pixels once the art of the playing song is
    /// there. Called every frame.
    pub fn want_covers<'a>(&mut self, songs: impl Iterator<Item = &'a SongInfo>, side: u32) {
        let songs: Vec<&SongInfo> = songs.collect();
        let requested = self.requested.borrow();
        let current = self.art.current.as_ref();
        let playing = requested
            .as_ref()
            .filter(|key| current.is_none_or(|art| art.song_file != key.0));
        // A song that has moved on from beside the playing one keeps its cover until its art is
        // loaded.
        let any = !songs.is_empty();
        self.covers.retain(|cover| {
            songs.iter().any(|song| cover.is_of(song)) || any && playing == Some(&cover.key)
        });
        for song in &songs {
            let shown = [current, self.art.previous.as_ref()];
            let mut shown = shown.into_iter().flatten();
            let shown = shown.find(|art| art.song_file == song.file);
            if let Some(art) = shown.filter(|_| !self.covers.iter().any(|c| c.is_of(song))) {
                self.covers.push(Cover {
                    key: art_key(song),
                    texture: art.cover.clone(),
                    side: 0,
                });
            }
        }
        if playing.is_some() || current.is_none() || self.requested_cover.is_some() {
            return;
        }
        let there = |song: &SongInfo| self.covers.iter().any(|c| c.is_of(song) && c.suits(side));
        if let Some(song) = songs.into_iter().find(|song| !there(song)) {
            self.requested_cover = Some(art_key(song));
            if self.tx.send(Request::Cover(song.clone(), side)).is_err() {
                warn!("art loader thread is gone");
            }
        }
    }

    /// The covers loaded for the songs last passed to [`Self::want_covers`].
    pub fn covers(&self) -> &[Cover] {
        &self.covers
    }

    /// Uploads finished images as textures. Returns true if the current art changed.
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        self.art.settle(Instant::now());
        let mut changed = false;
        for (artist, fetched) in self.artists.iter().flat_map(ArtistFetcher::poll) {
            let requested = self.requested.borrow();
            let artist_tag = self.requested_artist.borrow();
            if let (Fetched::Downloaded(_), Some(key)) = (fetched, requested.as_ref()) {
                if first_artist(&artist_tag) == artist {
                    let req = Request::Artist(key.clone(), artist_tag.clone());
                    if self.tx.send(req).is_err() {
                        warn!("art loader thread is gone");
                    }
                }
            }
        }
        while let Ok(loaded) = self.rx.try_recv() {
            match loaded {
                Loaded::Art(key, images) => {
                    if self.requested.borrow().as_ref() != Some(&key) {
                        continue;
                    }
                    let textures = upload(ctx, &key.0, *images);
                    self.art.show(textures, Instant::now());
                    changed = true;
                }
                Loaded::Thumb(key, image) => {
                    if self.requested_thumb.borrow().as_ref() == Some(&key) {
                        self.thumb = Some(upload_thumb(ctx, &key.0, image));
                    }
                }
                Loaded::Cover(key, side, image) => {
                    self.requested_cover = None;
                    let old = self.covers.iter_mut().find(|cover| cover.key == key);
                    match old {
                        // A player can take the picture of a song away once it has played.
                        Some(old) if image.size == NO_COVER => old.side = side,
                        Some(old) => *old = upload_cover(ctx, key, side, image),
                        None => self.covers.push(upload_cover(ctx, key, side, image)),
                    }
                }
                Loaded::Artist(key, Some(artist)) => {
                    let Some(current) = self.art.current.as_ref().filter(|art| {
                        self.requested.borrow().as_ref() == Some(&key)
                            && art.song_file == key.0
                            && art.artist_bg.is_none()
                    }) else {
                        continue;
                    };
                    // The same art with the artist image and its colours, cross-faded in like a
                    // new song.
                    let mut textures = current.clone();
                    textures.artist_bg = Some(ctx.load_texture(
                        format!("artist:{}", key.0),
                        artist.image,
                        TextureOptions::LINEAR,
                    ));
                    textures.artist_brightness = artist.brightness;
                    textures.artist_scheme = Some(artist.scheme);
                    self.art.show(textures, Instant::now());
                    changed = true;
                }
                Loaded::Artist(_, None) => {}
            }
        }
        changed
    }

    pub fn current(&self) -> Option<&ArtTextures> {
        self.art.current.as_ref()
    }

    /// The art shown before the current one, kept while the cross-fade from it runs.
    pub fn previous(&self) -> Option<&ArtTextures> {
        self.art.previous.as_ref()
    }

    /// Opacity of the current art during the cross-fade from the previous one.
    pub fn fade(&self) -> f32 {
        self.art.fade(Instant::now())
    }

    /// Cover thumbnail of the song last passed to [`Self::request_next`], once loaded.
    pub fn next_cover(&self) -> Option<&Thumb> {
        self.thumb.as_ref()
    }
}

/// Uploads `images` as textures named after `song_file`.
pub fn upload(ctx: &egui::Context, song_file: &str, images: ArtImages) -> ArtTextures {
    let load = |kind: &str, img| {
        ctx.load_texture(format!("{kind}:{song_file}"), img, TextureOptions::LINEAR)
    };
    ArtTextures {
        cover: load("cover", images.cover),
        small: load("small", images.small),
        backdrop: load("backdrop", images.backdrop),
        // Mirrored so the backdrop can tile it seamlessly past its edges.
        motion: ctx.load_texture(
            format!("motion:{song_file}"),
            images.motion,
            TextureOptions::LINEAR_MIRRORED_REPEAT,
        ),
        field: ctx.load_texture(
            format!("field:{song_file}"),
            images.field,
            TextureOptions::LINEAR_MIRRORED_REPEAT,
        ),
        field_tone: images.field_tone,
        artist_bg: images.artist_bg.map(|img| load("artist", img)),
        artist_brightness: images.artist_brightness,
        artist_scheme: images.artist_scheme,
        dominant: images.dominant,
        palette: images.palette,
        brightness: images.brightness,
        scheme: images.scheme,
        song_file: song_file.to_owned(),
    }
}

/// Uploads a cover thumbnail of `song_file`.
pub fn upload_thumb(ctx: &egui::Context, song_file: &str, image: ColorImage) -> Thumb {
    Thumb {
        texture: ctx.load_texture(format!("thumb:{song_file}"), image, TextureOptions::LINEAR),
        song_file: song_file.to_owned(),
    }
}

/// Uploads the cover of the song with this `key`, loaded for a square of `side` pixels.
fn upload_cover(ctx: &egui::Context, key: ArtKey, side: u32, image: ColorImage) -> Cover {
    Cover {
        texture: ctx.load_texture(format!("beside:{}", key.0), image, TextureOptions::LINEAR),
        key,
        side,
    }
}

/// `picture` as the cover of `song` for a square of `side` pixels.
#[cfg(test)]
pub fn cover_beside(
    ctx: &egui::Context,
    song: &SongInfo,
    picture: DynamicImage,
    side: u32,
) -> Cover {
    upload_cover(ctx, art_key(song), side, square(picture, side))
}

/// The middle of `cover` as a square with this `side`, or with its own shorter one if that is less.
fn square(cover: DynamicImage, side: u32) -> ColorImage {
    let own = cover.width().min(cover.height());
    let (x, y) = ((cover.width() - own) / 2, (cover.height() - own) / 2);
    let cut = if own == cover.width().max(cover.height()) {
        cover
    } else {
        cover.crop_imm(x, y, own, own)
    };
    to_color_image(if own > side {
        cut.resize_exact(side, side, FilterType::Triangle)
    } else {
        cut
    })
}

/// Loads the art for `song` synchronously, the same way the background loader does.
pub fn load_art_images(cfg: &Config, song: &SongInfo) -> ArtImages {
    Worker::new(cfg).load(song)
}

/// Loads the cover thumbnail of `song` synchronously.
pub fn load_thumb_image(cfg: &Config, song: &SongInfo) -> ColorImage {
    Worker::new(cfg).thumb(song)
}

/// What the layouts draw for a song with this `cover` and artist image.
pub fn cover_images(cover: DynamicImage, artist: Option<ArtistImage>) -> ArtImages {
    let cover = if cover.width().max(cover.height()) > COVER_MAX {
        cover.resize(COVER_MAX, COVER_MAX, FilterType::Triangle)
    } else {
        cover
    };
    let small = cover.thumbnail(BACKDROP_SMALL, BACKDROP_SMALL).to_rgba8();
    let (field, field_tone) = field(&cover);

    ArtImages {
        artist_brightness: artist.as_ref().map_or(0.5, |a| a.brightness),
        artist_scheme: artist.as_ref().map(|a| a.scheme),
        artist_bg: artist.map(|a| a.image),
        backdrop: to_color_image(backdrop(&small).into()),
        motion: to_color_image(motion(&small).into()),
        field: to_color_image(field.into()),
        field_tone,
        dominant: dominant_color(&small),
        brightness: brightness(&small),
        scheme: Scheme::from_art(average_color(&small)),
        palette: palette(&imageops::thumbnail(&small, PALETTE_SAMPLE, PALETTE_SAMPLE)),
        small: to_color_image(cover.thumbnail(SMALL_COVER, SMALL_COVER)),
        cover: to_color_image(cover),
    }
}

/// Asks MPD for a picture: the `mpc` command, `readpicture` or `albumart`, and the song's file.
/// `None` when there is none.
type MpdPicture = Box<dyn Fn(&str, &str) -> Option<Vec<u8>> + Send>;

/// The encoded cover of a song, as MPD sent it.
struct KeptCover {
    key: ArtKey,
    bytes: Vec<u8>,
}

struct Worker {
    mpd_picture: MpdPicture,
    /// The cover of the last thumbnail, so that the song is not fetched again when it plays;
    /// `None` when MPD had none for it.
    kept: Option<KeptCover>,
    backup: Arc<DynamicImage>,
    http: ureq::Agent,
}

impl Worker {
    fn new(cfg: &Config) -> Self {
        let (host, port) = (cfg.mpc_host(), cfg.mpd_port.to_string());
        Self::with_mpd_picture(Box::new(move |cmd, file| {
            mpc_picture(&host, &port, cmd, file)
        }))
    }

    fn with_mpd_picture(mpd_picture: MpdPicture) -> Self {
        // Songs without a cover show a plain grey square.
        let backup =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(1, 1, [80, 80, 80, 255].into()));
        Self {
            mpd_picture,
            kept: None,
            backup: Arc::new(backup),
            http: encore::lyrics::sources::new_agent(),
        }
    }

    /// The song's cover from MPD (embedded or folder art) or from the MPRIS player's art URL,
    /// or the backup art. A cover from MPD comes with its encoded bytes.
    fn cover(&self, song: &SongInfo) -> (DynamicImage, Option<Vec<u8>>) {
        let found = match &song.origin {
            Origin::Mpd => ["readpicture", "albumart"]
                .into_iter()
                .find_map(|cmd| self.mpd_image(cmd, &song.file))
                .map(|(image, bytes)| (image, Some(bytes))),
            Origin::Mpris { art_url } => art_url
                .as_deref()
                .and_then(|url| self.url_image(url))
                .map(|image| (image, None)),
        };
        found.unwrap_or_else(|| ((*self.backup).clone(), None))
    }

    /// The song's cover thumbnail. Keeps the cover's bytes for [`Self::load`] in place of those
    /// of an earlier thumbnail.
    fn thumb(&mut self, song: &SongInfo) -> ColorImage {
        self.kept = None;
        let (cover, bytes) = self.cover(song);
        self.kept = bytes.map(|mut bytes| {
            bytes.shrink_to_fit();
            KeptCover {
                key: art_key(song),
                bytes,
            }
        });
        to_color_image(cover.thumbnail(THUMB_MAX, THUMB_MAX))
    }

    /// The cover of `song` for a square of `side` pixels beside the playing one. The kept bytes stay
    /// for when their song plays.
    fn beside(&self, song: &SongInfo, side: u32) -> ColorImage {
        let kept = self.kept.as_ref().filter(|kept| kept.key == art_key(song));
        let kept = kept.and_then(|kept| image::load_from_memory(&kept.bytes).ok());
        square(kept.unwrap_or_else(|| self.cover(song).0), side)
    }

    fn load(&mut self, song: &SongInfo) -> ArtImages {
        let cover = self
            .take_kept(&art_key(song))
            .unwrap_or_else(|| self.cover(song).0);
        cover_images(cover, artist_image(&song.artist))
    }

    /// The kept cover if it is the one of `key`; that of another song stays.
    fn take_kept(&mut self, key: &ArtKey) -> Option<DynamicImage> {
        let kept = self.kept.take_if(|kept| kept.key == *key)?;
        image::load_from_memory(&kept.bytes).ok()
    }

    /// The image an MPRIS `mpris:artUrl` points to: a `file://` path, an `http(s)://` address
    /// or a `data:` URI.
    fn url_image(&self, url: &str) -> Option<DynamicImage> {
        if let Some(path) = file_url_path(url) {
            return load_file(&path);
        }
        let bytes = if url.starts_with("http://") || url.starts_with("https://") {
            let fetched = self.http.get(url).call().and_then(|mut resp| {
                resp.body_mut()
                    .with_config()
                    .limit(ART_DOWNLOAD_MAX)
                    .read_to_vec()
            });
            match fetched {
                Ok(bytes) => bytes,
                Err(e) => {
                    warn!("failed to fetch art from {url}: {e}");
                    return None;
                }
            }
        } else if let Some(bytes) = data_uri_bytes(url) {
            bytes
        } else {
            debug!("unsupported art URL {url}");
            return None;
        };
        image::load_from_memory(&bytes)
            .map_err(|e| debug!("undecodable art from {url}: {e}"))
            .ok()
    }

    /// The picture MPD has for `file` under `cmd`, with its encoded bytes; `None` when it does
    /// not decode.
    fn mpd_image(&self, cmd: &str, file: &str) -> Option<(DynamicImage, Vec<u8>)> {
        let bytes = (self.mpd_picture)(cmd, file)?;
        match image::load_from_memory(&bytes) {
            Ok(image) => Some((image, bytes)),
            Err(e) => {
                debug!("mpc {cmd} returned undecodable data for {file}: {e}");
                None
            }
        }
    }
}

/// What `mpc` prints for the picture command `cmd` on `file`.
fn mpc_picture(host: &str, port: &str, cmd: &str, file: &str) -> Option<Vec<u8>> {
    let output = Command::new("mpc")
        .args(["--host", host, "--port", port, cmd, file])
        .output();
    match output {
        Ok(out) if out.status.success() && !out.stdout.is_empty() => Some(out.stdout),
        Ok(_) => {
            debug!("mpc {cmd} found no art for {file}");
            None
        }
        Err(e) => {
            warn!("failed to run mpc {cmd}: {e}");
            None
        }
    }
}

/// The bytes of a `data:` URI, base64 or percent-encoded.
fn data_uri_bytes(uri: &str) -> Option<Vec<u8>> {
    let (meta, data) = uri.strip_prefix("data:")?.split_once(',')?;
    if meta.ends_with(";base64") {
        base64::engine::general_purpose::STANDARD
            .decode(data.trim())
            .ok()
    } else {
        Some(percent_decode_str(data).collect())
    }
}

/// Existing image files for the first artist of `artist`: the artists folder's (see
/// [`encore::paths::artists_dir`]), then downloaded ones (see
/// [`encore::paths::artist_cache_dir`]).
fn artist_image_paths(artist: &str) -> Vec<PathBuf> {
    encore::artists::image_paths(
        &encore::paths::artists_dir(),
        encore::paths::artist_cache_dir().as_deref(),
        artist,
    )
}

/// Whether the artists folder or the download cache has an image for the first artist of
/// `artist`.
pub fn has_artist_image(artist: &str) -> bool {
    !artist_image_paths(artist).is_empty()
}

fn artist_background(artist: &str) -> Option<DynamicImage> {
    artist_image_paths(artist)
        .iter()
        .find_map(|path| load_file(path))
}

/// The artist image of `artist` scaled to at most [`ARTIST_BG_MAX`], with its mean relative
/// luminance and its colours, derived the same way as the cover's.
fn artist_image(artist: &str) -> Option<ArtistImage> {
    let img = artist_background(artist)?;
    let brightness = brightness(&img.thumbnail(PALETTE_SAMPLE, PALETTE_SAMPLE).to_rgba8());
    let scheme = Scheme::from_art(average_color(
        &img.thumbnail(BACKDROP_SMALL, BACKDROP_SMALL).to_rgba8(),
    ));
    let img = if img.width().max(img.height()) > ARTIST_BG_MAX {
        img.resize(ARTIST_BG_MAX, ARTIST_BG_MAX, FilterType::Triangle)
    } else {
        img
    };
    Some(ArtistImage {
        image: to_color_image(img),
        brightness,
        scheme,
    })
}

fn load_file(path: &Path) -> Option<DynamicImage> {
    // Content sniffing lets extensionless files like the backup art decode.
    let bytes = std::fs::read(path)
        .map_err(|e| warn!("failed to read {}: {e}", path.display()))
        .ok()?;
    image::load_from_memory(&bytes)
        .map_err(|e| warn!("failed to decode {}: {e}", path.display()))
        .ok()
}

/// The colour field of `cover` and how text goes over it. The blur reaches into mirrored copies
/// around the central square, so mirrored tiles of the field join without a seam.
fn field(cover: &DynamicImage) -> (RgbaImage, Tone) {
    let side = cover.width().min(cover.height()).max(1);
    let (x, y) = ((cover.width() - side) / 2, (cover.height() - side) / 2);
    let square = cover
        .crop_imm(x, y, side, side)
        .resize_exact(FIELD_SIZE, FIELD_SIZE, FilterType::Triangle)
        .to_rgba8();
    let border = (FIELD_SIZE as f32 * FIELD_BORDER) as u32;
    let mirrored = |v: u32| {
        let v = (v + FIELD_SIZE - border) % (2 * FIELD_SIZE);
        if v < FIELD_SIZE {
            FIELD_SIZE - 1 - v
        } else {
            v - FIELD_SIZE
        }
    };
    let padded = RgbaImage::from_fn(FIELD_SIZE + 2 * border, FIELD_SIZE + 2 * border, |x, y| {
        // Transparent covers sit on black, as in the picture itself.
        let [r, g, b, a] = square.get_pixel(mirrored(x), mirrored(y)).0;
        let over = |c: u8| (u32::from(c) * u32::from(a) / 255) as u8;
        [over(r), over(g), over(b), 255].into()
    });
    let blurred = imageops::blur(&padded, FIELD_SIZE as f32 * FIELD_BLUR_SIGMA);
    let mut field = imageops::crop_imm(&blurred, border, border, FIELD_SIZE, FIELD_SIZE).to_image();

    let (mut sum, mut low, mut high) = (0.0f32, 255.0f32, 0.0f32);
    for px in field.pixels_mut() {
        let rgb = [px.0[0], px.0[1], px.0[2]].map(f32::from);
        let gray = (rgb[0] + rgb[1] + rgb[2]) / 3.0;
        let [r, g, b] = rgb.map(|v| (gray + (v - gray) * FIELD_SATURATION).clamp(0.0, 255.0));
        px.0 = [r.round() as u8, g.round() as u8, b.round() as u8, 255];
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        sum += luma;
        low = low.min(luma);
        high = high.max(luma);
    }
    let mean = sum / (FIELD_SIZE * FIELD_SIZE) as f32;
    (field, Tone::of(mean, low, high))
}

fn motion(small: &RgbaImage) -> RgbaImage {
    let side = small.width().min(small.height()).max(1);
    let square = imageops::crop_imm(
        small,
        (small.width() - side.min(small.width())) / 2,
        (small.height() - side.min(small.height())) / 2,
        side,
        side,
    )
    .to_image();
    let blurred = imageops::blur(&square, MOTION_BLUR_SIGMA);
    let mut large = imageops::resize(
        &blurred,
        BACKDROP_LARGE,
        BACKDROP_LARGE,
        FilterType::Triangle,
    );
    for px in large.pixels_mut() {
        let rgb = [px.0[0], px.0[1], px.0[2]].map(f32::from);
        let gray = (rgb[0] + rgb[1] + rgb[2]) / 3.0;
        for (c, v) in px.0[..3].iter_mut().zip(rgb) {
            *c = (gray + (v - gray) * MOTION_SATURATION).clamp(0.0, 255.0) as u8;
        }
    }
    large
}

fn backdrop(small: &RgbaImage) -> RgbaImage {
    let blurred = imageops::blur(small, BACKDROP_BLUR_SIGMA);
    let scale = BACKDROP_LARGE as f32 / small.width().max(small.height()).max(1) as f32;
    let (w, h) = (
        ((small.width() as f32 * scale).round() as u32).max(1),
        ((small.height() as f32 * scale).round() as u32).max(1),
    );
    let mut large = imageops::resize(&blurred, w, h, FilterType::Triangle);
    for px in large.pixels_mut() {
        for c in &mut px.0[..3] {
            *c = (*c as f32 * BACKDROP_BRIGHTNESS) as u8;
        }
    }
    large
}

/// Mean colour of an image weighted by opacity, like scaling it down to one pixel.
fn mean_rgb(img: &RgbaImage) -> Option<[f32; 3]> {
    let (mut sum, mut weight) = ([0.0f32; 3], 0.0f32);
    for px in img.pixels() {
        let a = px.0[3] as f32 / 255.0;
        for (s, c) in sum.iter_mut().zip(px.0) {
            *s += c as f32 * a;
        }
        weight += a;
    }
    (weight > 0.0).then(|| sum.map(|s| s / weight))
}

/// Mean colour of the cover; mid grey for a fully transparent one.
fn average_color(small: &RgbaImage) -> Color32 {
    let [r, g, b] = mean_rgb(small)
        .unwrap_or([128.0; 3])
        .map(|c| c.round() as u8);
    Color32::from_rgb(r, g, b)
}

fn dominant_color(small: &RgbaImage) -> Color32 {
    let Some(avg) = mean_rgb(small) else {
        return Color32::from_gray(50);
    };
    let gray = (avg[0] + avg[1] + avg[2]) / 3.0;
    let [r, g, b] = avg.map(|c| (gray + (c - gray) * DOMINANT_SATURATION).clamp(0.0, 255.0) as u8);
    Color32::from_rgb(r, g, b)
}

/// Hue in degrees, saturation and value of an RGB colour, all from 0..=255 channels.
pub fn to_hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let (r, g, b) = (r / 255.0, g / 255.0, b / 255.0);
    let max = r.max(g).max(b);
    let delta = max - r.min(g).min(b);
    let hue = if delta <= 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let sat = if max > 0.0 { delta / max } else { 0.0 };
    [hue, sat, max]
}

/// Colour from hue in degrees, saturation and value.
pub fn from_hsv([h, s, v]: [f32; 3]) -> Color32 {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match (h.rem_euclid(360.0) / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let ch = |f: f32| ((f + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(ch(r), ch(g), ch(b))
}

/// Up to [`PALETTE_SIZE`] distinct colours of `img`, ranked by coverage and vividness, with
/// the vivid ones brightened a little. Greys are only used for covers without enough colour.
fn palette(img: &RgbaImage) -> Vec<Color32> {
    // Buckets of similar colours: 20° hue bins by three saturation and value bands, plus
    // four grey bands keyed by hue bin 18.
    let mut buckets = std::collections::HashMap::<(u8, u8, u8), (f32, [f32; 3])>::new();
    let mut total = 0.0;
    for px in img.pixels() {
        let weight = px.0[3] as f32 / 255.0;
        if weight < 0.5 {
            continue;
        }
        let rgb = [px.0[0], px.0[1], px.0[2]].map(f32::from);
        let [h, s, v] = to_hsv(rgb);
        let band = |x: f32, n: f32| (x * n).min(n - 1.0) as u8;
        let key = if s < GREY_SATURATION || v < GREY_VALUE {
            (18, 0, band(v, 4.0))
        } else {
            ((h / 20.0) as u8 % 18, band(s, 3.0), band(v, 3.0))
        };
        let (count, sum) = buckets.entry(key).or_default();
        *count += weight;
        for (s, c) in sum.iter_mut().zip(rgb) {
            *s += c * weight;
        }
        total += weight;
    }

    struct Candidate {
        chromatic: bool,
        count: f32,
        score: f32,
        mean: [f32; 3],
    }
    let mut ranked: Vec<Candidate> = buckets
        .into_iter()
        .map(|(key, (count, sum))| {
            let mean = sum.map(|c| c / count);
            let [_, s, v] = to_hsv(mean);
            let chromatic = key.0 < 18;
            Candidate {
                chromatic,
                count,
                score: count
                    * if chromatic {
                        (0.2 + s).powi(2) * (0.4 + v)
                    } else {
                        1.0
                    },
                mean,
            }
        })
        .collect();
    ranked.sort_by(|a, b| b.score.total_cmp(&a.score));

    let mut picked: Vec<[f32; 3]> = Vec::new();
    // Vivid colours covering a noticeable part of the cover; covers with too little colour
    // add their main greys, then vivid specks.
    let noticeable = |c: &Candidate| c.count >= total * PALETTE_MIN_SHARE;
    let allowed = |pass: u8, c: &Candidate, picked: usize| match pass {
        0 => c.chromatic && noticeable(c),
        1 => !c.chromatic && noticeable(c) && picked < 2,
        _ => c.chromatic && picked < 2,
    };
    for pass in 0..3 {
        for c in &ranked {
            if picked.len() == PALETTE_SIZE {
                break;
            }
            let distinct = picked.iter().all(|p| {
                let d2: f32 = p.iter().zip(c.mean).map(|(a, b)| (a - b) * (a - b)).sum();
                d2.sqrt() >= PALETTE_MIN_DISTANCE
            });
            if allowed(pass, c, picked.len()) && distinct {
                picked.push(c.mean);
            }
        }
    }
    if picked.is_empty() {
        picked.push([128.0; 3]);
    }
    picked
        .into_iter()
        .map(|rgb| {
            let [h, s, v] = to_hsv(rgb);
            if s < GREY_SATURATION {
                return from_hsv([h, s, v]);
            }
            from_hsv([h, (s * 1.2).min(1.0), v + (1.0 - v) * 0.3])
        })
        .collect()
}

fn brightness(img: &RgbaImage) -> f32 {
    let (mut sum, mut weight) = (0.0f32, 0.0f32);
    for px in img.pixels() {
        let a = px.0[3] as f32 / 255.0;
        let [r, g, b] = [px.0[0], px.0[1], px.0[2]].map(|c| c as f32 / 255.0);
        sum += (0.2126 * r + 0.7152 * g + 0.0722 * b) * a;
        weight += a;
    }
    if weight > 0.0 {
        sum / weight
    } else {
        0.5
    }
}

/// The pixels of `img` for a texture, without an RGBA copy of an image that is RGB or RGBA.
fn to_color_image(img: DynamicImage) -> ColorImage {
    let size = [img.width() as usize, img.height() as usize];
    match img {
        DynamicImage::ImageRgb8(rgb) => ColorImage::from_rgb(size, rgb.as_raw()),
        img => ColorImage::from_rgba_unmultiplied(size, img.into_rgba8().as_raw()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use image::{ImageFormat, Luma, Rgb, Rgba};

    use super::*;

    #[test]
    fn previous_art_lasts_as_long_as_the_fade() {
        let start = Instant::now();
        let mut art = CrossFade::new();
        art.show("a", start);
        assert_eq!((art.previous, art.fade(start)), (None, 1.0));

        let second = start + Duration::from_secs(5);
        art.show("b", second);
        assert_eq!((art.previous, art.fade(second)), (Some("a"), 0.0));
        art.settle(second + ART_FADE / 2);
        assert_eq!(art.previous, Some("a"));
        assert!((art.fade(second + ART_FADE / 2) - 0.5).abs() < 1e-3);
        art.settle(second + ART_FADE - Duration::from_millis(1));
        assert_eq!(art.previous, Some("a"));

        art.settle(second + ART_FADE);
        assert_eq!((art.current, art.previous), (Some("b"), None));
        assert_eq!(art.fade(second + ART_FADE), 1.0);
    }

    #[test]
    fn a_new_song_during_the_fade_starts_a_new_one() {
        let start = Instant::now();
        let mut art = CrossFade::new();
        art.show("a", start);
        art.show("b", start);
        let third = start + ART_FADE / 2;
        art.show("c", third);
        // The end of the first fade is only the middle of the second.
        art.settle(start + ART_FADE);
        assert_eq!((art.current, art.previous), (Some("c"), Some("b")));
        assert!((art.fade(start + ART_FADE) - 0.5).abs() < 1e-3);
        art.settle(third + ART_FADE);
        assert_eq!((art.current, art.previous), (Some("c"), None));
    }

    /// A loader without a worker thread, and the ends of its channels that a worker holds.
    fn loader() -> (ArtLoader, mpsc::Receiver<Request>, mpsc::Sender<Loaded>) {
        let (tx, requests) = mpsc::channel();
        let (loaded, rx) = mpsc::channel();
        let loader = ArtLoader {
            tx,
            rx,
            requested: RefCell::new(None),
            requested_artist: RefCell::new(String::new()),
            artists: None,
            requested_thumb: RefCell::new(None),
            art: CrossFade::new(),
            thumb: None,
            covers: vec![],
            requested_cover: None,
        };
        (loader, requests, loaded)
    }

    #[test]
    fn poll_drops_the_previous_art_after_a_new_song_and_after_an_artist_image() {
        let ctx = egui::Context::default();
        let (mut loader, _requests, loaded) = loader();
        let end_fade = |loader: &mut ArtLoader| {
            assert!(loader.previous().is_some());
            loader.art.changed_at = Instant::now().checked_sub(ART_FADE);
            assert!(!loader.poll(&ctx));
            assert!(loader.previous().is_none());
            assert_eq!(loader.fade(), 1.0);
        };
        for file in ["a.flac", "b.flac"] {
            let song = mpd_song(file);
            loader.request(&song);
            let images = cover_images(split_cover(20, 220, 8, 8), None);
            let art = Loaded::Art(art_key(&song), Box::new(images));
            loaded.send(art).unwrap();
            assert!(loader.poll(&ctx));
        }
        assert_eq!(loader.previous().unwrap().song_file, "a.flac");
        end_fade(&mut loader);

        let artist = ArtistImage {
            image: to_color_image(split_cover(20, 220, 8, 8)),
            brightness: 0.5,
            scheme: Scheme::default(),
        };
        let key = art_key(&mpd_song("b.flac"));
        loaded
            .send(Loaded::Artist(key, Some(Box::new(artist))))
            .unwrap();
        assert!(loader.poll(&ctx));
        assert!(loader.previous().unwrap().artist_bg.is_none());
        end_fade(&mut loader);
        assert!(loader.current().unwrap().artist_bg.is_some());
    }

    #[test]
    fn color_images_equal_those_of_the_rgba_copy() {
        let v = |x: u32, y: u32| (x * 37 + y * 11) as u8;
        let wide = |x: u32, y: u32| (x * 9000 + y * 777) as u16;
        let images: [DynamicImage; 7] = [
            image::RgbImage::from_fn(7, 5, |x, y| Rgb([v(x, y), v(y, x), 250])).into(),
            RgbaImage::from_fn(7, 5, |x, y| Rgba([v(x, y), v(y, x), 250, v(x, y + 9)])).into(),
            RgbaImage::from_fn(2, 1, |x, _| Rgba([200, 100, 50, x as u8 * 255])).into(),
            image::GrayImage::from_fn(7, 5, |x, y| Luma([v(x, y)])).into(),
            DynamicImage::ImageLuma16(image::ImageBuffer::from_fn(7, 5, |x, y| Luma([wide(x, y)]))),
            DynamicImage::ImageRgb16(image::ImageBuffer::from_fn(7, 5, |x, y| {
                Rgb([wide(x, y), wide(y, x), 65000])
            })),
            DynamicImage::ImageRgba16(image::ImageBuffer::from_fn(7, 5, |x, y| {
                Rgba([wide(x, y), wide(y, x), 65000, wide(y, x)])
            })),
        ];
        for img in images {
            let size = [img.width() as usize, img.height() as usize];
            let expected = ColorImage::from_rgba_unmultiplied(size, img.to_rgba8().as_raw());
            let color = img.color();
            assert_eq!(to_color_image(img), expected, "{color:?}");
        }
    }

    fn mpd_song(file: &str) -> SongInfo {
        SongInfo {
            id: 1,
            file: file.into(),
            title: "T".into(),
            artist: String::new(),
            album: String::new(),
            duration: None,
            origin: Origin::Mpd,
        }
    }

    /// An encoded cover of one shade of grey.
    fn png(shade: u8) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        split_cover(shade, shade, 4, 4)
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    /// The commands a worker sent, as `command file`.
    type Calls = Arc<Mutex<Vec<String>>>;

    /// A worker whose MPD has `pictures`, each a command, a file and the bytes it answers with.
    fn worker(pictures: Vec<(&'static str, &'static str, Vec<u8>)>) -> (Worker, Calls) {
        let calls = Calls::default();
        let log = Arc::clone(&calls);
        let worker = Worker::with_mpd_picture(Box::new(move |cmd, file| {
            log.lock().unwrap().push(format!("{cmd} {file}"));
            pictures
                .iter()
                .find(|(c, f, _)| (*c, *f) == (cmd, file))
                .map(|(.., bytes)| bytes.clone())
        }));
        (worker, calls)
    }

    fn taken(calls: &Calls) -> Vec<String> {
        std::mem::take(&mut *calls.lock().unwrap())
    }

    fn shade(images: &ArtImages) -> u8 {
        images.cover.pixels[0].r()
    }

    #[test]
    fn the_next_songs_cover_is_fetched_once() {
        let (mut worker, calls) = worker(vec![("readpicture", "a", png(10))]);
        let song = mpd_song("a");
        assert_eq!(worker.thumb(&song).pixels[0].r(), 10);
        assert_eq!(shade(&worker.load(&song)), 10);
        assert_eq!(taken(&calls), ["readpicture a"]);
        // The bytes are used up, so the next load asks again.
        assert!(worker.kept.is_none());
        assert_eq!(shade(&worker.load(&song)), 10);
        assert_eq!(taken(&calls), ["readpicture a"]);
    }

    #[test]
    fn another_song_than_the_one_with_the_thumbnail_gets_its_own_cover() {
        let (mut worker, calls) = worker(vec![
            ("readpicture", "a", png(10)),
            ("readpicture", "b", png(90)),
        ]);
        worker.thumb(&mpd_song("a"));
        taken(&calls);
        assert_eq!(shade(&worker.load(&mpd_song("b"))), 90);
        assert_eq!(taken(&calls), ["readpicture b"]);
        // The kept cover stays for its own song.
        assert_eq!(shade(&worker.load(&mpd_song("a"))), 10);
        assert!(taken(&calls).is_empty());
    }

    #[test]
    fn kept_bytes_belong_to_file_and_origin() {
        let (mut worker, calls) = worker(vec![("readpicture", "a", png(10))]);
        worker.thumb(&mpd_song("a"));
        taken(&calls);
        let elsewhere = SongInfo {
            origin: Origin::Mpris { art_url: None },
            ..mpd_song("a")
        };
        assert_eq!(shade(&worker.load(&elsewhere)), 80);
        assert!(worker.kept.is_some());
        assert!(taken(&calls).is_empty());
    }

    #[test]
    fn a_new_thumbnail_replaces_the_kept_bytes() {
        let (mut worker, calls) = worker(vec![
            ("readpicture", "a", png(10)),
            ("readpicture", "b", png(90)),
        ]);
        worker.thumb(&mpd_song("a"));
        worker.thumb(&mpd_song("b"));
        taken(&calls);
        assert_eq!(shade(&worker.load(&mpd_song("a"))), 10);
        assert_eq!(taken(&calls), ["readpicture a"]);
        assert_eq!(shade(&worker.load(&mpd_song("b"))), 90);
        assert!(taken(&calls).is_empty());
        // One without a cover leaves nothing, neither its own nor the earlier one.
        worker.thumb(&mpd_song("a"));
        worker.thumb(&mpd_song("none"));
        assert!(worker.kept.is_none());
        taken(&calls);
        assert_eq!(shade(&worker.load(&mpd_song("none"))), 80);
        assert_eq!(taken(&calls), ["readpicture none", "albumart none"]);
    }

    #[test]
    fn undecodable_bytes_are_not_kept() {
        let (mut worker, calls) = worker(vec![
            ("readpicture", "a", b"no picture".to_vec()),
            ("albumart", "a", png(10)),
            ("readpicture", "b", b"no picture".to_vec()),
            ("albumart", "b", b"nor this".to_vec()),
        ]);
        worker.thumb(&mpd_song("a"));
        assert_eq!(taken(&calls), ["readpicture a", "albumart a"]);
        // The bytes that decoded are kept.
        assert_eq!(shade(&worker.load(&mpd_song("a"))), 10);
        assert!(taken(&calls).is_empty());

        assert_eq!(worker.thumb(&mpd_song("b")).pixels[0].r(), 80);
        assert_eq!(taken(&calls), ["readpicture b", "albumart b"]);
        assert!(worker.kept.is_none());
    }

    #[test]
    fn covers_from_an_art_url_are_not_kept() {
        let (mut worker, calls) = worker(Vec::new());
        let data = base64::engine::general_purpose::STANDARD.encode(png(10));
        let song = SongInfo {
            origin: Origin::Mpris {
                art_url: Some(format!("data:image/png;base64,{data}")),
            },
            ..mpd_song("a")
        };
        assert_eq!(worker.thumb(&song).pixels[0].r(), 10);
        assert!(worker.kept.is_none());
        assert_eq!(shade(&worker.load(&song)), 10);
        assert!(taken(&calls).is_empty());
    }

    #[test]
    fn a_batch_serves_the_latest_art_before_the_latest_thumbnail() {
        let batch = vec![
            Request::Thumb(mpd_song("b")),
            Request::Art(mpd_song("a")),
            Request::Thumb(mpd_song("c")),
            Request::Artist(art_key(&mpd_song("b")), "Artist".into()),
            Request::Cover(mpd_song("d"), 40),
            Request::Art(mpd_song("b")),
        ];
        let served: Vec<String> = latest_of_each(batch.into_iter())
            .map(|req| match req {
                Request::Art(song) => format!("art {}", song.file),
                Request::Thumb(song) => format!("thumb {}", song.file),
                Request::Cover(song, side) => format!("cover {} {side}", song.file),
                Request::Artist(key, _) => format!("artist {}", key.0),
            })
            .collect();
        assert_eq!(served, ["art b", "artist b", "thumb c", "cover d 40"]);
    }

    #[test]
    fn data_uris() {
        assert_eq!(
            data_uri_bytes("data:image/png;base64,iVBORw0K"),
            Some(vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a])
        );
        assert_eq!(
            data_uri_bytes("data:text/plain,a%20b"),
            Some(b"a b".to_vec())
        );
        assert_eq!(data_uri_bytes("data:image/png;base64,!!"), None);
        assert_eq!(data_uri_bytes("data:no-comma"), None);
        assert_eq!(data_uri_bytes("https://example.com/a.png"), None);
    }

    #[test]
    fn art_key_tells_mpris_art_urls_apart() {
        let song = |art_url: Option<&str>| SongInfo {
            id: 1,
            file: "https://example.com/t#A - T".into(),
            title: "T".into(),
            artist: "A".into(),
            album: String::new(),
            duration: None,
            origin: Origin::Mpris {
                art_url: art_url.map(str::to_owned),
            },
        };
        assert_ne!(art_key(&song(None)), art_key(&song(Some("file:///c.jpg"))));
        assert_eq!(
            art_key(&song(Some("file:///c.jpg"))),
            art_key(&song(Some("file:///c.jpg")))
        );
    }

    #[test]
    fn colours_follow_the_artist_image_only_when_it_is_the_background() {
        let cover = Scheme::from_art(Color32::from_rgb(220, 40, 60));
        let artist = Scheme::from_art(Color32::from_rgb(30, 60, 200));
        assert_eq!(pick_scheme(cover, Some(artist), true), artist);
        assert_eq!(pick_scheme(cover, Some(artist), false), cover);
        // Without an artist image the cover stays the background and the source.
        assert_eq!(pick_scheme(cover, None, true), cover);
        assert_eq!(pick_scheme(cover, None, false), cover);
    }

    #[test]
    fn dominant_of_solid_image() {
        let img = RgbaImage::from_pixel(4, 4, [100, 100, 100, 255].into());
        assert_eq!(dominant_color(&img), Color32::from_rgb(100, 100, 100));
        let halves = RgbaImage::from_fn(4, 4, |x, _| {
            if x < 2 {
                [200, 0, 0, 255].into()
            } else {
                [0, 0, 100, 255].into()
            }
        });
        assert_eq!(average_color(&halves), Color32::from_rgb(100, 0, 50));
    }

    #[test]
    fn palette_of_two_colour_image() {
        let img = RgbaImage::from_fn(32, 32, |x, _| {
            if x < 16 {
                [210, 30, 40, 255].into()
            } else {
                [30, 60, 200, 255].into()
            }
        });
        let p = palette(&img);
        assert_eq!(p.len(), 2, "{p:?}");
        assert!(
            p.iter().any(|c| c.r() > 180 && c.g() < 80 && c.b() < 80),
            "{p:?}"
        );
        assert!(p.iter().any(|c| c.b() > 180 && c.r() < 80), "{p:?}");
    }

    #[test]
    fn palette_of_grey_image() {
        let img = RgbaImage::from_pixel(32, 32, [120, 120, 120, 255].into());
        let p = palette(&img);
        assert!(!p.is_empty());
        for c in p {
            let spread = c.r().max(c.g()).max(c.b()) - c.r().min(c.g()).min(c.b());
            assert!(spread < 10, "{c:?}");
        }
        assert!(!palette(&RgbaImage::new(4, 4)).is_empty());
    }

    /// A cover split into a left half of `left` and a right half of `right`.
    fn split_cover(left: u8, right: u8, w: u32, h: u32) -> DynamicImage {
        DynamicImage::ImageRgba8(RgbaImage::from_fn(w, h, |x, _| {
            let v = if x < w / 2 { left } else { right };
            [v, v, v, 255].into()
        }))
    }

    #[test]
    fn field_is_soft_and_joins_its_mirror_images() {
        let (field, _) = field(&split_cover(20, 220, 600, 400));
        assert_eq!(field.dimensions(), (FIELD_SIZE, FIELD_SIZE));
        let row: Vec<i32> = (0..FIELD_SIZE)
            .map(|x| i32::from(field.get_pixel(x, 40).0[0]))
            .collect();
        // The halves blend into one another without a visible step, and level out towards the
        // edges, where a mirrored copy follows.
        assert!(row.windows(2).all(|w| (w[1] - w[0]).abs() <= 6), "{row:?}");
        assert!((row[1] - row[0]).abs() <= 1 && (row[127] - row[126]).abs() <= 1);
        assert!(row[0] < 60 && row[127] > 180, "{row:?}");
    }

    #[test]
    fn field_tone_keeps_text_readable() {
        let tone = |l, r| field(&split_cover(l, r, 64, 64)).1;
        // Dark covers stay as they are, bright ones keep a bright field.
        assert_eq!(tone(40, 40), Tone::default());
        assert_eq!(
            tone(230, 230),
            Tone {
                light: true,
                dim: 1.0
            }
        );
        // A bright cover with a dark half can't carry dark text, so it is darkened.
        let mixed = tone(255, 90);
        assert!(!mixed.light && mixed.dim * 255.0 <= FIELD_DARK_HIGH * 1.1);
        // Without a cover the field is one plain colour.
        let one = DynamicImage::ImageRgba8(RgbaImage::from_pixel(1, 1, [80, 80, 80, 255].into()));
        let (plain, tone) = field(&one);
        assert!(plain.pixels().all(|p| p.0 == [80, 80, 80, 255]));
        assert_eq!(tone, Tone::default());
    }

    #[test]
    fn brightness_range() {
        let white = RgbaImage::from_pixel(4, 4, [255, 255, 255, 255].into());
        let black = RgbaImage::from_pixel(4, 4, [0, 0, 0, 255].into());
        assert!((brightness(&white) - 1.0).abs() < 1e-3);
        assert_eq!(brightness(&black), 0.0);
        assert_eq!(brightness(&RgbaImage::new(2, 2)), 0.5);
    }

    #[test]
    fn hsv_round_trip() {
        for rgb in [
            [255, 0, 0],
            [12, 200, 90],
            [70, 70, 200],
            [128, 128, 128],
            [0, 0, 0],
        ] {
            let c = from_hsv(to_hsv(rgb.map(f32::from)));
            assert_eq!([c.r(), c.g(), c.b()], rgb);
        }
    }

    #[test]
    fn motion_keeps_brightness() {
        let img = RgbaImage::from_pixel(64, 40, [200, 120, 40, 255].into());
        let out = motion(&img);
        assert_eq!((out.width(), out.height()), (256, 256));
        let px = out.get_pixel(128, 128).0;
        assert!(px[0] >= 200 && px[2] <= 40, "{px:?}");
    }

    #[test]
    fn backdrop_is_darkened_and_upscaled() {
        let img = RgbaImage::from_pixel(64, 32, [200, 200, 200, 255].into());
        let out = backdrop(&img);
        assert_eq!((out.width(), out.height()), (256, 128));
        assert!(out.pixels().all(|p| p.0[0] <= 111));
    }

    /// Files of the songs whose covers have been asked for since the last call.
    fn asked(requests: &mpsc::Receiver<Request>) -> Vec<String> {
        let asked = requests.try_iter().filter_map(|request| match request {
            Request::Cover(song, side) => Some(format!("{} {side}", song.file)),
            _ => None,
        });
        asked.collect()
    }

    fn picture(side: u32) -> ColorImage {
        to_color_image(split_cover(20, 220, side, side))
    }

    /// Has the art of `song` asked for and loaded.
    fn play(loader: &mut ArtLoader, loaded: &mpsc::Sender<Loaded>, song: &SongInfo) {
        loader.request(song);
        let images = cover_images(split_cover(20, 220, 8, 8), None);
        loaded
            .send(Loaded::Art(art_key(song), Box::new(images)))
            .unwrap();
        loader.poll(&egui::Context::default());
    }

    fn files(loader: &ArtLoader) -> Vec<&str> {
        loader.covers().iter().map(|c| c.key.0.as_str()).collect()
    }

    #[test]
    fn covers_beside_the_song_are_asked_for_once_and_one_at_a_time() {
        let ctx = egui::Context::default();
        let (mut loader, requests, loaded) = loader();
        let [a, b, c, d] = ["a", "b", "c", "d"].map(mpd_song);
        // Not before the art of the playing song.
        loader.request(&a);
        loader.want_covers([&b, &c].into_iter(), 40);
        assert!(asked(&requests).is_empty());
        play(&mut loader, &loaded, &a);
        for (song, file) in [(&b, "b 40"), (&c, "c 40")] {
            loader.want_covers([&b, &c].into_iter(), 40);
            loader.want_covers([&b, &c].into_iter(), 40);
            assert_eq!(asked(&requests), [file]);
            loaded
                .send(Loaded::Cover(art_key(song), 40, picture(40)))
                .unwrap();
            loader.poll(&ctx);
        }
        loader.want_covers([&b, &c].into_iter(), 40);
        assert!(asked(&requests).is_empty());
        assert_eq!(files(&loader), ["b", "c"]);

        // One that leaves is let go, and the others are not loaded again.
        loader.want_covers([&c, &d].into_iter(), 40);
        assert_eq!(files(&loader), ["c"]);
        assert_eq!(asked(&requests), ["d 40"]);
        // So is one that is loaded too late.
        loader.want_covers([&c].into_iter(), 40);
        loaded
            .send(Loaded::Cover(art_key(&d), 40, picture(40)))
            .unwrap();
        loader.poll(&ctx);
        loader.want_covers([&c].into_iter(), 40);
        assert_eq!(files(&loader), ["c"]);
        // Larger cards need larger ones, once.
        loader.want_covers([&c].into_iter(), 60);
        loader.want_covers([&c].into_iter(), 60);
        assert_eq!(asked(&requests), ["c 60"]);
        assert_eq!(files(&loader), ["c"]);
        // With the window closed there are none.
        loader.want_covers(std::iter::empty(), 0);
        assert!(loader.covers().is_empty());
    }

    #[test]
    fn a_song_keeps_its_cover_as_it_moves_to_or_from_the_middle() {
        let ctx = egui::Context::default();
        let (mut loader, requests, loaded) = loader();
        let [a, b, c] = ["a", "b", "c"].map(mpd_song);
        play(&mut loader, &loaded, &a);
        loader.want_covers([&b].into_iter(), 40);
        loaded
            .send(Loaded::Cover(art_key(&b), 40, picture(40)))
            .unwrap();
        loader.poll(&ctx);
        asked(&requests);

        // The next song plays, and its art takes a while.
        loader.request(&b);
        loader.want_covers([&c, &a].into_iter(), 40);
        assert_eq!(files(&loader), ["b", "a"]);
        assert_eq!(loader.covers()[1].texture.size(), [8, 8]);
        assert!(asked(&requests).is_empty());
        play(&mut loader, &loaded, &b);
        loader.want_covers([&c, &a].into_iter(), 40);
        assert_eq!(files(&loader), ["a"]);
        assert_eq!(asked(&requests), ["c 40"]);
        loaded
            .send(Loaded::Cover(art_key(&c), 40, picture(40)))
            .unwrap();
        loader.poll(&ctx);
        // The song before gets a smaller one of its own, unless there is none any more.
        loader.want_covers([&c, &a].into_iter(), 40);
        assert_eq!(asked(&requests), ["a 40"]);
        loaded
            .send(Loaded::Cover(art_key(&a), 40, picture(1)))
            .unwrap();
        loader.poll(&ctx);
        assert_eq!(loader.covers()[0].texture.size(), [8, 8]);
        loader.want_covers([&c, &a].into_iter(), 40);
        assert!(asked(&requests).is_empty());
    }

    #[test]
    fn a_cover_beside_the_song_is_no_larger_than_it_is_drawn() {
        let size = |w, h, side| square(split_cover(20, 220, w, h), side).size;
        assert_eq!(size(90, 90, 40), [40, 40]);
        assert_eq!(size(300, 90, 40), [40, 40]);
        assert_eq!(size(50, 200, 60), [50, 50]);
        assert_eq!(size(1, 1, 60), NO_COVER);
        // It is the middle of a wide one.
        let halves = square(split_cover(20, 220, 300, 90), 40);
        assert_eq!((halves.pixels[0].r(), halves.pixels[39].r()), (20, 220));
    }

    #[test]
    fn the_next_songs_cover_serves_its_card_and_its_art() {
        let pictures = vec![("readpicture", "a", png(10)), ("readpicture", "b", png(90))];
        let (mut worker, calls) = worker(pictures);
        worker.thumb(&mpd_song("a"));
        assert_eq!(worker.beside(&mpd_song("a"), 4).pixels[0].r(), 10);
        assert_eq!(worker.beside(&mpd_song("b"), 4).pixels[0].r(), 90);
        assert_eq!(shade(&worker.load(&mpd_song("a"))), 10);
        assert_eq!(taken(&calls), ["readpicture a", "readpicture b"]);
        assert_eq!(worker.beside(&mpd_song("none"), 4).size, NO_COVER);
    }
}
