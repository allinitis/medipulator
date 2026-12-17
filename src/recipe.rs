//! What to make of a file: a recipe. One **output** (what it becomes: "as
//! WhatsApp", "just the sound"), any number of **actions** (changes to the
//! content: pauses cut, captions drawn in), and any number of **extras** (side
//! files written beside the output: subtitles, a transcript, the sound).
//!
//! A recipe turns into one ffmpeg graph. Video: trim → cut pauses → picture
//! actions → speed → caption burn → output scale/fps → encode. Sound: trim →
//! cut pauses → cleanup → levelling → speed → final loudness → limiter →
//! encode. Side files come from the same edited timeline, so subtitles match
//! the output, not the source.
//!
//! On the command line a recipe is written with `+`: `whatsapp+tighten+captions+srt`.
//! The old single verbs (`shrink`, `mp3`, `tighten`, `srt` …) are recipes too.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::hw::Route;
use crate::media::{Kind, Media};
use crate::speech::Word;
use crate::verbs::{self, Codec, Plan, Trim};

// ------------------------------------------------------------------ output

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SoundFormat {
    Mp3,
    Wav,
    Flac,
}

impl SoundFormat {
    pub fn ext(self) -> &'static str {
        match self {
            SoundFormat::Mp3 => "mp3",
            SoundFormat::Wav => "wav",
            SoundFormat::Flac => "flac",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SoundFormat::Mp3 => "MP3",
            SoundFormat::Wav => "WAV",
            SoundFormat::Flac => "FLAC",
        }
    }

    /// The next one round (the droplet's inline choice).
    pub fn next(self) -> Self {
        match self {
            SoundFormat::Mp3 => SoundFormat::Wav,
            SoundFormat::Wav => SoundFormat::Flac,
            SoundFormat::Flac => SoundFormat::Mp3,
        }
    }

    pub fn prev(self) -> Self {
        self.next().next()
    }

    /// The input's own format, if it's one of these.
    pub fn of(path: &Path) -> Option<Self> {
        match verbs::sound_extension(path)? {
            "mp3" => Some(SoundFormat::Mp3),
            "wav" => Some(SoundFormat::Wav),
            "flac" => Some(SoundFormat::Flac),
            _ => None,
        }
    }
}

/// How a song is split into stems (`Output::Stems`): which Demucs model,
/// and into what.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Split {
    /// Vocals, drums, bass, other (htdemucs): quick.
    Four,
    /// The same four, with the fine-tuned models (htdemucs_ft): about four
    /// times slower, a little cleaner.
    Finest,
    /// Adds guitar and piano (htdemucs_6s). The piano is the weak one.
    Six,
    /// Vocals and everything else: a cappella and karaoke.
    Vocals,
}

impl Split {
    pub const ALL: [Split; 4] = [Split::Four, Split::Finest, Split::Six, Split::Vocals];

    pub fn id(self) -> &'static str {
        match self {
            Split::Four => "stems",
            Split::Finest => "stems-finest",
            Split::Six => "stems-6",
            Split::Vocals => "stems-vocals",
        }
    }

    /// The chip's word.
    pub fn label(self) -> &'static str {
        match self {
            Split::Four => "4 parts",
            Split::Finest => "4 · finest",
            Split::Six => "6 parts",
            Split::Vocals => "voice + band",
        }
    }

    /// The Demucs model.
    pub fn model(self) -> &'static str {
        match self {
            Split::Four | Split::Vocals => "htdemucs",
            Split::Finest => "htdemucs_ft",
            Split::Six => "htdemucs_6s",
        }
    }

    /// The parts it makes, in Demucs's own names.
    pub fn stems(self) -> &'static [&'static str] {
        match self {
            Split::Four | Split::Finest => &["vocals", "drums", "bass", "other"],
            Split::Six => &["vocals", "drums", "bass", "guitar", "piano", "other"],
            Split::Vocals => &["vocals", "no_vocals"],
        }
    }

    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|&s| s == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|&s| s == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

/// What the file becomes. Exactly one per recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Output {
    /// Several videos (or recordings) stitched into one.
    Join,
    /// H.264 CRF 26, ≤1920 px. Not the smallest (the old "Smaller" was wrong).
    Good,
    WhatsApp,
    /// Under 25 MB, whatever it takes.
    Email,
    /// Under 10 MB.
    Discord,
    Instagram,
    YouTube,
    /// HEVC, about half the size at the same look.
    Archive,
    /// MP4, otherwise as it is (stream copy when nothing changes).
    Mp4,
    Sound(SoundFormat),
    /// The sound split into its parts (Demucs), in a folder with a page
    /// that plays them together.
    Stems(Split),
    /// A short silent animated WebP.
    Loop,
    /// A still picture as WebP.
    Webp,
}

/// Every output, in the order of the column's slots.
pub const OUTPUTS: [Output; 13] = [
    Output::Join,
    Output::Good,
    Output::WhatsApp,
    Output::Email,
    Output::Discord,
    Output::Instagram,
    Output::YouTube,
    Output::Archive,
    Output::Mp4,
    Output::Sound(SoundFormat::Mp3),
    Output::Stems(Split::Four),
    Output::Loop,
    Output::Webp,
];

impl Output {
    /// Its slot in the column (the sound's format doesn't move it).
    pub fn slot(self) -> usize {
        let same = |o: Output| match (o, self) {
            (Output::Sound(_), Output::Sound(_)) | (Output::Stems(_), Output::Stems(_)) => true,
            (a, b) => a == b,
        };
        OUTPUTS.iter().position(|&o| same(o)).unwrap_or(0)
    }

    /// The word for it on the command line and in recipes.
    pub fn id(self) -> &'static str {
        match self {
            Output::Join => "join",
            Output::Good => "good",
            Output::WhatsApp => "whatsapp",
            Output::Email => "email",
            Output::Discord => "discord",
            Output::Instagram => "instagram",
            Output::YouTube => "youtube",
            Output::Archive => "archive",
            Output::Mp4 => "mp4",
            Output::Sound(f) => f.ext(),
            Output::Stems(s) => s.id(),
            Output::Loop => "loop",
            Output::Webp => "webp",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            // The old name.
            "shrink" | "small" => return Some(Output::Good),
            "sound" => return Some(Output::Sound(SoundFormat::Mp3)),
            "wav" => return Some(Output::Sound(SoundFormat::Wav)),
            "flac" => return Some(Output::Sound(SoundFormat::Flac)),
            _ => {}
        }
        if let Some(s) = Split::ALL.into_iter().find(|sp| sp.id() == s) {
            return Some(Output::Stems(s));
        }
        OUTPUTS.into_iter().find(|o| o.id() == s && *o != Output::Join)
    }

    pub fn label(self) -> &'static str {
        match self {
            Output::Join => "Join",
            Output::Good => "Good and small",
            Output::WhatsApp => "WhatsApp",
            Output::Email => "Email",
            Output::Discord => "Discord",
            Output::Instagram => "Instagram",
            Output::YouTube => "YouTube",
            Output::Archive => "Archive",
            Output::Mp4 => "MP4 (as is)",
            Output::Sound(_) => "Just the sound",
            Output::Stems(_) => "Stems",
            Output::Loop => "Web loop",
            Output::Webp => "WebP",
        }
    }

    /// How it reads at the start of the sentence under the bubble.
    pub fn phrase(self) -> String {
        match self {
            Output::Join => "Joined".into(),
            Output::Good => "Good and small".into(),
            Output::Email => "For email".into(),
            Output::Archive => "To keep".into(),
            Output::Mp4 => "As MP4".into(),
            Output::Sound(f) => format!("Just the sound, as {}", f.label()),
            Output::Stems(s) => format!("As stems, {}", s.label()),
            Output::Loop => "As a web loop".into(),
            o => format!("As {}", o.label()),
        }
    }

    /// Said on hover, under the sentence.
    pub fn hint(self) -> &'static str {
        match self {
            Output::Join => "one after another, in the order along the top",
            Output::Good => "H.264 · at most 1920 px · looks good, a fair size",
            Output::WhatsApp => "720p · 30 fps · small",
            Output::Email => "fits under 25 MB, whatever it takes",
            Output::Discord => "fits under 10 MB",
            Output::Instagram => "at most 1920 px · 30 fps · the bitrate it likes",
            Output::YouTube => "upload quality: barely touched",
            Output::Archive => "HEVC · about half the size at the same look",
            Output::Mp4 => "plays anywhere · copied untouched when nothing changes",
            Output::Sound(SoundFormat::Mp3) => "MP3 · scroll or click the format for WAV or FLAC",
            Output::Sound(_) => "lossless · scroll or click the format to change it",
            Output::Stems(Split::Four) => "vocals, drums, bass, other · a page that plays them · scroll or click for more",
            Output::Stems(Split::Finest) => "the same four, cleaner · about four times slower",
            Output::Stems(Split::Six) => "adds guitar and piano · the piano is the weakest",
            Output::Stems(Split::Vocals) => "the voice, and everything else: a cappella and karaoke",
            Output::Loop => "animated WebP · silent · 480 px",
            Output::Webp => "quality 82",
        }
    }

    pub fn plan(self) -> Option<Plan> {
        use Codec::*;
        Some(match self {
            Output::Good => Plan::Quality { codec: H264, crf: 26, max_side: 1920, fps: None, audio_kbps: 128 },
            Output::WhatsApp => Plan::Quality { codec: H264, crf: 28, max_side: 1280, fps: Some(30), audio_kbps: 96 },
            Output::Email => Plan::Size { bytes: 24_000_000, max_side: 1920, audio_kbps: 96 },
            Output::Discord => Plan::Size { bytes: 9_500_000, max_side: 1280, audio_kbps: 64 },
            Output::Instagram => Plan::Quality { codec: H264, crf: 21, max_side: 1920, fps: Some(30), audio_kbps: 192 },
            Output::YouTube => Plan::Quality { codec: H264, crf: 18, max_side: 3840, fps: None, audio_kbps: 256 },
            Output::Archive => Plan::Quality { codec: Hevc, crf: 24, max_side: 7680, fps: None, audio_kbps: 160 },
            _ => return None,
        })
    }

    /// Whether it can be made from this kind of file at all. (Join is
    /// offered by the studio when every file is alike.)
    pub fn fits(self, m: &Media) -> bool {
        match self {
            Output::Join => false,
            Output::Sound(_) | Output::Stems(_) => m.has_audio && m.kind != Kind::Image,
            Output::Webp => m.kind == Kind::Image,
            _ => m.kind == Kind::Video,
        }
    }

    /// When making it would only copy the file (nothing cut or changed):
    /// why it's pointless.
    pub fn already(self, m: &Media) -> Option<&'static str> {
        let ext = m.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        match self {
            Output::Mp4 if ext == "mp4" => Some("it's already an MP4: add a cut or an edit"),
            Output::Sound(f) if ext == f.ext() => Some("it's already that: add a cut or an edit"),
            Output::Webp if ext == "webp" => Some("it's already a WebP"),
            _ => None,
        }
    }

    /// Makes a video (not sound alone, not a picture).
    pub fn is_video(self) -> bool {
        !matches!(self, Output::Sound(_) | Output::Stems(_) | Output::Webp | Output::Join)
    }

    pub fn extension(self) -> &'static str {
        match self {
            Output::Sound(f) => f.ext(),
            // A folder.
            Output::Stems(_) => "",
            Output::Loop | Output::Webp => "webp",
            _ => "mp4",
        }
    }

    /// A word for the file name: "clip (whatsapp).mp4".
    fn suffix(self) -> Option<String> {
        match self {
            Output::Good => Some("small".into()),
            Output::Loop => Some("loop".into()),
            Output::Stems(_) => Some("stems".into()),
            o if o.plan().is_some() => Some(o.label().to_lowercase()),
            _ => None,
        }
    }

    /// Whether the graphics card may make it. Size targets and Archive stay
    /// on the processor: there, every byte's worth matters more than time.
    pub fn uses_card(self, m: &Media, plain: bool) -> bool {
        match self.plan() {
            Some(Plan::Quality { codec: Codec::H264, .. }) => true,
            Some(_) => false,
            None => self == Output::Mp4 && (!plain || !copyable(m)),
        }
    }

    /// A guess at the size from `secs` of edited output, where one is cheap
    /// (`plain`: nothing changes but the cut). Others are guessed by encoding
    /// a sample (`job::weigh`).
    pub fn quick_estimate(self, m: &Media, secs: f64, plain: bool) -> Option<u64> {
        let bytes_at = |kbps: f64| Some((secs * kbps * 1000.0 / 8.0) as u64);
        let share = if m.duration > 0.0 { secs / m.duration } else { 1.0 };
        match (self, self.plan()) {
            (_, Some(Plan::Size { bytes, .. })) => Some(bytes.min((m.size as f64 * share) as u64).max(1)),
            (_, Some(_)) => None,
            (Output::Sound(SoundFormat::Mp3), _) => bytes_at(190.0),
            (Output::Sound(SoundFormat::Wav), _) => bytes_at(1411.0),
            (Output::Sound(SoundFormat::Flac), _) => bytes_at(850.0),
            // The parts and the original as MP3s for the page, the parts as
            // WAV beside them.
            (Output::Stems(s), _) => {
                let n = s.stems().len() as f64;
                bytes_at(192.0 * (n + 1.0) + 1411.0 * n)
            }
            (Output::Mp4, _) if plain && copyable(m) => Some((m.size as f64 * share) as u64),
            _ => None,
        }
    }

    /// Whether a sample encode is how its size is guessed (and it can be
    /// compared by eye).
    pub fn samples(self, plain: bool, m: &Media) -> bool {
        match self {
            o if o.plan().is_some() => true,
            Output::Mp4 => !(plain && copyable(m)),
            Output::Loop => true,
            _ => false,
        }
    }
}

/// Its picture can go into an MP4 untouched.
fn copyable(m: &Media) -> bool {
    matches!(m.video_codec.as_deref(), Some("h264" | "hevc"))
}

// ----------------------------------------------------------------- actions

/// A change to the content. Any number per recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Action {
    /// The pauses cut out.
    Tighten,
    /// What's said, drawn into the picture.
    Captions,
    /// Every voice as loud as the others.
    LevelVoices,
    /// Brought to the loudness where it's going expects.
    Normalise,
    /// Steady background noise turned down.
    CleanUp,
    /// Mains hum and rumble taken out.
    RemoveHum,
    /// The side that has the sound, in both.
    BothEars,
    /// The user's own curve.
    Eq,
    /// The shake smoothed out.
    Stabilise,
    /// Turned a quarter, a half, or mirrored.
    Turn,
    /// Cropped to another shape (9:16, 4:5, 1:1, 16:9).
    Reframe,
    /// Faster or slower.
    Speed,
    /// A gentle lift for dark footage.
    Brighten,
    /// Exposure, contrast, warmth … the user's own, on dials.
    Colour,
    /// In from black and out to black, the sound too.
    Fade,
    /// Flattened peaks rebuilt where the recording distorted.
    Declip,
    /// Sharp "s" sounds softened.
    DeEss,
}

/// In the order of the column's slots.
pub const ACTIONS: [Action; 17] = [
    Action::Tighten,
    Action::Captions,
    Action::Stabilise,
    Action::Turn,
    Action::Reframe,
    Action::Speed,
    Action::Brighten,
    Action::Colour,
    Action::Fade,
    Action::LevelVoices,
    Action::Normalise,
    Action::CleanUp,
    Action::RemoveHum,
    Action::BothEars,
    Action::Eq,
    Action::Declip,
    Action::DeEss,
];

impl Action {
    pub fn id(self) -> &'static str {
        match self {
            Action::Tighten => "tighten",
            Action::Captions => "captions",
            Action::LevelVoices => "level",
            Action::Normalise => "normalise",
            Action::CleanUp => "clean",
            Action::RemoveHum => "dehum",
            Action::BothEars => "both-ears",
            Action::Eq => "eq",
            Action::Declip => "declip",
            Action::DeEss => "deess",
            Action::Stabilise => "stabilise",
            Action::Turn => "turn",
            Action::Reframe => "reframe",
            Action::Speed => "speed",
            Action::Brighten => "brighten",
            Action::Colour => "colour",
            Action::Fade => "fade",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::Tighten => "No pauses",
            Action::Captions => "Captions",
            Action::LevelVoices => "Level voices",
            Action::Normalise => "Normalise",
            Action::CleanUp => "Clean up",
            Action::RemoveHum => "Remove hum",
            Action::BothEars => "Both ears",
            Action::Eq => "EQ",
            Action::Declip => "Repair clipping",
            Action::DeEss => "De-ess",
            Action::Stabilise => "Stabilise",
            Action::Turn => "Turn",
            Action::Reframe => "Reframe",
            Action::Speed => "Speed",
            Action::Brighten => "Brighten",
            Action::Colour => "Colour",
            Action::Fade => "Fade in and out",
        }
    }

    /// In the sentence: "with pauses cut, captioned".
    pub fn phrase(self) -> &'static str {
        match self {
            Action::Tighten => "pauses cut",
            Action::Captions => "captioned",
            Action::LevelVoices => "voices levelled",
            Action::Normalise => "normalised",
            Action::CleanUp => "cleaned up",
            Action::RemoveHum => "hum removed",
            Action::BothEars => "in both ears",
            Action::Eq => "EQ'd",
            Action::Declip => "clipping repaired",
            Action::DeEss => "de-essed",
            Action::Stabilise => "steadied",
            Action::Turn => "turned",
            Action::Reframe => "reframed",
            Action::Speed => "sped up",
            Action::Brighten => "brightened",
            Action::Colour => "colour graded",
            Action::Fade => "faded in and out",
        }
    }

    /// Carried by its little bubble inside the big one.
    pub fn glyph(self) -> &'static str {
        match self {
            Action::Tighten => "⇥",
            Action::Captions => "CC",
            Action::LevelVoices => "⇅",
            Action::Normalise => "LU",
            Action::CleanUp => "✧",
            Action::RemoveHum => "∿",
            Action::BothEars => "◐",
            Action::Eq => "EQ",
            Action::Declip => "◠",
            Action::DeEss => "ş",
            Action::Stabilise => "⌖",
            Action::Turn => "↻",
            Action::Reframe => "▣",
            Action::Speed => "»",
            Action::Brighten => "☀",
            Action::Colour => "◍",
            Action::Fade => "◌",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Action::Tighten => "the silences cut out · picture and sound stay together",
            Action::Captions => "the words drawn into the picture · English",
            Action::LevelVoices => "every voice as loud as the loudest · for interviews with no microphone · normalised too",
            Action::Normalise => "as loud as where it's going expects · the loudest peaks kept under −1.5 dB",
            Action::CleanUp => "steady background noise turned down: fans, hiss, the room",
            Action::RemoveHum => "mains hum and rumble taken out",
            Action::BothEars => "the side that has the sound, copied to both",
            Action::Eq => "your own curve · shape it under the waveform (Space)",
            Action::Declip => "where it distorted, the flattened peaks rebuilt · normalised too, to make room",
            Action::DeEss => "sharp s sounds softened, the rest of the voice untouched",
            Action::Stabilise => "the shake smoothed out · looks over the whole clip first · zooms in a touch",
            Action::Turn => "click or scroll the chip for which way · copied untouched when it can be",
            Action::Reframe => "click or scroll the chip for the shape · drag the frame over the video (Space)",
            Action::Speed => "click or scroll the chip for how fast · voices keep their pitch · captions follow",
            Action::Brighten => "a gentle lift for dark footage, worked out from the picture",
            Action::Colour => "exposure, contrast, warmth and more · on dials over the video (Space)",
            Action::Fade => "half a second in from black and out to black · the sound too",
        }
    }

    /// For the file name.
    fn suffix(self) -> &'static str {
        match self {
            Action::Tighten => "tight",
            Action::Captions => "captioned",
            Action::LevelVoices => "levelled",
            Action::Normalise => "normalised",
            Action::CleanUp => "clean",
            Action::RemoveHum => "no hum",
            Action::BothEars => "both ears",
            Action::Eq => "eq",
            Action::Declip => "repaired",
            Action::DeEss => "de-essed",
            Action::Stabilise => "steady",
            Action::Turn => "turned",
            Action::Reframe => "reframed",
            Action::Speed => "speed",
            Action::Brighten => "brighter",
            Action::Colour => "graded",
            Action::Fade => "faded",
        }
    }

    /// Needs the speech model.
    pub fn listens(self) -> bool {
        self == Action::Captions
    }

    /// Whether it belongs on this kind of file at all (if not, it isn't
    /// shown: a recording has no picture actions).
    pub fn fits(self, m: &Media) -> bool {
        match self {
            Action::Tighten => m.has_audio && m.kind != Kind::Image,
            Action::Captions => m.has_audio && m.kind == Kind::Video,
            Action::Speed | Action::Fade => m.kind != Kind::Image && self.available(),
            a if a.is_picture() => m.kind == Kind::Video && self.available(),
            _ => m.has_audio && m.kind != Kind::Image && self.available(),
        }
    }

    /// This ffmpeg can do it.
    pub fn available(self) -> bool {
        use crate::hw::has_filter as has;
        match self {
            Action::LevelVoices => has("asendcmd") && has("volume") && has("alimiter"),
            Action::Normalise => has("loudnorm"),
            Action::CleanUp => has("afftdn") || has("arnndn"),
            Action::RemoveHum => has("highpass") && has("bandreject"),
            Action::BothEars => has("pan"),
            Action::Eq => has("equalizer"),
            Action::Declip => has("adeclip") && has("loudnorm"),
            Action::DeEss => has("deesser"),
            Action::Stabilise => (has("vidstabdetect") && has("vidstabtransform")) || has("deshake"),
            Action::Turn => has("transpose") && has("hflip"),
            Action::Reframe => has("crop"),
            Action::Speed => has("setpts") && has("atempo"),
            Action::Brighten => has("eq") && has("signalstats"),
            Action::Colour => has("eq") && has("colorchannelmixer"),
            Action::Fade => has("fade") && has("afade"),
            _ => true,
        }
    }

    /// Changes only the sound.
    pub fn is_sound(self) -> bool {
        matches!(
            self,
            Action::LevelVoices
                | Action::Normalise
                | Action::CleanUp
                | Action::RemoveHum
                | Action::BothEars
                | Action::Eq
                | Action::Declip
                | Action::DeEss
        )
    }

    /// Changes only the picture.
    pub fn is_picture(self) -> bool {
        matches!(self, Action::Stabilise | Action::Turn | Action::Reframe | Action::Brighten | Action::Colour)
    }

    /// Has one inline choice, cycled in its droplet.
    pub fn has_choice(self) -> bool {
        matches!(self, Action::Turn | Action::Reframe | Action::Speed)
    }

    /// Why it can't be done with this output (it stays visible, dimmed,
    /// with this as its reason).
    pub fn conflict(self, output: Option<Output>) -> Option<&'static str> {
        match (self, output?) {
            (_, Output::Join) => Some("not when joining, yet"),
            (_, Output::Webp) => Some("a still picture has no time to change"),
            (Action::Captions, Output::Sound(_) | Output::Stems(_)) => Some("just the sound has nowhere to show words"),
            (a, Output::Stems(_)) if a.is_picture() => Some("stems have no picture"),
            (a, Output::Loop) if a.is_sound() => Some("a web loop has no sound"),
            (a, Output::Sound(_)) if a.is_picture() => Some("just the sound has no picture"),
            _ => None,
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "normalize" => Some(Action::Normalise),
            "cleanup" | "clean-up" => Some(Action::CleanUp),
            "hum" => Some(Action::RemoveHum),
            "repair-clipping" | "unclip" => Some(Action::Declip),
            "de-ess" | "deesser" => Some(Action::DeEss),
            "level-voices" | "levelvoices" => Some(Action::LevelVoices),
            "stabilize" | "steady" => Some(Action::Stabilise),
            "color" | "grade" => Some(Action::Colour),
            _ => ACTIONS.into_iter().find(|a| a.id() == s),
        }
    }
}

/// The sound actions' own settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundSettings {
    pub eq: crate::sound::Eq,
    /// Remove hum's mains (50 or 60 Hz); None: found from the sound.
    pub mains: Option<u32>,
    /// Both ears' good channel; None: found from the sound.
    pub ear: Option<usize>,
}

/// Which way Turn turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Turn {
    /// A quarter clockwise.
    #[default]
    Right,
    Half,
    /// A quarter anticlockwise.
    Left,
    /// Left and right swapped.
    Mirror,
}

impl Turn {
    pub const ALL: [Turn; 4] = [Turn::Right, Turn::Half, Turn::Left, Turn::Mirror];

    pub fn label(self) -> &'static str {
        match self {
            Turn::Right => "↻ 90°",
            Turn::Half => "180°",
            Turn::Left => "↺ 90°",
            Turn::Mirror => "mirror",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Turn::Right => "right",
            Turn::Half => "180",
            Turn::Left => "left",
            Turn::Mirror => "mirror",
        }
    }

    /// On its side afterwards (width and height swap).
    pub fn sideways(self) -> bool {
        matches!(self, Turn::Right | Turn::Left)
    }

    fn filter(self) -> &'static str {
        match self {
            Turn::Right => "transpose=clock",
            Turn::Half => "hflip,vflip",
            Turn::Left => "transpose=cclock",
            Turn::Mirror => "hflip",
        }
    }

    /// Anticlockwise degrees, as a display matrix has them.
    fn degrees(self) -> f64 {
        match self {
            Turn::Right => -90.0,
            Turn::Half => 180.0,
            Turn::Left => 90.0,
            Turn::Mirror => 0.0,
        }
    }
}

/// Reframe's shape, width : height.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Aspect {
    Tall,
    Portrait,
    Square,
    Wide,
}

impl Aspect {
    pub const ALL: [Aspect; 4] = [Aspect::Tall, Aspect::Portrait, Aspect::Square, Aspect::Wide];

    pub fn ratio(self) -> f64 {
        match self {
            Aspect::Tall => 9.0 / 16.0,
            Aspect::Portrait => 4.0 / 5.0,
            Aspect::Square => 1.0,
            Aspect::Wide => 16.0 / 9.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Aspect::Tall => "9:16",
            Aspect::Portrait => "4:5",
            Aspect::Square => "1:1",
            Aspect::Wide => "16:9",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Aspect::Tall => "9x16",
            Aspect::Portrait => "4x5",
            Aspect::Square => "1x1",
            Aspect::Wide => "16x9",
        }
    }
}

/// Speed's choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Speed {
    Half,
    #[default]
    OneHalf,
    Double,
}

impl Speed {
    pub const ALL: [Speed; 3] = [Speed::Half, Speed::OneHalf, Speed::Double];

    pub fn factor(self) -> f64 {
        match self {
            Speed::Half => 0.5,
            Speed::OneHalf => 1.5,
            Speed::Double => 2.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Speed::Half => "0.5×",
            Speed::OneHalf => "1.5×",
            Speed::Double => "2×",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Speed::Half => "0.5",
            Speed::OneHalf => "1.5",
            Speed::Double => "2",
        }
    }
}

/// The picture actions' own settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PictureSettings {
    pub turn: Turn,
    /// None: chosen for the file and the output (`Recipe::aspect`).
    pub aspect: Option<Aspect>,
    /// Where Reframe's frame sits, 0..1 across the room it has (0.5: the
    /// middle), in the picture as it's shown before turning.
    pub frame_at: (f32, f32),
    /// How big the frame is: 1 = as big as fits, down to `FRAME_MIN`.
    pub frame_size: f32,
    pub speed: Speed,
    pub grade: Grade,
}

/// The smallest Reframe's frame gets (of as big as fits).
pub const FRAME_MIN: f32 = 0.15;

impl Default for PictureSettings {
    fn default() -> Self {
        PictureSettings {
            turn: Turn::default(),
            aspect: None,
            frame_at: (0.5, 0.5),
            frame_size: 1.0,
            speed: Speed::default(),
            grade: Grade::default(),
        }
    }
}

/// Colour's dials. Each is neutral at its default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grade {
    /// Stops, −2..2.
    pub exposure: f32,
    /// Added to the brightness, −0.25..0.25.
    pub brightness: f32,
    /// 0.5..1.6.
    pub contrast: f32,
    /// The middle tones, −1..1 (gamma 2^v: up is lighter).
    pub midtones: f32,
    /// 0..2.
    pub saturation: f32,
    /// Cooler … warmer, −1..1.
    pub warmth: f32,
    /// Greener … pinker, −1..1.
    pub tint: f32,
    /// Darker edges, 0..1.
    pub vignette: f32,
}

impl Default for Grade {
    fn default() -> Self {
        Grade { exposure: 0.0, brightness: 0.0, contrast: 1.0, midtones: 0.0, saturation: 1.0, warmth: 0.0, tint: 0.0, vignette: 0.0 }
    }
}

/// One of Colour's dials: its name, its range, where it rests.
pub struct Dial {
    pub label: &'static str,
    pub min: f32,
    pub max: f32,
    pub neutral: f32,
}

impl Dial {
    /// Its value as it's written on the dial.
    pub fn show(&self, i: usize, v: f32) -> String {
        match i {
            0 => format!("{v:+.1} EV"),
            2 | 4 => format!("{:.0}%", v * 100.0),
            7 => format!("{:.0}", v * 100.0),
            _ => format!("{:+.0}", v * 100.0 / self.max),
        }
        .replace("+0 ", "0 ")
        .replace("-0", "0")
    }
}

pub const DIALS: [Dial; 8] = [
    Dial { label: "Exposure", min: -2.0, max: 2.0, neutral: 0.0 },
    Dial { label: "Brightness", min: -0.25, max: 0.25, neutral: 0.0 },
    Dial { label: "Contrast", min: 0.5, max: 1.6, neutral: 1.0 },
    Dial { label: "Midtones", min: -1.0, max: 1.0, neutral: 0.0 },
    Dial { label: "Saturation", min: 0.0, max: 2.0, neutral: 1.0 },
    Dial { label: "Warmth", min: -1.0, max: 1.0, neutral: 0.0 },
    Dial { label: "Tint", min: -1.0, max: 1.0, neutral: 0.0 },
    Dial { label: "Vignette", min: 0.0, max: 1.0, neutral: 0.0 },
];

impl Grade {
    pub fn get(&self, i: usize) -> f32 {
        [self.exposure, self.brightness, self.contrast, self.midtones, self.saturation, self.warmth, self.tint, self.vignette][i]
    }

    pub fn set(&mut self, i: usize, v: f32) {
        let d = &DIALS[i];
        let v = v.clamp(d.min, d.max);
        match i {
            0 => self.exposure = v,
            1 => self.brightness = v,
            2 => self.contrast = v,
            3 => self.midtones = v,
            4 => self.saturation = v,
            5 => self.warmth = v,
            6 => self.tint = v,
            _ => self.vignette = v,
        }
    }

    pub fn is_neutral(&self) -> bool {
        (0..DIALS.len()).all(|i| (self.get(i) - DIALS[i].neutral).abs() < 1e-3)
    }

    /// eq's gamma for the midtones.
    pub fn gamma(&self) -> f32 {
        2f32.powf(self.midtones)
    }

    /// Red, green and blue gains for warmth and tint.
    pub fn gains(&self) -> [f32; 3] {
        [1.0 + 0.12 * self.warmth, 1.0 - 0.08 * self.tint, 1.0 - 0.12 * self.warmth]
    }

    /// The vignette filter's lens angle.
    pub fn angle(&self) -> f32 {
        self.vignette * 1.2
    }

    /// ffmpeg's filters: exposure, eq, the channel mixer, the vignette
    /// (each only if it does something).
    pub fn filters(&self) -> Vec<String> {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let mut v = Vec::new();
        if !near(self.exposure, 0.0) && crate::hw::has_filter("exposure") {
            v.push(format!("exposure=exposure={:.3}", self.exposure));
        }
        if !(near(self.brightness, 0.0) && near(self.contrast, 1.0) && near(self.midtones, 0.0) && near(self.saturation, 1.0)) {
            v.push(format!(
                "eq=contrast={:.3}:brightness={:.3}:gamma={:.3}:saturation={:.3}",
                self.contrast,
                self.brightness,
                self.gamma(),
                self.saturation
            ));
        }
        if !(near(self.warmth, 0.0) && near(self.tint, 0.0)) {
            let [r, g, b] = self.gains();
            v.push(format!("colorchannelmixer=rr={r:.3}:gg={g:.3}:bb={b:.3}"));
        }
        if self.vignette > 1e-3 && crate::hw::has_filter("vignette") {
            v.push(format!("vignette=angle={:.4}", self.angle()));
        }
        v
    }
}

/// Brighten's adjustment, worked out from the picture (`job::look`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub gamma: f32,
    pub contrast: f32,
    pub saturation: f32,
}

impl Look {
    /// From the picture's light: its middle (the mean of the frames'
    /// average brightness) and its spread (between the darkest and the
    /// brightest tenth), 0..1. A gentle lift: gamma most of the way to a
    /// middle of 0.45, never darker, at most 1.45; a little contrast when
    /// the light is bunched up (≤ 1.15); a touch of colour back when it's
    /// lifted a lot.
    pub fn from_light(middle: f32, spread: f32) -> Look {
        let m = middle.clamp(0.02, 0.98);
        let full = m.ln() / 0.45f32.ln();
        let gamma = (1.0 + 0.6 * (full - 1.0)).clamp(1.0, 1.45);
        let contrast = (0.72 / spread.max(0.05)).clamp(1.0, 1.15);
        let saturation = if gamma > 1.15 { 1.06 } else { 1.0 };
        Look { gamma, contrast, saturation }
    }

    pub fn filter(self) -> String {
        format!("eq=gamma={:.3}:contrast={:.3}:saturation={:.3}", self.gamma, self.contrast, self.saturation)
    }

    /// Changes next to nothing.
    pub fn is_none(self) -> bool {
        self.gamma < 1.02 && self.contrast < 1.02
    }
}

// ------------------------------------------------------------------ extras

/// A side file written beside the main output. Any number per recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Extra {
    Srt,
    Txt,
    /// The (edited) sound as MP3.
    Mp3,
}

pub const EXTRAS: [Extra; 3] = [Extra::Srt, Extra::Txt, Extra::Mp3];

impl Extra {
    pub fn id(self) -> &'static str {
        match self {
            Extra::Srt => "srt",
            Extra::Txt => "txt",
            Extra::Mp3 => "side-mp3",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Extra::Srt => ".srt",
            Extra::Txt => ".txt",
            Extra::Mp3 => ".mp3",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Extra::Srt => "srt",
            Extra::Txt => "txt",
            Extra::Mp3 => "mp3",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Extra::Srt => "subtitles beside it, with the same name, so players find them · English",
            Extra::Txt => "what was said, as plain text · English",
            Extra::Mp3 => "the sound beside it, as MP3",
        }
    }

    pub fn listens(self) -> bool {
        matches!(self, Extra::Srt | Extra::Txt)
    }

    pub fn fits(self, m: &Media) -> bool {
        m.has_audio && m.kind != Kind::Image
    }

    pub fn conflict(self, output: Option<Output>) -> Option<&'static str> {
        match (self, output?) {
            (_, Output::Join) => Some("not when joining, yet"),
            (Extra::Mp3, Output::Sound(SoundFormat::Mp3)) => Some("the main file is already the sound as MP3"),
            (Extra::Mp3, Output::Stems(_)) => Some("the stems folder has the whole sound as MP3 already"),
            _ => None,
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "transcript" => Some(Extra::Txt),
            _ => EXTRAS.into_iter().find(|e| e.id() == s),
        }
    }
}

// ------------------------------------------------------------------ recipe

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recipe {
    /// None: only side files (or, with actions, the file's own kind: see
    /// `for_media`).
    pub output: Option<Output>,
    pub actions: BTreeSet<Action>,
    pub extras: BTreeSet<Extra>,
    pub trim: Trim,
    pub sound: SoundSettings,
    pub picture: PictureSettings,
}

/// A recipe without its cut: what a size guess depends on (with the file).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub output: Option<Output>,
    pub actions: BTreeSet<Action>,
    pub speed: Speed,
    pub aspect: Option<Aspect>,
    pub turn: Turn,
}

impl Recipe {
    pub fn is_empty(&self) -> bool {
        self.output.is_none() && self.actions.is_empty() && self.extras.is_empty()
    }

    pub fn key(&self) -> Key {
        let p = &self.picture;
        Key { output: self.output, actions: self.actions.clone(), speed: p.speed, aspect: p.aspect, turn: p.turn }
    }

    pub fn with_trim(mut self, trim: Trim) -> Self {
        self.trim = trim;
        self
    }

    /// `whatsapp+tighten+captions+srt`. Also every old verb id.
    pub fn parse(s: &str) -> Option<Self> {
        let mut r = Recipe::default();
        for token in s.split('+').map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()) {
            // An action with its choice: turn-left, reframe-4x5, speed-2.
            if let Some((name, choice)) = token.split_once('-') {
                let p = &mut r.picture;
                let found = match name {
                    "turn" => Turn::ALL.into_iter().find(|t| t.id() == choice).map(|t| p.turn = t),
                    "reframe" => Aspect::ALL.into_iter().find(|a| a.id() == choice).map(|a| p.aspect = Some(a)),
                    "speed" => Speed::ALL.into_iter().find(|v| v.id() == choice).map(|v| p.speed = v),
                    _ => None,
                };
                if found.is_some() {
                    r.actions.insert(Action::parse(name).expect("an action"));
                    continue;
                }
            }
            if token == "mirror" {
                r.picture.turn = Turn::Mirror;
                r.actions.insert(Action::Turn);
                continue;
            }
            if let Some(a) = Action::parse(&token) {
                r.actions.insert(a);
            } else if let Some(e) = Extra::parse(&token) {
                r.extras.insert(e);
            } else if let Some(o) = Output::parse(&token) {
                if r.output.replace(o).is_some() {
                    return None;
                }
            } else {
                return None;
            }
        }
        (!r.is_empty()).then_some(r)
    }

    /// The command-line form.
    pub fn id(&self) -> String {
        let mut parts: Vec<String> = self.output.map(|o| o.id().to_string()).into_iter().collect();
        let p = &self.picture;
        parts.extend(self.actions.iter().map(|a| match a {
            Action::Turn if p.turn != Turn::default() => format!("turn-{}", p.turn.id()),
            Action::Reframe if p.aspect.is_some() => format!("reframe-{}", p.aspect.unwrap().id()),
            Action::Speed if p.speed != Speed::default() => format!("speed-{}", p.speed.id()),
            a => a.id().to_string(),
        }));
        parts.extend(self.extras.iter().map(|e| e.id().to_string()));
        parts.join("+")
    }

    /// For the list of jobs: "WhatsApp + No pauses + .srt".
    pub fn label(&self) -> String {
        let mut parts: Vec<String> = self.output.map(|o| o.label().to_string()).into_iter().collect();
        parts.extend(self.actions.iter().map(|a| a.label().to_string()));
        parts.extend(self.extras.iter().map(|e| e.label().to_string()));
        parts.join(" + ")
    }

    /// How an action reads in the sentence, with its choice.
    pub fn phrase(&self, a: Action) -> String {
        let p = &self.picture;
        match a {
            Action::Turn if p.turn == Turn::Mirror => "mirrored".into(),
            Action::Turn => format!("turned {}", p.turn.label()),
            Action::Reframe => match p.aspect {
                Some(aspect) => format!("reframed {}", aspect.label()),
                None => "reframed".into(),
            },
            Action::Speed if p.speed == Speed::Half => "at half speed".into(),
            Action::Speed => format!("at {}", p.speed.label()),
            a => a.phrase().into(),
        }
    }

    /// Reframe's shape for this file: the chosen one, or for Instagram 4:5
    /// (it suggests 4:5 or 9:16, never forces), a wide picture 9:16, a
    /// tall one square.
    pub fn aspect(&self, m: &Media) -> Aspect {
        self.picture.aspect.unwrap_or(if self.output == Some(Output::Instagram) {
            Aspect::Portrait
        } else if m.width >= m.height {
            Aspect::Tall
        } else {
            Aspect::Square
        })
    }

    /// Reframe's frame in the picture as shown, before turning: (x, y, w,
    /// h) in pixels, even, as big as fits.
    pub fn frame(&self, m: &Media) -> (u32, u32, u32, u32) {
        let (w, h) = (m.width.max(2) as f64, m.height.max(2) as f64);
        let mut ratio = self.aspect(m).ratio();
        // Cropped before it's turned: the shape on its side.
        if self.actions.contains(&Action::Turn) && self.picture.turn.sideways() {
            ratio = 1.0 / ratio;
        }
        let even = |v: f64| ((v / 2.0).floor() * 2.0).max(2.0) as u32;
        let size = self.picture.frame_size.clamp(FRAME_MIN, 1.0) as f64;
        let (fw, fh) = if w / h > ratio { (h * ratio, h) } else { (w, w / ratio) };
        let (fw, fh) = (even(fw * size).min(m.width.max(2)), even(fh * size).min(m.height.max(2)));
        let (fx, fy) = self.picture.frame_at;
        let x = even((w - fw as f64) * fx.clamp(0.0, 1.0) as f64 + 1.0) .min(m.width.saturating_sub(fw));
        let y = even((h - fh as f64) * fy.clamp(0.0, 1.0) as f64 + 1.0).min(m.height.saturating_sub(fh));
        (x, y, fw, fh)
    }

    /// The picture actions' filters (after the cut, before the speed):
    /// stabilise, reframe, turn, brighten. `steady`: where Stabilise's
    /// look at the shake goes (None: deshake, one pass); `look`: Brighten's
    /// adjustment. Turn is left to the file's rotation tag instead when the
    /// result would otherwise be copied (`prep` already holds the rest).
    pub fn picture_into(
        &self,
        prep: &mut Prepared,
        active: &BTreeSet<Action>,
        m: &Media,
        steady: Option<&Path>,
        look: Option<Look>,
    ) {
        if m.kind != Kind::Video {
            return;
        }
        // After the shrink: Stabilise, Brighten, Colour. Before it: the
        // crop and the turn (they need the picture's own pixels).
        let mut v = Vec::new();
        let mut frame = Vec::new();
        if active.contains(&Action::Stabilise) {
            let vidstab = crate::hw::has_filter("vidstabdetect") && crate::hw::has_filter("vidstabtransform");
            match steady.filter(|_| vidstab) {
                Some(path) => {
                    let p = path.display();
                    // Its own file as text: the binary one doesn't read back
                    // in some builds (older ones only write text).
                    let text = if crate::hw::filter_has("vidstabdetect", "fileformat") { ":fileformat=ascii" } else { "" };
                    prep.detect = Some(format!("vidstabdetect=shakiness=6:accuracy=12{text}:result='{p}'"));
                    v.push(format!("vidstabtransform=input='{p}':smoothing=20:optzoom=1:interpol=bicubic"));
                    v.push("unsharp=5:5:0.6:3:3:0.0".into());
                }
                None => v.push("deshake".into()),
            }
        }
        if active.contains(&Action::Reframe) {
            let (x, y, w, h) = self.frame(m);
            if (w, h) != (m.width, m.height) {
                frame.push(format!("crop={w}:{h}:{x}:{y}"));
            }
        }
        let turn = active.contains(&Action::Turn).then_some(self.picture.turn);
        let look = look.filter(|l| active.contains(&Action::Brighten) && !l.is_none());
        let grade = if active.contains(&Action::Colour) { self.picture.grade.filters() } else { Vec::new() };
        // Only turned, and otherwise copied: the tag says which way up.
        let tag_only = v.is_empty() && frame.is_empty() && look.is_none() && grade.is_empty() && prep.plain() && self.output_for(m) == Some(Output::Mp4) && copyable(m);
        match turn {
            Some(t) if tag_only => prep.turn_tag = Some((m.rotation + t.degrees(), t == Turn::Mirror)),
            Some(t) => frame.push(t.filter().into()),
            None => {}
        }
        if let Some(l) = look {
            v.push(l.filter());
        }
        v.extend(grade);
        prep.frame = frame;
        prep.picture = v;
    }

    /// The output this file gets: the chosen one, or (actions with no
    /// output) the file's own kind: an MP4 for a video, its own sound format
    /// for a recording.
    pub fn output_for(&self, m: &Media) -> Option<Output> {
        self.output.or_else(|| {
            if self.actions.is_empty() {
                return None;
            }
            Some(match m.kind {
                Kind::Video => Output::Mp4,
                Kind::Audio => Output::Sound(SoundFormat::of(&m.path).unwrap_or(SoundFormat::Mp3)),
                Kind::Image => Output::Webp,
            })
        })
    }

    /// Something in it can be made from this file.
    pub fn fits(&self, m: &Media) -> bool {
        match self.output_for(m) {
            Some(o) => o.fits(m),
            None => self.extras.iter().any(|e| e.fits(m)),
        }
    }

    /// The actions that will actually be done to this file.
    pub fn active(&self, m: &Media) -> BTreeSet<Action> {
        let out = self.output_for(m);
        self.actions.iter().copied().filter(|a| a.fits(m) && a.conflict(out).is_none()).collect()
    }

    pub fn active_extras(&self, m: &Media) -> BTreeSet<Extra> {
        let out = self.output_for(m);
        self.extras.iter().copied().filter(|e| e.fits(m) && e.conflict(out).is_none()).collect()
    }

    /// What was asked for but can't be done to this file, and why.
    pub fn left_out(&self, m: &Media) -> Vec<(String, &'static str)> {
        let out = self.output_for(m);
        let mut v = Vec::new();
        for a in &self.actions {
            if !a.fits(m) {
                v.push((a.label().to_string(), "not for this kind of file"));
            } else if let Some(why) = a.conflict(out) {
                v.push((a.label().to_string(), why));
            }
        }
        for e in &self.extras {
            if !e.fits(m) {
                v.push((e.label().to_string(), "not for this kind of file"));
            } else if let Some(why) = e.conflict(out) {
                v.push((e.label().to_string(), why));
            }
        }
        v
    }

    /// The sound's chain, before Normalise: Repair clipping, Clean up, Both
    /// ears, Level voices (its filters, already worked out), Remove hum,
    /// EQ, De-ess (`ear`,
    /// `mains`: what was found, unless the recipe says).
    pub fn sound_chain(&self, active: &BTreeSet<Action>, ear: usize, mains: u32, level: Vec<String>) -> Vec<String> {
        use crate::sound;
        let mut v = Vec::new();
        // First, on the sound as it was: the shape of the clipped peaks.
        if active.contains(&Action::Declip) {
            v.push(sound::DECLIP.into());
        }
        if active.contains(&Action::CleanUp) {
            v.push(sound::clean_filter());
        }
        if active.contains(&Action::BothEars) {
            v.push(sound::ear_filter(self.sound.ear.unwrap_or(ear)));
        }
        if active.contains(&Action::LevelVoices) {
            v.extend(level);
        }
        if active.contains(&Action::RemoveHum) {
            v.extend(sound::hum_bands(self.sound.mains.unwrap_or(mains)).iter().map(|b| b.filter()));
        }
        if active.contains(&Action::Eq) {
            v.extend(self.sound.eq.filters());
        }
        // After the EQ, so a lift in the highs doesn't bring the esses back.
        if active.contains(&Action::DeEss) {
            v.push(sound::DEESS.into());
        }
        v
    }

    /// Where the main result goes: beside the original, never over
    /// anything; called `name` (no extension) if given.
    pub fn output_path(&self, m: &Media, name: Option<&str>) -> Option<PathBuf> {
        let output = self.output_for(m)?;
        let input = &m.path;
        let dir = input.parent().unwrap_or(Path::new("."));
        let ext = output.extension();
        let unique = |dir: &Path, base: &str, ext: &str, input: &Path| {
            if ext.is_empty() { unique_dir(dir, base) } else { unique(dir, base, ext, input) }
        };
        if let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) {
            let clean: String = name.chars().map(|c| if c == '/' || c == '\0' { '-' } else { c }).collect();
            return Some(unique(dir, &clean, ext, input));
        }
        let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "output".into());
        let cut = if self.trim.is_whole() { "" } else { " (cut)" };
        let mut words: Vec<String> = output.suffix().into_iter().collect();
        let p = &self.picture;
        words.extend(self.active(m).iter().map(|a| match a {
            Action::Reframe => self.aspect(m).id().to_string(),
            Action::Speed => format!("{}x", p.speed.id()),
            Action::Turn if p.turn == Turn::Mirror => "mirrored".to_string(),
            a => a.suffix().to_string(),
        }));
        let suffix = if words.is_empty() { String::new() } else { format!(" ({})", words.join(", ")) };
        Some(unique(dir, &format!("{stem}{cut}{suffix}"), ext, input))
    }

    /// Where a side file goes: beside the main result with its name (so
    /// players find the subtitles), or beside the original.
    pub fn extra_path(&self, extra: Extra, m: &Media, main: Option<&Path>) -> PathBuf {
        let base = main.unwrap_or(&m.path);
        let dir = base.parent().unwrap_or(Path::new("."));
        let mut stem = base.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "output".into());
        if main.is_none() && !self.trim.is_whole() {
            stem += " (cut)";
        }
        unique(dir, &stem, extra.ext(), &m.path)
    }
}

/// `dir/base` (a folder to be), or `dir/base 2` … if that's taken.
fn unique_dir(dir: &Path, base: &str) -> PathBuf {
    let mut out = dir.join(base);
    let mut n = 2;
    while out.exists() {
        out = dir.join(format!("{base} {n}"));
        n += 1;
    }
    out
}

/// `dir/base.ext`, or `dir/base 2.ext` … if that's taken (or is the input).
fn unique(dir: &Path, base: &str, ext: &str, input: &Path) -> PathBuf {
    let mut out = dir.join(format!("{base}.{ext}"));
    let mut n = 2;
    while out.exists() || out == input {
        out = dir.join(format!("{base} {n}.{ext}"));
        n += 1;
    }
    out
}

// ---------------------------------------------------------------- timeline

/// How the edited result's time relates to the (trimmed) source's: which
/// stretches are kept, and how fast it plays.
#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    /// Seconds into the trimmed source; None keeps it all.
    pub spans: Option<Vec<(f64, f64)>>,
    /// 1 = as recorded; 2 = twice as fast.
    pub speed: f64,
}

impl Default for Timeline {
    fn default() -> Self {
        Timeline { spans: None, speed: 1.0 }
    }
}

impl Timeline {
    /// How long the result is, from `source` seconds of trimmed source.
    pub fn length(&self, source: f64) -> f64 {
        let kept = match &self.spans {
            Some(s) => s.iter().map(|(a, b)| (b.min(source) - a).max(0.0)).sum(),
            None => source,
        };
        kept / self.speed
    }

    /// A moment in the source → the same moment in the result. A moment
    /// that was cut lands where the cut is.
    pub fn map(&self, t: f64) -> f64 {
        let Some(spans) = &self.spans else { return t / self.speed };
        let mut acc = 0.0;
        for &(a, b) in spans {
            if t < a {
                return acc / self.speed;
            }
            if t <= b {
                return (acc + t - a) / self.speed;
            }
            acc += b - a;
        }
        acc / self.speed
    }

    /// A moment in the result → where it came from in the source.
    pub fn unmap(&self, t: f64) -> f64 {
        let t = t * self.speed;
        let Some(spans) = &self.spans else { return t };
        let mut acc = 0.0;
        for &(a, b) in spans {
            if t <= acc + (b - a) {
                return a + (t - acc);
            }
            acc += b - a;
        }
        spans.last().map_or(0.0, |s| s.1)
    }

    /// The part of this timeline from `from` for `len` seconds of source,
    /// as a timeline of its own starting at 0 (for samples).
    pub fn window(&self, from: f64, len: f64) -> Timeline {
        let spans = self.spans.as_ref().map(|spans| {
            spans
                .iter()
                .filter_map(|&(a, b)| {
                    let (a, b) = (a.max(from), b.min(from + len));
                    (b - a > 0.05).then_some((a - from, b - from))
                })
                .collect()
        });
        Timeline { spans, speed: self.speed }
    }
}

/// Words timed in the source, timed for the result: words in a cut go,
/// later ones move up, and everything follows the speed.
pub fn retime(words: &[Word], tl: &Timeline) -> Vec<Word> {
    let kept = |t: f64| match &tl.spans {
        Some(spans) => spans.iter().any(|&(a, b)| t >= a && t <= b),
        None => true,
    };
    words
        .iter()
        .filter(|w| kept((w.start + w.end) / 2.0))
        .map(|w| {
            let start = tl.map(w.start);
            let end = tl.map(w.end).max(start + 0.05);
            Word { text: w.text.clone(), start, end }
        })
        .collect()
}

// ------------------------------------------------------------------- graph

/// What the analysis found and made, for building the graph.
#[derive(Default)]
pub struct Prepared {
    pub timeline: Timeline,
    /// Captions to draw in, timed for the result.
    pub subs: Option<PathBuf>,
    /// The sound's own chain (after the cut), Normalise last.
    pub sound: Vec<String>,
    /// Reframe's crop and Turn: on the picture as it is, before it's
    /// shrunk to the output's size.
    pub frame: Vec<String>,
    /// The other picture actions (Stabilise, Brighten, Colour): after the
    /// shrink, on as few pixels as the result has.
    pub picture: Vec<String>,
    /// Stabilise's first look: a pass of its own before the others.
    pub detect: Option<String>,
    /// Turned by the rotation tag alone: (anticlockwise degrees, mirrored).
    pub turn_tag: Option<(f64, bool)>,
    /// Fade in and out: how long the result is (None: no fades; samples
    /// have none).
    pub fade: Option<f64>,
}

impl Prepared {
    /// Nothing changes but the format (and the cut).
    pub fn plain(&self) -> bool {
        self.timeline.spans.is_none()
            && self.timeline.speed == 1.0
            && self.subs.is_none()
            && self.frame.is_empty()
            && self.picture.is_empty()
            && self.fade.is_none()
    }
}

/// One ffmpeg run: its filter graph (written to a file and given with
/// `-/filter_complex`), the arguments after the input, and any before it.
#[derive(Debug, Default)]
pub struct Pass {
    pub graph: Option<String>,
    pub args: Vec<String>,
    pub input: Vec<String>,
}

/// The captions' look: clean white type with a soft dark edge, low in the
/// picture.
fn subtitles(path: &Path) -> String {
    let style = "FontName=Noto Sans,Bold=1,FontSize=15,PrimaryColour=&H00FFFFFF,OutlineColour=&H60000000,\
                 BackColour=&H00000000,BorderStyle=1,Outline=1.2,Shadow=0.6,MarginV=22";
    format!("subtitles={}:force_style='{style}'", path.display())
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|a| a.to_string()).collect()
}

/// Wires the picture and sound chains: plain `-vf`/`-af` when nothing is
/// cut, else a graph (cutting with trim-and-join, then the chains).
/// `video`/`audio`: the filters after the cut, or None to leave that stream
/// out.
fn wire(tl: &Timeline, video: Option<Vec<String>>, audio: Option<Vec<String>>) -> (Option<String>, Vec<String>) {
    let chain = |v: &[String], none: &str| if v.is_empty() { none.to_string() } else { v.join(",") };
    let mut audio = audio;
    if tl.speed != 1.0 {
        // Speed belongs after the cut, before the output's own filters
        // (phase 3 puts it there; nothing sets it yet).
        if let Some(a) = &mut audio {
            a.insert(0, atempo(tl.speed));
        }
    }
    let Some(spans) = &tl.spans else {
        let mut args = Vec::new();
        if let Some(v) = &video {
            args.extend(s(&["-map", "0:v:0"]));
            if !v.is_empty() {
                args.extend(["-vf".into(), v.join(",")]);
            }
        }
        if let Some(a) = &audio {
            args.extend(s(&["-map", "0:a:0?"]));
            if !a.is_empty() {
                args.extend(["-af".into(), a.join(",")]);
            }
        }
        return (None, args);
    };
    let mut g = crate::speech::keep_filter(spans, video.is_some(), audio.is_some()).unwrap_or_default();
    let mut args = Vec::new();
    if let Some(v) = &video {
        g += &format!(";[v]{}[vout]", chain(v, "null"));
        args.extend(s(&["-map", "[vout]"]));
    }
    if let Some(a) = &audio {
        g += &format!(";[a]{}[aout]", chain(a, "anull"));
        args.extend(s(&["-map", "[aout]"]));
    }
    (Some(g), args)
}

/// Just the sound, cut as `tl` says and through `chain`: (graph, args).
pub fn sound_only(tl: &Timeline, chain: Vec<String>) -> (Option<String>, Vec<String>) {
    wire(tl, None, Some(chain))
}

pub fn atempo(speed: f64) -> String {
    // atempo takes 0.5..2 per step; chain steps beyond that.
    let mut left = speed;
    let mut steps = Vec::new();
    while left > 2.0 {
        steps.push("atempo=2".to_string());
        left /= 2.0;
    }
    while left < 0.5 {
        steps.push("atempo=0.5".to_string());
        left /= 0.5;
    }
    steps.push(format!("atempo={left:.4}"));
    steps.join(",")
}

/// The passes making `output` from `m` as prepared. `secs`: how long the
/// whole result is (a size target's bitrate comes from it, also for a
/// sample that's only a slice).
pub fn passes(output: Output, m: &Media, prep: &Prepared, secs: f64, passlog: &Path, route: Route) -> Vec<Pass> {
    let tl = &prep.timeline;
    let sound = m.has_audio;
    // The crop and the turn; the shrink to the output's size; then the
    // other picture actions, the speed, the fades and the captions, all on
    // the result's pixels (a 4K source has four times as many).
    let scale = output_scale(output, m, secs, route);
    let mut picture: Vec<String> = prep.frame.clone();
    picture.extend(scale.clone());
    let before_steady = picture.clone();
    picture.extend(prep.picture.iter().cloned());
    if tl.speed != 1.0 {
        picture.push(format!("setpts=PTS/{:.4}", tl.speed));
    }
    let mut voice: Vec<String> = prep.sound.clone();
    if let Some(len) = prep.fade {
        let d = (len / 4.0).min(0.5);
        let out = (len - d).max(0.0);
        picture.push(format!("fade=t=in:st=0:d={d:.3},fade=t=out:st={out:.3}:d={d:.3}"));
        voice.push(format!("afade=t=in:st=0:d={d:.3},afade=t=out:st={out:.3}:d={d:.3}"));
    }
    if let Some(subs) = &prep.subs {
        picture.push(subtitles(subs));
    }
    let one = |graph: Option<String>, args: Vec<String>| vec![Pass { graph, args, input: Vec::new() }];
    // Stabilise looks at the (cut) picture first, in a pass of its own.
    let detect = prep.detect.as_ref().filter(|_| output != Output::Webp && !matches!(output, Output::Sound(_))).map(|d| {
        // It must see the same pictures Stabilise's second look will.
        let mut v = before_steady.clone();
        v.push(d.clone());
        let (graph, mut args) = wire(tl, Some(v), None);
        args.extend(s(&["-an", "-f", "null"]));
        Pass { graph, args, input: Vec::new() }
    });
    let mut passes = passes_after(output, m, prep, secs, passlog, route, picture, voice, sound, one);
    if let Some(d) = detect {
        passes.insert(0, d);
    }
    passes
}

/// The output's own shrink (and frame rate): None if it keeps the size.
fn output_scale(output: Output, m: &Media, secs: f64, route: Route) -> Option<String> {
    match output {
        Output::Loop => Some("fps=12,scale='min(480,iw)':-2:flags=lanczos".into()),
        o => match o.plan()? {
            Plan::Quality { max_side, fps, .. } => Some(verbs::video_filter(max_side, fps, route)),
            Plan::Size { bytes, max_side, audio_kbps } => {
                let audio_kbps = if m.has_audio { audio_kbps } else { 0 };
                let (side, _) = verbs::size_plan(bytes, secs, max_side, audio_kbps, m);
                Some(verbs::video_filter(side, Some(30), Route::Software))
            }
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn passes_after(
    output: Output,
    m: &Media,
    prep: &Prepared,
    secs: f64,
    passlog: &Path,
    route: Route,
    picture: Vec<String>,
    voice: Vec<String>,
    sound: bool,
    one: impl Fn(Option<String>, Vec<String>) -> Vec<Pass>,
) -> Vec<Pass> {
    let tl = &prep.timeline;
    let plain = prep.plain();
    match output {
        Output::Webp => one(None, s(&["-c:v", "libwebp", "-quality", "82"])),
        Output::Join => Vec::new(),
        // Made as a WAV first, then split (job::make).
        Output::Stems(_) => Vec::new(),
        Output::Sound(f) => {
            let (graph, mut args) = wire(tl, None, Some(voice));
            if graph.is_none() {
                args.insert(0, "-vn".into());
            }
            args.extend(verbs::sound_codec(f.ext()));
            one(graph, args)
        }
        Output::Loop => {
            let (graph, mut args) = wire(tl, Some(picture), None);
            args.extend(s(&["-an", "-c:v", "libwebp_anim", "-loop", "0", "-quality", "70"]));
            one(graph, args)
        }
        Output::Mp4 if plain => {
            // Each stream copied if an MP4 can hold it as it is (the sound
            // not, if it's being changed).
            let a_ok = matches!(m.audio_codec.as_deref(), None | Some("aac" | "mp3")) && voice.is_empty();
            let mut a = s(&["-map", "0:v:0", "-map", "0:a:0?"]);
            a.extend(if copyable(m) {
                s(&["-c:v", "copy"])
            } else if route.on_card() {
                verbs::nvenc(20, route)
            } else {
                verbs::h264(20)
            });
            if !voice.is_empty() {
                a.extend(["-af".into(), voice.join(",")]);
            }
            a.extend(if a_ok { s(&["-c:a", "copy"]) } else { s(&["-c:a", "aac", "-b:a", "192k"]) });
            a.extend(s(&["-movflags", "+faststart"]));
            // Turned by the tag alone: the picture isn't touched.
            let mut input = Vec::new();
            if let Some((degrees, mirror)) = prep.turn_tag {
                let degrees = (degrees + 180.0).rem_euclid(360.0) - 180.0;
                input.extend(["-display_rotation:v:0".into(), format!("{degrees:.0}")]);
                if mirror {
                    input.extend(s(&["-display_hflip:v:0"]));
                }
            }
            vec![Pass { graph: None, args: a, input }]
        }
        Output::Mp4 => {
            let (graph, mut args) = wire(tl, Some(picture), sound.then_some(voice));
            args.extend(if route.on_card() { verbs::nvenc(20, route) } else { verbs::h264(20) });
            if sound {
                args.extend(s(&["-c:a", "aac", "-b:a", "192k"]));
            }
            args.extend(s(&["-movflags", "+faststart"]));
            one(graph, args)
        }
        o => match o.plan().expect("a preset") {
            Plan::Quality { codec, crf, audio_kbps, .. } => {
                let (graph, mut args) = wire(tl, Some(picture), sound.then_some(voice));
                args.extend(match codec {
                    Codec::H264 if route.on_card() => verbs::nvenc(crf, route),
                    Codec::H264 => verbs::h264(crf),
                    Codec::Hevc => verbs::x265(crf),
                });
                if sound {
                    args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), format!("{audio_kbps}k")]);
                }
                args.extend(s(&["-movflags", "+faststart"]));
                one(graph, args)
            }
            Plan::Size { bytes, max_side, audio_kbps } => {
                let audio_kbps = if sound { audio_kbps } else { 0 };
                let (_, video_kbps) = verbs::size_plan(bytes, secs, max_side, audio_kbps, m);
                let log = passlog.to_string_lossy().into_owned();
                let common = |pass: &str| {
                    let mut a = s(&["-c:v", "libx264", "-preset", "medium", "-pix_fmt", "yuv420p"]);
                    a.extend(["-b:v".into(), format!("{video_kbps:.0}k")]);
                    a.extend(["-maxrate".into(), format!("{:.0}k", video_kbps * 1.5)]);
                    a.extend(["-bufsize".into(), format!("{:.0}k", video_kbps * 2.0)]);
                    a.extend(["-pass".into(), pass.into(), "-passlogfile".into(), log.clone()]);
                    a
                };
                let (g1, mut first) = wire(tl, Some(picture.clone()), None);
                first.extend(common("1"));
                first.extend(s(&["-an", "-f", "null"]));
                let (g2, mut second) = wire(tl, Some(picture), (audio_kbps > 0).then_some(voice));
                second.extend(common("2"));
                if audio_kbps > 0 {
                    second.extend(["-c:a".into(), "aac".into(), "-b:a".into(), format!("{audio_kbps}k")]);
                }
                second.extend(s(&["-movflags", "+faststart"]));
                vec![Pass { graph: g1, args: first, input: Vec::new() }, Pass { graph: g2, args: second, input: Vec::new() }]
            }
        },
    }
}

/// The old single verbs, as the Nautilus menu offers them: (recipe, menu
/// name). Their ids still work on the command line.
pub const MENU: [(&str, &str); 17] = [
    ("good", "Good and small video"),
    ("whatsapp", "Video for WhatsApp"),
    ("email", "Video for Email"),
    ("discord", "Video for Discord"),
    ("instagram", "Video for Instagram"),
    ("youtube", "Video for YouTube"),
    ("archive", "Video for Archive"),
    ("mp4", "Make MP4"),
    ("mp3", "Just the sound (MP3)"),
    ("wav", "Sound as WAV"),
    ("flac", "Sound as FLAC"),
    ("loop", "Web loop (animated WebP)"),
    ("webp", "Picture to WebP"),
    ("tighten", "Cut out the pauses"),
    ("captions", "Video with captions"),
    ("srt", "Subtitles (SRT)"),
    ("transcript", "Transcript (text)"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, start: f64, end: f64) -> Word {
        Word { text: text.into(), start, end }
    }

    #[test]
    fn old_verbs_are_recipes() {
        assert_eq!(Recipe::parse("shrink").unwrap().output, Some(Output::Good));
        assert_eq!(Recipe::parse("wav").unwrap().output, Some(Output::Sound(SoundFormat::Wav)));
        for split in Split::ALL {
            let r = Recipe::parse(split.id()).unwrap();
            assert_eq!(r.output, Some(Output::Stems(split)));
            assert_eq!(r.id(), split.id());
        }
        assert_eq!(Split::Vocals.next(), Split::Four);
        assert_eq!(Split::Four.prev(), Split::Vocals);
        assert!(Action::Captions.conflict(Some(Output::Stems(Split::Four))).is_some());
        assert!(Action::Stabilise.conflict(Some(Output::Stems(Split::Four))).is_some());
        assert!(Action::Normalise.conflict(Some(Output::Stems(Split::Four))).is_none());
        let r = Recipe::parse("whatsapp+tighten+captions+srt").unwrap();
        assert_eq!(r.output, Some(Output::WhatsApp));
        assert!(r.actions.contains(&Action::Tighten) && r.actions.contains(&Action::Captions));
        assert!(r.extras.contains(&Extra::Srt));
        assert_eq!(Recipe::parse(&r.id()), Some(r));
        let t = Recipe::parse("transcript").unwrap();
        assert_eq!((t.output, t.extras.contains(&Extra::Txt)), (None, true));
        assert!(Recipe::parse("whatsapp+email").is_none());
        assert!(Recipe::parse("nonsense").is_none());
        for (id, _) in MENU {
            assert!(Recipe::parse(id).is_some(), "{id}");
        }
    }

    #[test]
    fn captions_follow_the_cuts_and_the_speed() {
        // Kept: 0–2 s and 5–8 s (the 3 s pause between is cut).
        let tl = Timeline { spans: Some(vec![(0.0, 2.0), (5.0, 8.0)]), speed: 1.0 };
        let words = [w("one", 0.5, 0.9), w("lost", 3.0, 3.5), w("two", 5.5, 6.0), w("three", 7.0, 7.6)];
        let out = retime(&words, &tl);
        let got: Vec<(&str, f64, f64)> = out.iter().map(|w| (w.text.as_str(), w.start, w.end)).collect();
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert_eq!(got.len(), 3, "the word in the pause goes");
        assert!(near(got[0].1, 0.5) && near(got[0].2, 0.9));
        assert!(near(got[1].1, 2.5) && near(got[1].2, 3.0), "moved up by the 3 s cut: {got:?}");
        assert!(near(got[2].1, 4.0) && near(got[2].2, 4.6));
        assert!(near(tl.length(8.0), 5.0));

        // Twice as fast: every time halves, after the cut.
        let fast = Timeline { speed: 2.0, ..tl.clone() };
        let out = retime(&words, &fast);
        assert!(near(out[1].start, 1.25) && near(out[2].end, 2.3));
        assert!(near(fast.length(8.0), 2.5));

        // And back: the result's moment → the source's.
        assert!(near(tl.unmap(2.5), 5.5));
        assert!(near(fast.unmap(1.25), 5.5));
        for t in [0.3, 1.9, 5.2, 7.9] {
            assert!(near(tl.unmap(tl.map(t)), t));
        }
    }

    #[test]
    fn a_window_is_its_own_timeline() {
        let tl = Timeline { spans: Some(vec![(0.0, 2.0), (5.0, 8.0), (9.0, 10.0)]), speed: 1.0 };
        let win = tl.window(1.0, 6.0);
        assert_eq!(win.spans, Some(vec![(0.0, 1.0), (4.0, 6.0)]));
    }

    #[test]
    fn the_graph_cuts_then_scales_then_captions() {
        let m = Media {
            path: "/x/clip.mov".into(),
            kind: Kind::Video,
            duration: 10.0,
            size: 10_000_000,
            width: 1920,
            height: 1080,
            video_codec: Some("h264".into()),
            audio_codec: Some("aac".into()),
            has_audio: true,
            rotated: false,
            rotation: 0.0,
        };
        let prep = Prepared {
            timeline: Timeline { spans: Some(vec![(0.0, 2.0), (5.0, 8.0)]), speed: 1.0 },
            subs: Some("/tmp/c.srt".into()),
            ..Default::default()
        };
        let p = passes(Output::WhatsApp, &m, &prep, 5.0, Path::new("/tmp/log"), Route::Software);
        let g = p[0].graph.as_deref().unwrap();
        let (cut, subs, scale) = (g.find("concat").unwrap(), g.find("subtitles").unwrap(), g.find("scale=").unwrap());
        assert!(cut < scale && scale < subs, "captions are drawn on the result's pixels: {g}");
        assert!(g.contains("[aout]") && p[0].args.contains(&"[vout]".to_string()));
        // Email's first pass leaves the sound out of the graph entirely.
        let p = passes(Output::Email, &m, &prep, 5.0, Path::new("/tmp/log"), Route::Software);
        assert!(!p[0].graph.as_deref().unwrap().contains("[aout]"));
        assert!(p[1].graph.as_deref().unwrap().contains("[aout]"));
        // Nothing changed: an MP4 is copied.
        let plain = Prepared::default();
        let p = passes(Output::Mp4, &m, &plain, 10.0, Path::new("/tmp/log"), Route::Software);
        assert!(p[0].graph.is_none() && p[0].args.contains(&"copy".to_string()));
    }

    #[test]
    fn the_sound_chain_runs_in_order_and_stops_a_copy() {
        let mut r = Recipe::parse("mp4+normalise+clean+dehum+both-ears+eq").unwrap();
        r.sound.eq.bands[2].gain = 4.0;
        let all: BTreeSet<Action> = r.actions.clone();
        let chain = r.sound_chain(&all, 1, 60, Vec::new());
        let at = |what: &str| chain.iter().position(|f| f.starts_with(what)).unwrap_or_else(|| panic!("{what} in {chain:?}"));
        assert!(at("afftdn") < at("pan=stereo|c0=c1") && at("pan") < at("highpass") && at("highpass") < at("equalizer"));
        assert!(chain.iter().any(|f| f.starts_with("bandreject=f=120")), "60 Hz overtones: {chain:?}");
        // A plain MP4 with its sound changed: picture copied, sound re-made.
        let m = Media {
            path: "/x/clip.mp4".into(),
            kind: Kind::Video,
            duration: 10.0,
            size: 1,
            width: 1920,
            height: 1080,
            video_codec: Some("h264".into()),
            audio_codec: Some("aac".into()),
            has_audio: true,
            rotated: false,
            rotation: 0.0,
        };
        let prep = Prepared { sound: chain, ..Default::default() };
        let p = passes(Output::Mp4, &m, &prep, 10.0, Path::new("/tmp/log"), Route::Software);
        let args = p[0].args.join(" ");
        assert!(args.contains("-c:v copy") && args.contains("-af afftdn") && args.contains("-c:a aac"), "{args}");
        // A web loop has no sound to change.
        assert!(Action::Normalise.conflict(Some(Output::Loop)).is_some());
    }

    #[test]
    fn the_picture_is_steadied_cropped_turned_lit_then_sped_and_faded() {
        let m = Media {
            path: "/x/clip.mp4".into(),
            kind: Kind::Video,
            duration: 10.0,
            size: 1,
            width: 1920,
            height: 1080,
            video_codec: Some("h264".into()),
            audio_codec: Some("aac".into()),
            has_audio: true,
            rotated: false,
            rotation: 0.0,
        };
        let r = Recipe::parse("whatsapp+stabilise+reframe-9x16+turn-mirror+brighten+speed-2+fade").unwrap();
        assert_eq!(Recipe::parse(&r.id()), Some(r.clone()), "the choices survive the command line: {}", r.id());
        let active = r.active(&m);
        let look = Look::from_light(0.2, 0.4);
        assert!(look.gamma > 1.2 && look.gamma <= 1.45 && look.contrast <= 1.15, "{look:?}");
        let mut prep = Prepared { timeline: Timeline { spans: None, speed: 2.0 }, fade: Some(5.0), ..Default::default() };
        r.picture_into(&mut prep, &active, &m, Some(Path::new("/tmp/s.trf")), Some(look));
        // A 9:16 frame from 1920×1080: 606×1080, in the middle.
        assert_eq!(r.frame(&m), (658, 0, 606, 1080));
        let p = passes(Output::WhatsApp, &m, &prep, 5.0, Path::new("/tmp/log"), Route::Software);
        assert_eq!(p.len(), 2, "Stabilise looks first, in a pass of its own");
        assert!(p[0].args.join(" ").contains("vidstabdetect"));
        let vf = p[1].args.join(" ");
        let at = |what: &str| vf.find(what).unwrap_or_else(|| panic!("{what} in {vf}"));
        // Cut and turned on the picture's own pixels, then shrunk; the rest
        // on the result's.
        assert!(at("crop=606:1080:658:0") < at("hflip") && at("hflip") < at("scale") && at("scale") < at("vidstabtransform"));
        assert!(at("vidstabtransform") < at("eq=gamma") && at("eq=gamma") < at("setpts=PTS/2") && at("setpts") < at("fade=t=in"));
        let detect = p[0].args.join(" ");
        assert!(detect.find("scale").unwrap() < detect.find("vidstabdetect").unwrap(), "Stabilise looks at the shrunk picture: {detect}");
        assert!(vf.contains("afade=t=out:st=4.500") && vf.contains("atempo=2"), "{vf}");
        // Only turned, and otherwise a copy: the tag does it, the picture is copied.
        let r = Recipe::parse("mp4+turn").unwrap();
        let mut prep = Prepared::default();
        r.picture_into(&mut prep, &r.active(&m), &m, None, None);
        assert_eq!(prep.turn_tag, Some((-90.0, false)));
        let p = passes(Output::Mp4, &m, &prep, 10.0, Path::new("/tmp/log"), Route::Software);
        assert!(p[0].args.join(" ").contains("-c:v copy") && p[0].input.join(" ") == "-display_rotation:v:0 -90");
        // Just the sound: no picture actions; speed and fades still.
        assert!(Action::Stabilise.conflict(Some(Output::Sound(SoundFormat::Mp3))).is_some());
        assert!(Action::Speed.conflict(Some(Output::Sound(SoundFormat::Mp3))).is_none());
    }

    #[test]
    fn clipping_is_repaired_first_and_esses_softened_last() {
        let r = Recipe::parse("declip+clean+eq+deess").unwrap();
        let active: BTreeSet<Action> = r.actions.iter().copied().collect();
        let mut r = r;
        r.sound.eq.bands[3].gain = 4.0;
        let v = r.sound_chain(&active, 0, 50, Vec::new());
        assert_eq!(v.first().map(String::as_str), Some(crate::sound::DECLIP), "{v:?}");
        assert_eq!(v.last().map(String::as_str), Some(crate::sound::DEESS), "{v:?}");
    }

    #[test]
    fn colour_comes_after_brighten_and_only_what_moved() {
        let g = Grade { exposure: 0.5, warmth: 0.5, ..Grade::default() };
        let f = g.filters();
        assert!(f[0].starts_with("exposure=exposure=0.500") && f[1].starts_with("colorchannelmixer=rr=1.060:gg=1.000:bb=0.940"), "{f:?}");
        assert!(Grade::default().filters().is_empty() && Grade::default().is_neutral());
        let mut r = Recipe::parse("good+brighten+colour+reframe").unwrap();
        r.picture.grade = g;
        r.picture.frame_size = 0.5;
        let m = Media {
            path: "/x/clip.mp4".into(),
            kind: Kind::Video,
            duration: 10.0,
            size: 1,
            width: 1920,
            height: 1080,
            video_codec: Some("h264".into()),
            audio_codec: None,
            has_audio: false,
            rotated: false,
            rotation: 0.0,
        };
        // Half size: a 9:16 frame 302×540, still in the middle.
        assert_eq!(r.frame(&m), (810, 270, 302, 540));
        let mut prep = Prepared::default();
        r.picture_into(&mut prep, &r.active(&m), &m, None, Some(Look::from_light(0.2, 0.4)));
        let v = prep.picture.join(",");
        assert!(prep.frame.join(",").starts_with("crop"), "{:?}", prep.frame);
        assert!(v.find("eq=gamma").unwrap() < v.find("exposure").unwrap(), "{v}");
    }

    #[test]
    fn names_say_what_was_done() {
        let m = Media {
            path: "/nowhere/clip.mov".into(),
            kind: Kind::Video,
            duration: 10.0,
            size: 1,
            width: 2,
            height: 2,
            video_codec: None,
            audio_codec: None,
            has_audio: true,
            rotated: false,
            rotation: 0.0,
        };
        let r = Recipe::parse("whatsapp+tighten+srt").unwrap();
        let out = r.output_path(&m, None).unwrap();
        assert_eq!(out, PathBuf::from("/nowhere/clip (whatsapp, tight).mp4"));
        assert_eq!(r.extra_path(Extra::Srt, &m, Some(&out)), PathBuf::from("/nowhere/clip (whatsapp, tight).srt"));
        let only = Recipe::parse("srt").unwrap();
        assert_eq!(only.output_path(&m, None), None);
        assert_eq!(only.extra_path(Extra::Srt, &m, None), PathBuf::from("/nowhere/clip.srt"));
        // Actions with no output: the file's own kind.
        assert_eq!(Recipe::parse("tighten").unwrap().output_for(&m), Some(Output::Mp4));
    }
}
