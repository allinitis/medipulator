//! The encoding underneath the recipes (`recipe.rs`): the cut, the presets'
//! plans, and each codec's arguments.

use std::path::Path;

use crate::hw::Route;
use crate::media::Media;

/// How a video gets encoded.
#[derive(Clone, Copy, Debug)]
pub enum Plan {
    /// Constant quality.
    Quality { codec: Codec, crf: u8, max_side: u32, fps: Option<u32>, audio_kbps: u32 },
    /// Hits a size: the bitrate is worked out from the length, two passes.
    Size { bytes: u64, max_side: u32, audio_kbps: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    Hevc,
}

/// Which part of the file to use, in seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Trim {
    pub start: f64,
    /// None: to the end.
    pub end: Option<f64>,
}

impl Trim {
    pub fn is_whole(&self) -> bool {
        self.start <= 0.0 && self.end.is_none()
    }

    pub fn length(&self, m: &Media) -> f64 {
        (self.end.unwrap_or(m.duration).min(m.duration) - self.start).max(0.0)
    }

    /// ffmpeg's input options for it (before -i).
    pub fn input_args(&self, m: &Media) -> Vec<String> {
        let mut a = Vec::new();
        if self.start > 0.0 {
            a.extend(["-ss".to_string(), format!("{:.3}", self.start)]);
        }
        if self.end.is_some() {
            a.extend(["-t".to_string(), format!("{:.3}", self.length(m))]);
        }
        a
    }
}

/// NVENC at about the look of x264 at `crf`.
pub fn nvenc(crf: u8, route: Route) -> Vec<String> {
    let mut a: Vec<String> = ["-c:v", "h264_nvenc", "-preset", "p5", "-tune", "hq", "-rc", "vbr", "-b:v", "0"]
        .map(str::to_owned)
        .to_vec();
    a.extend(["-cq".into(), (crf + 6).to_string()]);
    a.extend(["-spatial-aq", "1", "-temporal-aq", "1"].map(str::to_owned));
    if route != Route::Card {
        a.extend(["-pix_fmt".into(), "yuv420p".into()]);
    }
    a
}

pub fn h264(crf: u8) -> Vec<String> {
    ["-c:v", "libx264", "-preset", "medium", "-crf", &crf.to_string(), "-pix_fmt", "yuv420p"]
        .map(str::to_owned)
        .to_vec()
}

pub fn x265(crf: u8) -> Vec<String> {
    [
        "-c:v", "libx265", "-preset", "medium", "-crf", &crf.to_string(), "-pix_fmt", "yuv420p", "-tag:v", "hvc1",
        "-x265-params", "log-level=error",
    ]
    .map(str::to_owned)
    .to_vec()
}

/// The scale (and fps) filter keeping the longest side within `max_side`.
pub fn video_filter(max_side: u32, fps: Option<u32>, route: Route) -> String {
    let scale = if route == Route::Card { "scale_cuda" } else { "scale" };
    let format = if route == Route::Card { ":format=nv12" } else { "" };
    let mut f = format!(
        "{scale}='min({max_side},iw)':'min({max_side},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2{format}"
    );
    if let Some(fps) = fps {
        f = format!("fps='min({fps},source_fps)',{f}");
    }
    f
}

/// For a size target: the longest side and the video bitrate (kbit/s) for
/// `secs` of result.
pub fn size_plan(bytes: u64, secs: f64, max_side: u32, audio_kbps: u32, m: &Media) -> (u32, f64) {
    let secs = secs.max(0.5);
    // 3% for the container, and a little under so it lands inside.
    let total_kbps = bytes as f64 * 8.0 / 1000.0 / secs * 0.95;
    let video_kbps = (total_kbps - audio_kbps as f64).max(80.0);
    // Fewer bits want fewer pixels: about 0.08 bits per pixel per frame at
    // 30 fps looks decent with x264.
    let pixels = video_kbps * 1000.0 / (0.08 * 30.0);
    let side_for_bits = ((pixels * 16.0 / 9.0).sqrt() as u32 / 2 * 2).clamp(320, max_side);
    let longest = m.width.max(m.height).max(2);
    (side_for_bits.min(longest), video_kbps)
}

/// For a sound file Medipulator can write back as itself: its extension.
pub fn sound_extension(input: &Path) -> Option<&'static str> {
    let ext = input.extension()?.to_string_lossy().to_lowercase();
    Some(match ext.as_str() {
        "mp3" => "mp3",
        "wav" => "wav",
        "flac" => "flac",
        "m4a" | "aac" => "m4a",
        "ogg" | "oga" => "ogg",
        "opus" => "opus",
        _ => return None,
    })
}

/// ffmpeg's sound encoder for that extension.
pub fn sound_codec(ext: &str) -> Vec<String> {
    let a: &[&str] = match ext {
        "wav" => &["-c:a", "pcm_s16le"],
        "flac" => &["-c:a", "flac"],
        "m4a" => &["-c:a", "aac", "-b:a", "192k"],
        "ogg" => &["-c:a", "libvorbis", "-q:a", "6"],
        "opus" => &["-c:a", "libopus", "-b:a", "128k"],
        _ => &["-c:a", "libmp3lame", "-q:a", "2"],
    };
    a.iter().map(|s| s.to_string()).collect()
}
