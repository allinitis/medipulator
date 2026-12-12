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
    /// A short silent animated WebP.
    Loop,
    /// A still picture as WebP.
    Webp,
}

/// Every output, in the order of the column's slots.
pub const OUTPUTS: [Output; 12] = [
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
    Output::Loop,
    Output::Webp,
];

impl Output {
    /// Its slot in the column (the sound's format doesn't move it).
    pub fn slot(self) -> usize {
        let same = |o: Output| match (o, self) {
            (Output::Sound(_), Output::Sound(_)) => true,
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
            Output::Sound(_) => m.has_audio && m.kind != Kind::Image,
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
        !matches!(self, Output::Sound(_) | Output::Webp | Output::Join)
    }

    pub fn extension(self) -> &'static str {
        match self {
            Output::Sound(f) => f.ext(),
            Output::Loop | Output::Webp => "webp",
            _ => "mp4",
        }
    }

    /// A word for the file name: "clip (whatsapp).mp4".
    fn suffix(self) -> Option<String> {
        match self {
            Output::Good => Some("small".into()),
            Output::Loop => Some("loop".into()),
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
}

/// In the order of the column's slots.
pub const ACTIONS: [Action; 8] = [
    Action::Tighten,
    Action::Captions,
    Action::LevelVoices,
    Action::Normalise,
    Action::CleanUp,
    Action::RemoveHum,
    Action::BothEars,
    Action::Eq,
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
            _ => true,
        }
    }

    /// Changes only the sound.
    pub fn is_sound(self) -> bool {
        matches!(self, Action::LevelVoices | Action::Normalise | Action::CleanUp | Action::RemoveHum | Action::BothEars | Action::Eq)
    }

    /// Why it can't be done with this output (it stays visible, dimmed,
    /// with this as its reason).
    pub fn conflict(self, output: Option<Output>) -> Option<&'static str> {
        match (self, output?) {
            (_, Output::Join) => Some("not when joining, yet"),
            (_, Output::Webp) => Some("a still picture has no time to change"),
            (Action::Captions, Output::Sound(_)) => Some("just the sound has nowhere to show words"),
            (a, Output::Loop) if a.is_sound() => Some("a web loop has no sound"),
            _ => None,
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "normalize" => Some(Action::Normalise),
            "cleanup" | "clean-up" => Some(Action::CleanUp),
            "hum" => Some(Action::RemoveHum),
            "level-voices" | "levelvoices" => Some(Action::LevelVoices),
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
}

/// A recipe without its cut: what a size guess depends on (with the file).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub output: Option<Output>,
    pub actions: BTreeSet<Action>,
}

impl Recipe {
    pub fn is_empty(&self) -> bool {
        self.output.is_none() && self.actions.is_empty() && self.extras.is_empty()
    }

    pub fn key(&self) -> Key {
        Key { output: self.output, actions: self.actions.clone() }
    }

    pub fn with_trim(mut self, trim: Trim) -> Self {
        self.trim = trim;
        self
    }

    /// `whatsapp+tighten+captions+srt`. Also every old verb id.
    pub fn parse(s: &str) -> Option<Self> {
        let mut r = Recipe::default();
        for token in s.split('+').map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()) {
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
        let mut parts: Vec<&str> = self.output.map(Output::id).into_iter().collect();
        parts.extend(self.actions.iter().map(|a| a.id()));
        parts.extend(self.extras.iter().map(|e| e.id()));
        parts.join("+")
    }

    /// For the list of jobs: "WhatsApp + No pauses + .srt".
    pub fn label(&self) -> String {
        let mut parts: Vec<String> = self.output.map(|o| o.label().to_string()).into_iter().collect();
        parts.extend(self.actions.iter().map(|a| a.label().to_string()));
        parts.extend(self.extras.iter().map(|e| e.label().to_string()));
        parts.join(" + ")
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

    /// The sound's chain, before Normalise: Clean up, Both ears, Level
    /// voices (its filters, already worked out), Remove hum, EQ (`ear`,
    /// `mains`: what was found, unless the recipe says).
    pub fn sound_chain(&self, active: &BTreeSet<Action>, ear: usize, mains: u32, level: Vec<String>) -> Vec<String> {
        use crate::sound;
        let mut v = Vec::new();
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
        v
    }

    /// Where the main result goes: beside the original, never over
    /// anything; called `name` (no extension) if given.
    pub fn output_path(&self, m: &Media, name: Option<&str>) -> Option<PathBuf> {
        let output = self.output_for(m)?;
        let input = &m.path;
        let dir = input.parent().unwrap_or(Path::new("."));
        let ext = output.extension();
        if let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) {
            let clean: String = name.chars().map(|c| if c == '/' || c == '\0' { '-' } else { c }).collect();
            return Some(unique(dir, &clean, ext, input));
        }
        let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "output".into());
        let cut = if self.trim.is_whole() { "" } else { " (cut)" };
        let mut words: Vec<String> = output.suffix().into_iter().collect();
        words.extend(self.active(m).iter().map(|a| a.suffix().to_string()));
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
}

impl Prepared {
    /// Nothing changes but the format (and the cut).
    pub fn plain(&self) -> bool {
        self.timeline.spans.is_none() && self.timeline.speed == 1.0 && self.subs.is_none()
    }
}

/// One ffmpeg run: its filter graph (written to a file and given with
/// `-/filter_complex`), and the arguments after the input.
#[derive(Debug)]
pub struct Pass {
    pub graph: Option<String>,
    pub args: Vec<String>,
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

fn atempo(speed: f64) -> String {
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
    let plain = prep.plain();
    let sound = m.has_audio;
    // Picture actions and the speed come first (phase 3); then the captions.
    let mut picture: Vec<String> = Vec::new();
    if tl.speed != 1.0 {
        picture.push(format!("setpts=PTS/{:.4}", tl.speed));
    }
    if let Some(subs) = &prep.subs {
        picture.push(subtitles(subs));
    }
    let voice: Vec<String> = prep.sound.clone();
    let one = |graph: Option<String>, args: Vec<String>| vec![Pass { graph, args }];
    match output {
        Output::Webp => one(None, s(&["-c:v", "libwebp", "-quality", "82"])),
        Output::Join => Vec::new(),
        Output::Sound(f) => {
            let (graph, mut args) = wire(tl, None, Some(voice));
            if graph.is_none() {
                args.insert(0, "-vn".into());
            }
            args.extend(verbs::sound_codec(f.ext()));
            one(graph, args)
        }
        Output::Loop => {
            picture.push("fps=12,scale='min(480,iw)':-2:flags=lanczos".into());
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
            one(None, a)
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
            Plan::Quality { codec, crf, max_side, fps, audio_kbps } => {
                picture.push(verbs::video_filter(max_side, fps, route));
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
                let (side, video_kbps) = verbs::size_plan(bytes, secs, max_side, audio_kbps, m);
                picture.push(verbs::video_filter(side, Some(30), Route::Software));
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
                vec![Pass { graph: g1, args: first }, Pass { graph: g2, args: second }]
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
    fn the_graph_cuts_then_captions_then_scales() {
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
        };
        let prep = Prepared {
            timeline: Timeline { spans: Some(vec![(0.0, 2.0), (5.0, 8.0)]), speed: 1.0 },
            subs: Some("/tmp/c.srt".into()),
            sound: Vec::new(),
        };
        let p = passes(Output::WhatsApp, &m, &prep, 5.0, Path::new("/tmp/log"), Route::Software);
        let g = p[0].graph.as_deref().unwrap();
        let (cut, subs, scale) = (g.find("concat").unwrap(), g.find("subtitles").unwrap(), g.find("scale=").unwrap());
        assert!(cut < subs && subs < scale, "{g}");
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
        };
        let prep = Prepared { sound: chain, ..Default::default() };
        let p = passes(Output::Mp4, &m, &prep, 10.0, Path::new("/tmp/log"), Route::Software);
        let args = p[0].args.join(" ");
        assert!(args.contains("-c:v copy") && args.contains("-af afftdn") && args.contains("-c:a aac"), "{args}");
        // A web loop has no sound to change.
        assert!(Action::Normalise.conflict(Some(Output::Loop)).is_some());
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
