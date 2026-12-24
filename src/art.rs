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
/// Longer side of the small copy of a cover.
const SMALL_COVER: u32 = 96;
const ARTIST_BG_MAX: u32 = 2560;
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

enum Request {
    Art(SongInfo),
    Thumb(SongInfo),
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
    Artist(ArtKey, Option<Box<ArtistImage>>),
}

/// Loads album art, artist backgrounds and the next song's cover on a worker thread; textures
/// are created on the UI thread. Artist images missing locally are looked up online on a
/// separate thread, see [`ArtistFetcher`].
pub struct ArtLoader {
    tx: mpsc::Sender<Request>,
    rx: mpsc::Receiver<Loaded>,
    requested: RefCell<Option<ArtKey>>,
    /// Artist tag of the song in `requested`.
    requested_artist: RefCell<String>,
    /// Online artist image lookups; `None` when they are turned off.
    artists: Option<ArtistFetcher>,
    requested_thumb: RefCell<Option<ArtKey>>,
    current: Option<ArtTextures>,
    previous: Option<ArtTextures>,
    changed_at: Option<Instant>,
    thumb: Option<Thumb>,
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

        let worker = Worker::new(cfg);
        let spawned = thread::Builder::new()
            .name("art-loader".into())
            .spawn(move || {
                while let Ok(req) = req_rx.recv() {
                    // Only the most recent request of each kind matters after rapid skips.
                    let (mut art, mut thumb, mut artist) = (None, None, None);
                    for req in std::iter::once(req).chain(req_rx.try_iter()) {
                        match req {
                            Request::Art(_) => art = Some(req),
                            Request::Thumb(_) => thumb = Some(req),
                            Request::Artist(..) => artist = Some(req),
                        }
                    }
                    for req in [art, artist, thumb].into_iter().flatten() {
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
            current: None,
            previous: None,
            changed_at: None,
            thumb: None,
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

    /// Uploads finished images as textures. Returns true if the current art changed.
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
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
                    self.previous = self.current.replace(textures);
                    self.changed_at = Some(Instant::now());
                    changed = true;
                }
                Loaded::Thumb(key, image) => {
                    if self.requested_thumb.borrow().as_ref() == Some(&key) {
                        self.thumb = Some(upload_thumb(ctx, &key.0, image));
                    }
                }
                Loaded::Artist(key, Some(artist)) => {
                    let Some(current) = self.current.as_ref().filter(|art| {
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
                    self.previous = self.current.replace(textures);
                    self.changed_at = Some(Instant::now());
                    changed = true;
                }
                Loaded::Artist(_, None) => {}
            }
        }
        changed
    }

    pub fn current(&self) -> Option<&ArtTextures> {
        self.current.as_ref()
    }

    /// The art shown before the current one, kept for cross-fading.
    pub fn previous(&self) -> Option<&ArtTextures> {
        self.previous.as_ref()
    }

    /// Opacity of the current art during the cross-fade from the previous one.
    pub fn fade(&self) -> f32 {
        match self.changed_at {
            Some(at) if self.previous.is_some() => {
                (at.elapsed().as_secs_f32() / ART_FADE.as_secs_f32()).min(1.0)
            }
            _ => 1.0,
        }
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
        backdrop: to_color_image(&backdrop(&small)),
        motion: to_color_image(&motion(&small)),
        field: to_color_image(&field),
        field_tone,
        dominant: dominant_color(&small),
        brightness: brightness(&small),
        scheme: Scheme::from_art(average_color(&small)),
        palette: palette(&imageops::thumbnail(&small, PALETTE_SAMPLE, PALETTE_SAMPLE)),
        small: to_color_image(&cover.thumbnail(SMALL_COVER, SMALL_COVER).to_rgba8()),
        cover: to_color_image(&cover.to_rgba8()),
    }
}

struct Worker {
    host: String,
    port: String,
    backup: Arc<DynamicImage>,
    http: ureq::Agent,
}

impl Worker {
    fn new(cfg: &Config) -> Self {
        // Songs without a cover show a plain grey square.
        let backup =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(1, 1, [80, 80, 80, 255].into()));
        Self {
            host: cfg.mpc_host(),
            port: cfg.mpd_port.to_string(),
            backup: Arc::new(backup),
            http: encore::lyrics::sources::new_agent(),
        }
    }

    /// The song's cover from MPD (embedded or folder art) or from the MPRIS player's art URL,
    /// or the backup art.
    fn cover(&self, song: &SongInfo) -> DynamicImage {
        match &song.origin {
            Origin::Mpd => ["readpicture", "albumart"]
                .into_iter()
                .find_map(|cmd| self.mpc_image(cmd, &song.file)),
            Origin::Mpris { art_url } => art_url.as_deref().and_then(|url| self.url_image(url)),
        }
        .unwrap_or_else(|| (*self.backup).clone())
    }

    fn thumb(&self, song: &SongInfo) -> ColorImage {
        to_color_image(&self.cover(song).thumbnail(THUMB_MAX, THUMB_MAX).to_rgba8())
    }

    fn load(&self, song: &SongInfo) -> ArtImages {
        cover_images(self.cover(song), artist_image(&song.artist))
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

    fn mpc_image(&self, cmd: &str, file: &str) -> Option<DynamicImage> {
        let output = Command::new("mpc")
            .args(["--host", &self.host, "--port", &self.port, cmd, file])
            .output();
        match output {
            Ok(out) if out.status.success() && !out.stdout.is_empty() => {
                match image::load_from_memory(&out.stdout) {
                    Ok(img) => Some(img),
                    Err(e) => {
                        debug!("mpc {cmd} returned undecodable data for {file}: {e}");
                        None
                    }
                }
            }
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
        image: to_color_image(&img.to_rgba8()),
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

fn to_color_image(img: &RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
