//! What a file is, as ffprobe sees it.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Video,
    Audio,
    Image,
}

impl Kind {
    pub fn noun(self, n: usize) -> &'static str {
        match (self, n == 1) {
            (Kind::Video, true) => "video",
            (Kind::Video, false) => "videos",
            (Kind::Audio, true) => "recording",
            (Kind::Audio, false) => "recordings",
            (Kind::Image, true) => "picture",
            (Kind::Image, false) => "pictures",
        }
    }

    /// The bubble's colour while it holds this kind of file.
    pub fn hue(self) -> f32 {
        match self {
            Kind::Video => 0.78,
            Kind::Audio => 0.38,
            Kind::Image => 0.11,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Media {
    pub path: PathBuf,
    pub kind: Kind,
    /// Seconds (0 for a still picture).
    pub duration: f64,
    /// Bytes on disk.
    pub size: u64,
    pub width: u32,
    pub height: u32,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub has_audio: bool,
    /// Recorded sideways (or upside down), turned upright on decoding.
    pub rotated: bool,
    /// The rotation tag: anticlockwise degrees the picture is turned when
    /// shown (width and height above are as shown).
    pub rotation: f64,
}

impl Media {
    pub fn name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

pub fn probe(path: &Path) -> Result<Media> {
    let out = crate::platform::tool("ffprobe")
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"])
        .arg(path)
        .output()
        .with_context(crate::platform::no_ffmpeg)?;
    if !out.status.success() {
        bail!("not a media file ({})", String::from_utf8_lossy(&out.stderr).trim());
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).context("ffprobe's answer")?;
    let format = &json["format"];
    let format_name = format["format_name"].as_str().unwrap_or_default();
    let duration = format["duration"].as_str().and_then(|d| d.parse().ok()).unwrap_or(0.0);
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);

    let streams = json["streams"].as_array().cloned().unwrap_or_default();
    // Cover art in an MP3 shows up as a video stream; it isn't one.
    let video = streams.iter().find(|s| {
        s["codec_type"] == "video" && s["disposition"]["attached_pic"].as_i64().unwrap_or(0) == 0
    });
    let audio = streams.iter().find(|s| s["codec_type"] == "audio");

    let still = format_name == "image2"
        || format_name.ends_with("_pipe")
        || (video.is_some() && audio.is_none() && duration < 0.05);
    let kind = match (video, audio) {
        (Some(_), _) if still => Kind::Image,
        (Some(_), _) => Kind::Video,
        (None, Some(_)) => Kind::Audio,
        (None, None) => bail!("no picture or sound in it"),
    };
    let dim = |key: &str| video.and_then(|v| v[key].as_u64()).unwrap_or(0) as u32;
    // Phones record sideways and say so; ffmpeg turns the picture upright
    // when decoding, so report the upright size.
    let rotation = video
        .and_then(|v| {
            v["side_data_list"]
                .as_array()
                .and_then(|l| l.iter().find_map(|d| d["rotation"].as_f64()))
                .or_else(|| v["tags"]["rotate"].as_str().and_then(|r| r.parse().ok()))
        })
        .unwrap_or(0.0);
    let sideways = (rotation.abs() - 90.0).abs() < 1.0;
    let (width, height) = if sideways { (dim("height"), dim("width")) } else { (dim("width"), dim("height")) };
    Ok(Media {
        path: path.to_path_buf(),
        kind,
        duration: if kind == Kind::Image { 0.0 } else { duration },
        size,
        width,
        height,
        video_codec: video.and_then(|v| v["codec_name"].as_str()).map(str::to_owned),
        audio_codec: audio.and_then(|a| a["codec_name"].as_str()).map(str::to_owned),
        has_audio: audio.is_some(),
        rotated: rotation.abs() > 1.0,
        rotation,
    })
}

pub fn human_size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.0} MB", b / 1e6)
    } else if b >= 1e3 {
        format!("{:.0} kB", b / 1e3)
    } else {
        format!("{bytes} B")
    }
}

pub fn human_duration(secs: f64) -> String {
    let s = secs.round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}
