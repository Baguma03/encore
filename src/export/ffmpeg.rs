//! ffmpeg invocation: raw RGBA frames on stdin, optional audio cut from the source file.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const FADE_IN: f64 = 0.4;
const FADE_OUT: f64 = 0.8;

/// Audio input for a clip: source file and offset into it.
pub type AudioInput<'a> = (&'a Path, Duration);

/// Encoder settings of an export.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    /// Average bitrate capped at [`SHARE_TOTAL_KBPS`], for sending over WhatsApp.
    #[default]
    Share,
    /// Close to the rendered frames, for keeping or uploading where the platform re-encodes.
    High,
}

/// Highest average bitrate of a [`Quality::Share`] file, in kbit/s, at every frame size.
///
/// WhatsApp on Android passes a file of up to about 1.4 Mbit/s on average through unchanged and
/// re-encodes files above roughly 1.5 Mbit/s to 640x360, whatever their size in bytes. That
/// behaviour is undocumented and can change.
const SHARE_TOTAL_KBPS: u64 = 1400;
const SHARE_AUDIO_KBPS: u64 = 128;
/// Room for the MP4 container in [`SHARE_TOTAL_KBPS`].
const CONTAINER_KBPS: u64 = 12;
/// What is left for the video, with or without audio.
const SHARE_VIDEO_KBPS: u64 = SHARE_TOTAL_KBPS - SHARE_AUDIO_KBPS - CONTAINER_KBPS;
/// Size of x264's rate buffer, in seconds at the peak rate.
const BUFFER_SECS: u64 = 2;
/// Seconds' worth of the peak rate that x264 may spend on top of it over a whole clip: the
/// buffer once, which starts 90% full.
const BURST_SECS: f64 = BUFFER_SECS as f64 * 0.9;
/// Typical video bitrates at 1080×1920, in kbit/s, for size estimates.
const SHARE_TYPICAL_KBPS: u64 = 1100;
const HIGH_TYPICAL_KBPS: u64 = 4700;

impl Quality {
    pub const ALL: [Quality; 2] = [Quality::Share, Quality::High];

    pub fn display_name(self) -> &'static str {
        match self {
            Quality::Share => "For sharing",
            Quality::High => "High quality",
        }
    }

    /// x264's tuning, with the options that belong to it.
    ///
    /// The animation tune raises the reference frames, and with them the H.264 level to 5.0 at
    /// 1080p; four of them keep it at 4.0.
    fn tune(self) -> &'static [&'static str] {
        match self {
            Quality::Share => &["animation", "-refs", "4"],
            Quality::High => &["film"],
        }
    }

    fn crf(self) -> u8 {
        match self {
            Quality::Share => 20,
            Quality::High => 19,
        }
    }

    /// Longest distance between keyframes, in seconds. The picture is mostly still, so keyframes
    /// dominate the size, and a capped file has few of them.
    fn keyframe_secs(self) -> u32 {
        match self {
            Quality::Share => 10,
            Quality::High => 2,
        }
    }

    fn audio_kbps(self) -> u64 {
        match self {
            Quality::Share => SHARE_AUDIO_KBPS,
            Quality::High => 192,
        }
    }

    /// Peak video bitrate in kbit/s that keeps the average of a clip of `secs` seconds within
    /// [`SHARE_VIDEO_KBPS`], the initial burst included.
    fn max_kbps(self, secs: f64) -> Option<u64> {
        let max = SHARE_VIDEO_KBPS as f64 * secs / (secs + BURST_SECS);
        (self == Quality::Share).then_some((max as u64).max(1))
    }

    /// Rough file size in bytes of a clip of `secs` seconds at `size`.
    pub fn estimate_bytes(self, size: (u32, u32), secs: f64, audio: bool) -> u64 {
        let video = match self {
            Quality::Share => SHARE_TYPICAL_KBPS,
            Quality::High => HIGH_TYPICAL_KBPS,
        };
        let audio = if audio { self.audio_kbps() } else { 0 };
        ((scale_kbps(video, size) + audio) as f64 * secs * 1000.0 / 8.0) as u64
    }
}

/// `kbps` at 1080×1920 scaled to the pixel count of `size`.
fn scale_kbps(kbps: u64, (w, h): (u32, u32)) -> u64 {
    kbps * u64::from(w) * u64::from(h) / (1080 * 1920)
}

/// Arguments (without the program name) that encode `fps` RGBA frames of `size` from stdin to
/// `out` at `quality`, for a clip of length `clip`.
///
/// Frames are sRGB, so they are converted to limited-range BT.709 YUV explicitly and tagged as
/// such; players assume BT.709 for HD video, and an untagged BT.601 conversion shifts colours.
/// `setparams` sets the primaries and transfer on the frames, as the encoder takes them from the
/// frames rather than from the output options once a filter has run.
/// Full chroma interpolation keeps coloured text edges sharp, and the auto-variance AQ spends
/// more bits on dark gradients, which otherwise flatten into bands.
pub fn build_args(
    out: &Path,
    size: (u32, u32),
    fps: u32,
    clip: Duration,
    quality: Quality,
    audio: Option<AudioInput<'_>>,
) -> Vec<String> {
    let clip = clip.as_secs_f64();
    let mut args: Vec<String> = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
    ]
    .map(str::to_owned)
    .to_vec();
    args.push(format!("{}x{}", size.0, size.1));
    args.extend([
        "-r".to_owned(),
        fps.to_string(),
        "-i".to_owned(),
        "-".to_owned(),
    ]);

    if let Some((path, start)) = audio {
        args.extend([
            "-ss".to_owned(),
            secs(start.as_secs_f64()),
            "-t".to_owned(),
            secs(clip),
            "-i".to_owned(),
            path.to_string_lossy().into_owned(),
            "-af".to_owned(),
            format!(
                "afade=t=in:st=0:d={FADE_IN},afade=t=out:st={}:d={FADE_OUT}",
                secs((clip - FADE_OUT).max(0.0))
            ),
            "-map".to_owned(),
            "0:v".to_owned(),
            "-map".to_owned(),
            "1:a".to_owned(),
        ]);
    }

    args.extend(
        [
            "-vf",
            "scale=out_color_matrix=bt709:out_range=tv:flags=lanczos+accurate_rnd+full_chroma_int,\
             format=yuv420p,setparams=color_primaries=bt709:color_trc=bt709",
            "-c:v",
            "libx264",
            "-preset",
            "medium",
            "-tune",
        ]
        .map(str::to_owned),
    );
    args.extend(quality.tune().iter().map(|&arg| arg.to_owned()));
    args.extend(["-crf".to_owned(), quality.crf().to_string()]);
    if let Some(max) = quality.max_kbps(clip) {
        args.extend([
            "-maxrate".to_owned(),
            format!("{max}k"),
            "-bufsize".to_owned(),
            format!("{}k", max * BUFFER_SECS),
        ]);
    }
    args.extend([
        "-x264-params".to_owned(),
        "aq-mode=3".to_owned(),
        "-g".to_owned(),
        (fps * quality.keyframe_secs()).to_string(),
        "-bf".to_owned(),
        "3".to_owned(),
    ]);
    args.extend(
        [
            "-pix_fmt",
            "yuv420p",
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-color_range",
            "tv",
        ]
        .map(str::to_owned),
    );
    if audio.is_some() {
        args.extend(["-c:a", "aac", "-b:a"].map(str::to_owned));
        args.push(format!("{}k", quality.audio_kbps()));
    }
    args.extend(["-movflags", "+faststart", "-shortest"].map(str::to_owned));
    args.push(out.to_string_lossy().into_owned());
    args
}

fn secs(s: f64) -> String {
    format!("{s:.3}")
}

/// A running ffmpeg process fed frames through its stdin.
pub struct Encoder {
    child: Child,
    stdin: Option<ChildStdin>,
    stderr: Option<JoinHandle<String>>,
}

impl Encoder {
    pub fn spawn(args: &[String]) -> Result<Self, String> {
        let mut child = Command::new("ffmpeg")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("failed to start ffmpeg: {e}"))?;
        let stdin = child.stdin.take();
        // Drained on a thread so a chatty ffmpeg never blocks on a full pipe.
        let stderr = child.stderr.take().map(|mut err| {
            thread::spawn(move || {
                let mut text = String::new();
                let _ = err.read_to_string(&mut text);
                text
            })
        });
        Ok(Self {
            child,
            stdin,
            stderr,
        })
    }

    pub fn write_frame(&mut self, rgba: &[u8]) -> Result<(), String> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Err("ffmpeg input already closed".to_owned());
        };
        if let Err(e) = stdin.write_all(rgba) {
            self.stdin = None;
            let _ = self.child.wait();
            return Err(self.error_text(&format!("ffmpeg stopped reading frames: {e}")));
        }
        Ok(())
    }

    /// Closes stdin and waits for ffmpeg to finish writing the file.
    pub fn finish(mut self) -> Result<(), String> {
        self.stdin = None;
        match self.child.wait() {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(self.error_text(&format!("ffmpeg exited with {status}"))),
            Err(e) => Err(format!("failed to wait for ffmpeg: {e}")),
        }
    }

    pub fn kill(mut self) {
        self.stdin = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// `fallback` followed by ffmpeg's last stderr line, if any.
    fn error_text(&mut self, fallback: &str) -> String {
        let stderr = self
            .stderr
            .take()
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        match stderr.lines().rev().find(|l| !l.trim().is_empty()) {
            Some(line) => format!("{fallback}: {}", line.trim()),
            None => fallback.to_owned(),
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        if self.stdin.take().is_some() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(args: &[String]) -> String {
        args.join(" ")
    }

    const VIDEO: &str = "-vf scale=out_color_matrix=bt709:out_range=tv:\
                         flags=lanczos+accurate_rnd+full_chroma_int,format=yuv420p,\
                         setparams=color_primaries=bt709:color_trc=bt709 \
                         -c:v libx264 -preset medium";
    const COLOUR: &str = "-x264-params aq-mode=3";
    const TAGS: &str = "-pix_fmt yuv420p -colorspace bt709 -color_primaries bt709 \
                        -color_trc bt709 -color_range tv";

    #[test]
    fn video_only_args() {
        let args = build_args(
            Path::new("/out/clip.mp4"),
            (1080, 1920),
            30,
            Duration::from_secs(30),
            Quality::High,
            None,
        );
        assert_eq!(
            joined(&args),
            format!(
                "-hide_banner -loglevel error -y -f rawvideo -pix_fmt rgba -s 1080x1920 -r 30 -i - \
                 {VIDEO} -tune film -crf 19 {COLOUR} -g 60 -bf 3 {TAGS} \
                 -movflags +faststart -shortest /out/clip.mp4"
            )
        );
    }

    #[test]
    fn audio_args() {
        let audio = Path::new("/music/a b/song.flac");
        let args = build_args(
            Path::new("out.mp4"),
            (1920, 1080),
            60,
            Duration::from_secs(30),
            Quality::High,
            Some((audio, Duration::from_millis(65_250))),
        );
        assert_eq!(
            joined(&args),
            format!(
                "-hide_banner -loglevel error -y -f rawvideo -pix_fmt rgba -s 1920x1080 -r 60 -i - \
                 -ss 65.250 -t 30.000 -i /music/a b/song.flac \
                 -af afade=t=in:st=0:d=0.4,afade=t=out:st=29.200:d=0.8 -map 0:v -map 1:a \
                 {VIDEO} -tune film -crf 19 {COLOUR} -g 120 -bf 3 {TAGS} -c:a aac -b:a 192k \
                 -movflags +faststart -shortest out.mp4"
            )
        );
        // The path stays one argument despite the space.
        assert!(args.contains(&"/music/a b/song.flac".to_owned()));
    }

    #[test]
    fn share_args() {
        let args = build_args(
            Path::new("out.mp4"),
            (1080, 1920),
            30,
            Duration::from_secs(30),
            Quality::Share,
            Some((Path::new("a.flac"), Duration::ZERO)),
        );
        assert_eq!(
            joined(&args),
            format!(
                "-hide_banner -loglevel error -y -f rawvideo -pix_fmt rgba -s 1080x1920 -r 30 -i - \
                 -ss 0.000 -t 30.000 -i a.flac \
                 -af afade=t=in:st=0:d=0.4,afade=t=out:st=29.200:d=0.8 -map 0:v -map 1:a \
                 {VIDEO} -tune animation -refs 4 -crf 20 -maxrate 1188k -bufsize 2376k {COLOUR} \
                 -g 300 -bf 3 {TAGS} -c:a aac -b:a 128k -movflags +faststart -shortest out.mp4"
            )
        );
    }

    #[test]
    fn the_share_cap_is_the_same_for_every_size_and_without_audio() {
        for size in [(1920, 1080), (1080, 1920), (1080, 1080)] {
            for audio in [None, Some((Path::new("a"), Duration::ZERO))] {
                let clip = Duration::from_secs(30);
                let args = build_args(Path::new("o"), size, 30, clip, Quality::Share, audio);
                let args = joined(&args);
                assert!(args.contains("-maxrate 1188k -bufsize 2376k"), "{args}");
            }
        }
    }

    #[test]
    fn a_share_clip_of_any_length_averages_at_most_1400_kbps() {
        for secs in [1.0, 5.0, 30.0, 90.0, 180.0] {
            let max = Quality::Share.max_kbps(secs).expect("cap") as f64;
            // The peak rate throughout, the 90% full buffer on top, audio and container.
            let average = max * (secs + 1.8) / secs + 128.0 + 12.0;
            assert!(average <= 1400.0, "{secs} s: {average}");
        }
        assert_eq!(Quality::Share.max_kbps(0.0), Some(1));
        assert_eq!(Quality::High.max_kbps(30.0), None);
    }

    #[test]
    fn share_is_the_default() {
        assert_eq!(Quality::default(), Quality::Share);
        assert_eq!(Quality::ALL[0], Quality::Share);
    }

    #[test]
    fn size_estimates() {
        let portrait = (1080, 1920);
        let bytes = |kbps: u64| kbps * 10 * 1000 / 8;
        for (quality, size, audio, kbps) in [
            (Quality::Share, portrait, false, 1100),
            (Quality::Share, portrait, true, 1100 + 128),
            (Quality::Share, (540, 960), false, 1100 / 4),
            (Quality::High, portrait, false, 4700),
            (Quality::High, portrait, true, 4700 + 192),
        ] {
            assert_eq!(quality.estimate_bytes(size, 10.0, audio), bytes(kbps));
        }
    }

    #[test]
    fn fade_out_never_starts_before_zero() {
        let args = build_args(
            Path::new("o.mp4"),
            (2, 2),
            30,
            Duration::from_millis(500),
            Quality::High,
            Some((Path::new("a"), Duration::ZERO)),
        );
        assert!(args
            .iter()
            .any(|a| a.ends_with("afade=t=out:st=0.000:d=0.8")));
    }
}
