//! The things Medipulator can do to a file, each an ffmpeg recipe. They are
//! named for what you want ("for email", "just the sound"), not for codecs.
//!
//! Two families: *presets* ("for …": a video made for somewhere) and
//! *conversions* ("into …": another kind of file).

use std::path::{Path, PathBuf};

use crate::hw::Route;
use crate::media::{Kind, Media};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Verb {
    // --- for … ---
    /// Small and good-looking: H.264, at most 1920 px. (Was "Shrink".)
    Web,
    WhatsApp,
    /// Fits under 25 MB, whatever it takes.
    Email,
    /// Fits under 10 MB (Discord's free limit).
    Discord,
    /// 1080 px wide, 30 fps, the bitrate Instagram likes.
    Instagram,
    /// Upload quality: barely touched.
    YouTube,
    /// Keeping: HEVC, about half the size at the same look.
    Archive,
    // --- into … ---
    Mp4,
    AudioMp3,
    AudioWav,
    /// A short silent loop for the web.
    AnimatedWebp,
    /// A still picture as WebP.
    Webp,
    // --- words and pauses (speech) ---
    /// The pauses cut out (video or sound).
    Tighten,
    /// An .srt beside it.
    Subtitles,
    /// The video with its captions drawn in.
    Captioned,
    /// What was said, as text.
    Transcript,
}

pub const PRESETS: [Verb; 7] =
    [Verb::Web, Verb::WhatsApp, Verb::Email, Verb::Discord, Verb::Instagram, Verb::YouTube, Verb::Archive];
pub const CONVERSIONS: [Verb; 5] = [Verb::AudioMp3, Verb::Mp4, Verb::AnimatedWebp, Verb::AudioWav, Verb::Webp];
/// Working with what's said.
pub const SPEECH: [Verb; 4] = [Verb::Tighten, Verb::Captioned, Verb::Subtitles, Verb::Transcript];

pub fn all() -> impl Iterator<Item = Verb> {
    PRESETS.into_iter().chain(CONVERSIONS).chain(SPEECH)
}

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

impl Verb {
    /// The word used on the command line and in Nautilus scripts.
    pub fn id(self) -> &'static str {
        match self {
            Verb::Web => "shrink",
            Verb::WhatsApp => "whatsapp",
            Verb::Email => "email",
            Verb::Discord => "discord",
            Verb::Instagram => "instagram",
            Verb::YouTube => "youtube",
            Verb::Archive => "archive",
            Verb::Mp4 => "mp4",
            Verb::AudioMp3 => "mp3",
            Verb::AudioWav => "wav",
            Verb::AnimatedWebp => "loop",
            Verb::Webp => "webp",
            Verb::Tighten => "tighten",
            Verb::Subtitles => "srt",
            Verb::Captioned => "captions",
            Verb::Transcript => "transcript",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        all().find(|v| v.id() == s)
    }

    /// Needs the speech model.
    pub fn listens(self) -> bool {
        matches!(self, Verb::Subtitles | Verb::Captioned | Verb::Transcript)
    }

    pub fn is_preset(self) -> bool {
        PRESETS.contains(&self)
    }

    pub fn label(self) -> &'static str {
        match self {
            Verb::Web => "Smaller",
            Verb::WhatsApp => "WhatsApp",
            Verb::Email => "Email",
            Verb::Discord => "Discord",
            Verb::Instagram => "Instagram",
            Verb::YouTube => "YouTube",
            Verb::Archive => "Archive",
            Verb::Mp4 => "MP4",
            Verb::AudioMp3 => "Just the sound",
            Verb::AudioWav => "Sound as WAV",
            Verb::AnimatedWebp => "Web loop",
            Verb::Webp => "WebP",
            Verb::Tighten => "No pauses",
            Verb::Subtitles => "Subtitles",
            Verb::Captioned => "Captioned",
            Verb::Transcript => "Transcript",
        }
    }

    /// A few words under the label.
    pub fn hint(self) -> &'static str {
        match self {
            Verb::Web => "H.264 · ≤1920 px",
            Verb::WhatsApp => "720p · small",
            Verb::Email => "under 25 MB",
            Verb::Discord => "under 10 MB",
            Verb::Instagram => "≤1920 px · 30 fps",
            Verb::YouTube => "upload quality",
            Verb::Archive => "HEVC · half the size",
            Verb::Mp4 => "plays anywhere",
            Verb::AudioMp3 => "MP3",
            Verb::AudioWav => "lossless",
            Verb::AnimatedWebp => "animated WebP · silent",
            Verb::Webp => "quality 82",
            Verb::Tighten => "the silences cut out",
            Verb::Subtitles => "SRT · English",
            Verb::Captioned => "words drawn in · English",
            Verb::Transcript => "text · English",
        }
    }

    /// The name used for the Nautilus script.
    pub fn script_name(self) -> String {
        match self {
            Verb::Web => "Smaller video".into(),
            v if v.is_preset() => format!("Video for {}", v.label()),
            Verb::Mp4 => "Make MP4".into(),
            Verb::AudioMp3 => "Just the sound (MP3)".into(),
            Verb::AudioWav => "Sound as WAV".into(),
            Verb::AnimatedWebp => "Web loop (animated WebP)".into(),
            Verb::Tighten => "Cut out the pauses".into(),
            Verb::Subtitles => "Subtitles (SRT)".into(),
            Verb::Captioned => "Video with captions".into(),
            Verb::Transcript => "Transcript (text)".into(),
            _ => "Picture to WebP".into(),
        }
    }

    pub fn plan(self) -> Option<Plan> {
        use Codec::*;
        Some(match self {
            Verb::Web => Plan::Quality { codec: H264, crf: 26, max_side: 1920, fps: None, audio_kbps: 128 },
            Verb::WhatsApp => Plan::Quality { codec: H264, crf: 28, max_side: 1280, fps: Some(30), audio_kbps: 96 },
            Verb::Email => Plan::Size { bytes: 24_000_000, max_side: 1920, audio_kbps: 96 },
            Verb::Discord => Plan::Size { bytes: 9_500_000, max_side: 1280, audio_kbps: 64 },
            Verb::Instagram => Plan::Quality { codec: H264, crf: 21, max_side: 1920, fps: Some(30), audio_kbps: 192 },
            Verb::YouTube => Plan::Quality { codec: H264, crf: 18, max_side: 3840, fps: None, audio_kbps: 256 },
            Verb::Archive => Plan::Quality { codec: Hevc, crf: 24, max_side: 7680, fps: None, audio_kbps: 160 },
            _ => return None,
        })
    }

    pub fn fits(self, m: &Media) -> bool {
        let ext = m.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        match self {
            v if v.is_preset() => m.kind == Kind::Video,
            Verb::AnimatedWebp => m.kind == Kind::Video,
            Verb::Mp4 => m.kind == Kind::Video && ext != "mp4",
            Verb::AudioMp3 => m.has_audio && m.kind != Kind::Image && ext != "mp3",
            Verb::AudioWav => m.has_audio && m.kind != Kind::Image && ext != "wav",
            Verb::Tighten | Verb::Subtitles | Verb::Transcript => m.has_audio && m.kind != Kind::Image,
            Verb::Captioned => m.has_audio && m.kind == Kind::Video,
            _ => m.kind == Kind::Image && ext != "webp",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Verb::AudioMp3 => "mp3",
            Verb::AudioWav => "wav",
            Verb::AnimatedWebp | Verb::Webp => "webp",
            Verb::Subtitles => "srt",
            Verb::Transcript => "txt",
            _ => "mp4",
        }
    }

    fn suffix(self) -> String {
        match self {
            Verb::Web => " (small)".into(),
            Verb::AnimatedWebp => " (loop)".into(),
            Verb::Tighten => " (tight)".into(),
            Verb::Captioned => " (captioned)".into(),
            v if v.is_preset() => format!(" ({})", v.label().to_lowercase()),
            _ => String::new(),
        }
    }

    /// The result's extension for this input.
    pub fn output_extension(self, input: &Path) -> &'static str {
        match self {
            Verb::Tighten => sound_extension(input).unwrap_or("mp4"),
            _ => self.extension(),
        }
    }

    /// Where the result goes: beside the original, never over anything;
    /// called `name` (no extension) if given.
    pub fn output_named(self, input: &Path, trim: &Trim, name: Option<&str>) -> PathBuf {
        if let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) {
            let dir = input.parent().unwrap_or(Path::new("."));
            let ext = self.output_extension(input);
            let clean: String = name.chars().map(|c| if c == '/' || c == '\0' { '-' } else { c }).collect();
            let mut out = dir.join(format!("{clean}.{ext}"));
            let mut n = 2;
            while out.exists() || out == input {
                out = dir.join(format!("{clean} {n}.{ext}"));
                n += 1;
            }
            return out;
        }
        self.default_output(input, trim)
    }

    fn default_output(self, input: &Path, trim: &Trim) -> PathBuf {
        let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "output".into());
        let dir = input.parent().unwrap_or(Path::new("."));
        let ext = match self {
            // Sound stays the kind of sound it was.
            Verb::Tighten => sound_extension(input).unwrap_or("mp4"),
            _ => self.extension(),
        };
        let cut = if trim.is_whole() { "" } else { " (cut)" };
        let base = format!("{stem}{cut}{}", self.suffix());
        let mut out = dir.join(format!("{base}.{ext}"));
        let mut n = 2;
        while out.exists() || out == input {
            out = dir.join(format!("{base} {n}.{ext}"));
            n += 1;
        }
        out
    }

    /// The ffmpeg passes, each the arguments after the input and before the
    /// output. A two-pass encode gives two; the first writes nowhere.
    pub fn passes(self, m: &Media, trim: &Trim, passlog: &Path, route: Route) -> Vec<Vec<String>> {
        let s = |v: &[&str]| v.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        if let Some(plan) = self.plan() {
            return video_passes(plan, m, trim, passlog, route);
        }
        vec![match self {
            Verb::Mp4 => {
                let v_ok = matches!(m.video_codec.as_deref(), Some("h264" | "hevc"));
                let a_ok = matches!(m.audio_codec.as_deref(), None | Some("aac" | "mp3"));
                let mut a = s(&["-map", "0:v:0", "-map", "0:a:0?"]);
                a.extend(if v_ok {
                    s(&["-c:v", "copy"])
                } else if route.on_card() {
                    nvenc(20, route)
                } else {
                    h264(20)
                });
                a.extend(if a_ok { s(&["-c:a", "copy"]) } else { s(&["-c:a", "aac", "-b:a", "192k"]) });
                a.extend(s(&["-movflags", "+faststart"]));
                a
            }
            Verb::AudioMp3 => s(&["-vn", "-map", "0:a:0", "-c:a", "libmp3lame", "-q:a", "2"]),
            Verb::AudioWav => s(&["-vn", "-map", "0:a:0", "-c:a", "pcm_s16le"]),
            Verb::AnimatedWebp => s(&[
                "-an", "-vf", "fps=12,scale='min(480,iw)':-2:flags=lanczos",
                "-c:v", "libwebp_anim", "-loop", "0", "-quality", "70",
            ]),
            _ => s(&["-c:v", "libwebp", "-quality", "82"]),
        }]
    }

    /// A rough guess at the result's size, where one is cheap. (Quality
    /// presets are guessed by encoding a sample: see `job::sample`.)
    pub fn quick_estimate(self, m: &Media, trim: &Trim) -> Option<u64> {
        let secs = trim.length(m);
        let bytes_at = |kbps: f64| Some((secs * kbps * 1000.0 / 8.0) as u64);
        match self.plan() {
            Some(Plan::Size { bytes, .. }) => return Some(bytes.min(m.size)),
            Some(_) => return None,
            None => {}
        }
        match self {
            Verb::AudioMp3 => bytes_at(190.0),
            Verb::AudioWav => bytes_at(1411.0),
            Verb::Mp4 if matches!(m.video_codec.as_deref(), Some("h264" | "hevc")) && m.duration > 0.0 => {
                Some((m.size as f64 * secs / m.duration) as u64)
            }
            _ => None,
        }
    }
}

impl Verb {
    /// Whether the graphics card may make it. Size targets and Archive stay
    /// on the processor: there, every byte's worth matters more than time
    /// (x264/x265 look as good as NVENC in about 20% fewer bytes).
    pub fn uses_card(self, m: &Media) -> bool {
        match self.plan() {
            Some(Plan::Quality { codec: Codec::H264, .. }) => true,
            Some(_) => false,
            None => self == Verb::Mp4 && !matches!(m.video_codec.as_deref(), Some("h264" | "hevc")),
        }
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

fn h264(crf: u8) -> Vec<String> {
    ["-c:v", "libx264", "-preset", "medium", "-crf", &crf.to_string(), "-pix_fmt", "yuv420p"]
        .map(str::to_owned)
        .to_vec()
}

/// The scale (and fps) filter keeping the longest side within `max_side`.
fn video_filter(max_side: u32, fps: Option<u32>, route: Route) -> String {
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

fn video_passes(plan: Plan, m: &Media, trim: &Trim, passlog: &Path, route: Route) -> Vec<Vec<String>> {
    let s = |v: &[&str]| v.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    let maps = s(&["-map", "0:v:0", "-map", "0:a:0?"]);
    match plan {
        Plan::Quality { codec, crf, max_side, fps, audio_kbps } => {
            let mut a = maps;
            a.extend(["-vf".into(), video_filter(max_side, fps, route)]);
            match codec {
                Codec::H264 if route.on_card() => a.extend(nvenc(crf, route)),
                Codec::H264 => a.extend(h264(crf)),
                Codec::Hevc => a.extend(
                    ["-c:v", "libx265", "-preset", "medium", "-crf", &crf.to_string(), "-pix_fmt", "yuv420p", "-tag:v", "hvc1", "-x265-params", "log-level=error"]
                        .map(str::to_owned),
                ),
            }
            a.extend(["-c:a".into(), "aac".into(), "-b:a".into(), format!("{audio_kbps}k")]);
            a.extend(s(&["-movflags", "+faststart"]));
            vec![a]
        }
        Plan::Size { bytes, max_side, audio_kbps } => {
            let secs = trim.length(m).max(0.5);
            let audio_kbps = if m.has_audio { audio_kbps } else { 0 };
            // 3% for the container, and a little under so it lands inside.
            let total_kbps = bytes as f64 * 8.0 / 1000.0 / secs * 0.95;
            let video_kbps = (total_kbps - audio_kbps as f64).max(80.0);
            // Fewer bits want fewer pixels: about 0.08 bits per pixel per frame
            // at 30 fps looks decent with x264.
            let pixels = video_kbps * 1000.0 / (0.08 * 30.0);
            let side_for_bits = ((pixels * 16.0 / 9.0).sqrt() as u32 / 2 * 2).clamp(320, max_side);
            let longest = m.width.max(m.height).max(2);
            let side = side_for_bits.min(longest);
            let vf = video_filter(side, Some(30), Route::Software);
            let log = passlog.to_string_lossy().into_owned();
            let common = |pass: &str| {
                let mut a = Vec::new();
                a.extend(["-vf".into(), vf.clone()]);
                a.extend(s(&["-c:v", "libx264", "-preset", "medium", "-pix_fmt", "yuv420p"]));
                a.extend(["-b:v".into(), format!("{video_kbps:.0}k")]);
                a.extend(["-maxrate".into(), format!("{:.0}k", video_kbps * 1.5)]);
                a.extend(["-bufsize".into(), format!("{:.0}k", video_kbps * 2.0)]);
                a.extend(["-pass".into(), pass.into(), "-passlogfile".into(), log.clone()]);
                a
            };
            let mut first = s(&["-map", "0:v:0"]);
            first.extend(common("1"));
            first.extend(s(&["-an", "-f", "null"]));
            let mut second = maps;
            second.extend(common("2"));
            if audio_kbps > 0 {
                second.extend(["-c:a".into(), "aac".into(), "-b:a".into(), format!("{audio_kbps}k")]);
            }
            second.extend(s(&["-movflags", "+faststart"]));
            vec![first, second]
        }
    }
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
