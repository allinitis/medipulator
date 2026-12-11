//! Running ffmpeg on one file, on its own thread, with progress.

use std::io::{BufRead as _, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, Result, bail};

use crate::media::{self, Media};
use crate::verbs::{self, Trim, Verb};
use crate::speech;

/// What to do to a file.
#[derive(Clone, Debug)]
pub enum Action {
    Verb(Verb, Trim),
    /// Send it somewhere (made into something first, if asked).
    Send(Sending),
    /// Stitch these together, in this order, each with its own cut.
    Join(Vec<(PathBuf, Trim)>),
}

impl Action {
    pub fn label(&self) -> String {
        match self {
            Action::Verb(v, _) => v.label().into(),
            Action::Send(s) => match &s.first {
                Some((v, _)) => format!("{} → {}", v.label(), s.dest.name),
                None => format!("to {}", s.dest.name),
            },
            Action::Join(_) => "Join".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Sending {
    pub dest: crate::dest::Destination,
    pub details: crate::dest::Details,
    /// Make it into this first, and send that.
    pub first: Option<(Verb, Trim)>,
}

#[derive(Debug)]
pub enum Update {
    /// 0..1, or None when there's no telling (uploads).
    Progress(Option<f32>),
    /// Where the sent file can be seen.
    Link(String),
    Done(Result<PathBuf, String>),
}

pub fn spawn(input: PathBuf, action: Action) -> async_channel::Receiver<Update> {
    spawn_named(input, action, None).0
}

/// A job that can be stopped (set the flag) and, for a verb, given its
/// result's name (without the extension).
pub fn spawn_named(
    input: PathBuf,
    action: Action,
    name: Option<String>,
) -> (async_channel::Receiver<Update>, Arc<AtomicBool>) {
    let (tx, rx) = async_channel::unbounded();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::spawn(move || {
        STOP.with(|s| *s.borrow_mut() = Some(flag));
        let result = match &action {
            Action::Verb(verb, trim) => run_verb(&input, *verb, trim, name.as_deref(), &tx),
            Action::Send(sending) => send(&input, sending, &tx),
            Action::Join(parts) => join(parts, &tx),
        };
        let result = if stopped() { Err(anyhow::anyhow!(STOPPED)) } else { result };
        tx.send_blocking(Update::Done(result.map_err(|e| format!("{e:#}")))).ok();
    });
    (rx, stop)
}

/// What a stopped job says instead of an error.
pub const STOPPED: &str = "stopped";

thread_local! {
    /// This job thread's stop flag.
    static STOP: std::cell::RefCell<Option<Arc<AtomicBool>>> = const { std::cell::RefCell::new(None) };
}

/// Whether the job running on this thread has been asked to stop.
pub fn stopped() -> bool {
    STOP.with(|s| s.borrow().as_ref().is_some_and(|f| f.load(Ordering::Relaxed)))
}

fn run_verb(
    input: &Path,
    verb: Verb,
    trim: &Trim,
    name: Option<&str>,
    tx: &async_channel::Sender<Update>,
) -> Result<PathBuf> {
    let m = media::probe(input)?;
    if !verb.fits(&m) {
        bail!("{} can't be used on {}", verb.label(), m.name());
    }
    let out = verb.output_named(input, trim, name);
    // Written under a temporary name, so a half-made file never looks finished.
    let part = part_path(&out);
    tx.send_blocking(Update::Progress(Some(0.0))).ok();
    let progress = |f| {
        tx.send_blocking(Update::Progress(Some(f))).ok();
    };
    let result = if verbs::SPEECH.contains(&verb) {
        speech_job(&m, verb, trim, &part, progress)
    } else {
        encode(&m, verb, trim, &part, progress)
    };
    match result {
        Ok(()) => {
            std::fs::rename(&part, &out).context("moving the result into place")?;
            Ok(out)
        }
        Err(e) => {
            std::fs::remove_file(&part).ok();
            Err(e)
        }
    }
}

/// Runs all of a verb's passes, progress 0..1 across them.
fn encode(m: &Media, verb: Verb, trim: &Trim, out: &Path, mut progress: impl FnMut(f32)) -> Result<()> {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let passlog = std::env::temp_dir().join(format!("medipulator-{}-{n}", std::process::id()));
    let length = trim.length(m);
    let mut result = Ok(());
    for route in routes_for(m, verb) {
        let passes = verb.passes(m, trim, &passlog, route);
        let count = passes.len();
        let mut input = route.input_args();
        input.extend(trim.input_args(m));
        for (i, args) in passes.iter().enumerate() {
            let last = i + 1 == count;
            let target: &Path = if last { out } else { Path::new(crate::platform::NULL) };
            result = ffmpeg(&m.path, &input, args, target, length, |f| progress((i as f32 + f) / count as f32));
            if result.is_err() {
                break;
            }
        }
        if stopped() {
            break;
        }
        match &result {
            Ok(()) => break,
            Err(e) => eprintln!("medipulator: the {} couldn't ({e:#}); trying the next way", route.label()),
        }
    }
    // x264's two-pass logs.
    for ext in ["-0.log", "-0.log.mbtree", "-0.log.temp", "-0.log.mbtree.temp"] {
        std::fs::remove_file(format!("{}{ext}", passlog.display())).ok();
    }
    result
}

/// Sends `input` (or what `first` makes of it) to its destination.
fn send(input: &Path, s: &Sending, tx: &async_channel::Sender<Update>) -> Result<PathBuf> {
    let (file, share) = match s.first {
        Some((verb, trim)) => {
            // Its own progress fills the first part, the upload the rest.
            let (inner, rx) = async_channel::unbounded();
            let made = std::thread::scope(|scope| {
                let forward = scope.spawn(|| {
                    while let Ok(Update::Progress(Some(p))) = rx.recv_blocking() {
                        tx.send_blocking(Update::Progress(Some(0.6 * p))).ok();
                    }
                });
                let made = run_verb(input, verb, &trim, None, &inner);
                drop(inner);
                forward.join().ok();
                made
            })?;
            (made, 0.6)
        }
        None => (input.to_path_buf(), 0.0),
    };
    if stopped() {
        bail!(STOPPED);
    }
    let link = s.dest.send(&file, &s.details, |p| {
        let p = p.map(|p| share + (1.0 - share) * p);
        tx.send_blocking(Update::Progress(p)).ok();
    })?;
    if let Some(link) = link {
        tx.send_blocking(Update::Link(link)).ok();
    }
    Ok(file)
}

/// Subtitles, captions, transcripts and cutting the pauses.
fn speech_job(m: &Media, verb: Verb, trim: &Trim, out: &Path, mut progress: impl FnMut(f32)) -> Result<()> {
    let audio = speech::decode(m, trim)?;
    progress(0.04);
    match verb {
        Verb::Tighten => {
            let spans = speech::keep_spans(&audio, 0.6, 0.15);
            let video = m.kind == media::Kind::Video;
            let graph = speech::keep_filter(&spans, video, true)?;
            // Long graphs go in a file (a talk can have hundreds of pauses).
            let script = temp_path("tighten", "txt");
            std::fs::write(&script, &graph)?;
            let length = speech::kept(&spans);
            let ext = out.extension().and_then(|e| e.to_str()).unwrap_or("mp4").to_string();
            let mut result = Ok(());
            let encoders: Vec<Vec<String>> = if !video {
                vec![verbs::sound_codec(&ext)]
            } else if crate::hw::nvenc() {
                vec![verbs::nvenc(20, crate::hw::Route::CardEncode), x264(20)]
            } else {
                vec![x264(20)]
            };
            for encoder in encoders {
                let mut args: Vec<String> = vec!["-/filter_complex".into(), script.to_string_lossy().into_owned()];
                if video {
                    args.extend(["-map", "[v]", "-map", "[a]"].map(String::from));
                    args.extend(encoder);
                    args.extend(["-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"].map(String::from));
                } else {
                    args.extend(["-map", "[a]"].map(String::from));
                    args.extend(encoder);
                }
                if out.extension().is_some_and(|e| e == "mp3") {
                    args.extend(["-f", "mp3"].map(String::from));
                }
                result = ffmpeg(&m.path, &trim.input_args(m), &args, out, length, |f| progress(0.06 + 0.94 * f));
                if result.is_ok() || stopped() {
                    break;
                }
            }
            std::fs::remove_file(&script).ok();
            result
        }
        _ => {
            // The first time, the model comes down first (most of the wait).
            let fetch = speech::model_dir().is_none();
            let start = if fetch { 0.45 } else { 0.04 };
            speech::ensure_model(|f| progress(0.04 + 0.41 * f))?;
            let share = if verb == Verb::Captioned { 0.64 - start } else { 1.0 - start };
            let words = speech::words(&audio, |f| progress(start + share * f))?;
            if words.is_empty() {
                bail!("no speech heard");
            }
            match verb {
                Verb::Transcript => Ok(std::fs::write(out, speech::transcript(&words))?),
                Verb::Subtitles => Ok(std::fs::write(out, speech::srt(&speech::cues(&words)))?),
                _ => captioned(m, trim, &speech::cues(&words), out, |f| progress(0.64 + 0.36 * f)),
            }
        }
    }
}

/// The video with its captions drawn in: clean white type with a soft dark
/// edge, low in the picture.
fn captioned(m: &Media, trim: &Trim, cues: &[speech::Cue], out: &Path, mut progress: impl FnMut(f32)) -> Result<()> {
    // A plain name: the subtitles filter's path syntax is fussy.
    let srt = temp_path("captions", "srt");
    std::fs::write(&srt, speech::srt(cues))?;
    let style = "FontName=Noto Sans,Bold=1,FontSize=15,PrimaryColour=&H00FFFFFF,OutlineColour=&H60000000,\
                 BackColour=&H00000000,BorderStyle=1,Outline=1.2,Shadow=0.6,MarginV=22";
    let vf = format!(
        "scale='min(1920,iw)':'min(1920,ih)':force_original_aspect_ratio=decrease:force_divisible_by=2,\
         subtitles={}:force_style='{style}'",
        srt.display()
    );
    let encoders = if crate::hw::nvenc() {
        vec![verbs::nvenc(20, crate::hw::Route::CardEncode), x264(20)]
    } else {
        vec![x264(20)]
    };
    let mut result = Ok(());
    for encoder in encoders {
        let mut args: Vec<String> = ["-map", "0:v:0", "-map", "0:a:0?", "-vf", &vf].map(String::from).to_vec();
        args.extend(encoder);
        args.extend(["-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"].map(String::from));
        result = ffmpeg(&m.path, &trim.input_args(m), &args, out, trim.length(m), &mut progress);
        if result.is_ok() || stopped() {
            break;
        }
    }
    std::fs::remove_file(&srt).ok();
    result
}

fn temp_path(what: &str, ext: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("medipulator-{what}-{}-{n}.{ext}", std::process::id()))
}

/// The ways to try making `verb` from `m`, best first.
fn routes_for(m: &Media, verb: Verb) -> Vec<crate::hw::Route> {
    if verb.uses_card(m) { crate::hw::routes(m) } else { vec![crate::hw::Route::Software] }
}

/// Joins videos (fitted to the first one's frame, H.264) or recordings
/// (MP3, or WAV if they're all WAV) into one file beside the first.
fn join(parts: &[(PathBuf, Trim)], tx: &async_channel::Sender<Update>) -> Result<PathBuf> {
    let media: Vec<(Media, Trim)> =
        parts.iter().map(|(p, t)| Ok((media::probe(p)?, *t))).collect::<Result<_>>()?;
    let Some((first, _)) = media.first() else { bail!("nothing to join") };
    let video = media.iter().all(|(m, _)| m.kind == media::Kind::Video);
    if !video && !media.iter().all(|(m, _)| m.kind == media::Kind::Audio) {
        bail!("can only join videos with videos, or recordings with recordings");
    }
    let all_wav = media.iter().all(|(m, _)| m.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav")));
    let ext = if video { "mp4" } else if all_wav { "wav" } else { "mp3" };
    let stem = first.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let dir = first.path.parent().unwrap_or(Path::new("."));
    let mut out = dir.join(format!("{stem} (joined).{ext}"));
    let mut n = 2;
    while out.exists() {
        out = dir.join(format!("{stem} (joined) {n}.{ext}"));
        n += 1;
    }
    let part = part_path(&out);

    // The frame: the first video's, at most 1920 on its long side.
    let (fw, fh) = {
        let (w, h) = crate::player::fit(first.width, first.height, 1920.0, 1920.0);
        (w.min(first.width.max(2) as usize) / 2 * 2, h.min(first.height.max(2) as usize) / 2 * 2)
    };
    let mut cmd = crate::platform::tool("ffmpeg");
    cmd.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-nostats", "-progress", "pipe:1"]);
    let mut filter = String::new();
    let mut inputs = 0;
    let mut streams = String::new();
    for (m, trim) in &media {
        cmd.args(trim.input_args(m)).arg("-i").arg(&m.path);
        let i = inputs;
        inputs += 1;
        let len = trim.length(m);
        if video {
            filter += &format!(
                "[{i}:v:0]scale={fw}:{fh}:force_original_aspect_ratio=decrease,pad={fw}:{fh}:-1:-1,setsar=1,fps=30,format=yuv420p[v{i}];"
            );
        }
        // Silent parts get silence, so every piece has sound.
        let a = if m.has_audio {
            format!("{i}:a:0")
        } else {
            cmd.args(["-f", "lavfi", "-t", &format!("{len:.3}"), "-i", "anullsrc=r=48000:cl=stereo"]);
            let s = inputs;
            inputs += 1;
            format!("{s}:a:0")
        };
        filter += &format!("[{a}]aresample=48000,aformat=channel_layouts=stereo[a{i}];");
        streams += &if video { format!("[v{i}][a{i}]") } else { format!("[a{i}]") };
    }
    let n = media.len();
    filter += &if video {
        format!("{streams}concat=n={n}:v=1:a=1[v][a]")
    } else {
        format!("{streams}concat=n={n}:v=0:a=1[a]")
    };
    cmd.args(["-filter_complex", &filter]);
    // Build it twice if need be: on the card, then (if that fails) x264.
    let base = cmd;
    let encoders: Vec<Vec<String>> = if !video {
        vec![vec![]]
    } else if crate::hw::nvenc() {
        vec![crate::verbs::nvenc(20, crate::hw::Route::CardEncode), x264(20)]
    } else {
        vec![x264(20)]
    };
    let total: f64 = media.iter().map(|(m, t)| t.length(m)).sum();
    let mut result = Ok(());
    for encoder in encoders {
        let mut cmd = Command::new(base.get_program());
        cmd.args(base.get_args());
        if video {
            cmd.args(["-map", "[v]", "-map", "[a]"]).args(&encoder);
            cmd.args(["-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"]);
        } else if all_wav {
            cmd.args(["-map", "[a]", "-c:a", "pcm_s16le"]);
        } else {
            cmd.args(["-map", "[a]", "-c:a", "libmp3lame", "-q:a", "2"]);
        }
        cmd.arg(&part);
        tx.send_blocking(Update::Progress(Some(0.0))).ok();
        result = run_with_progress(cmd, total, |f| {
            tx.send_blocking(Update::Progress(Some(f))).ok();
        });
        if result.is_ok() || stopped() {
            break;
        }
    }
    match result {
        Ok(()) => {
            std::fs::rename(&part, &out).context("moving the result into place")?;
            Ok(out)
        }
        Err(e) => {
            std::fs::remove_file(&part).ok();
            Err(e)
        }
    }
}

fn x264(crf: u8) -> Vec<String> {
    ["-c:v", "libx264", "-preset", "medium", "-crf", &crf.to_string(), "-pix_fmt", "yuv420p"].map(str::to_owned).to_vec()
}

fn part_path(out: &Path) -> PathBuf {
    let stem = out.file_stem().unwrap_or_default().to_string_lossy();
    let ext = out.extension().unwrap_or_default().to_string_lossy();
    out.with_file_name(format!(".{stem}.part.{ext}"))
}

/// Runs ffmpeg, calling `progress` with 0..1 as it goes (`length`: seconds
/// of output expected).
pub fn ffmpeg(
    input: &Path,
    input_args: &[String],
    args: &[String],
    out: &Path,
    length: f64,
    progress: impl FnMut(f32),
) -> Result<()> {
    let mut cmd = crate::platform::tool("ffmpeg");
    cmd.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-nostats", "-progress", "pipe:1"])
        .args(input_args)
        .arg("-i")
        .arg(input)
        .args(args)
        .arg(out);
    run_with_progress(cmd, length, progress)
}

/// Runs an ffmpeg that was given `-progress pipe:1`, reporting 0..1.
fn run_with_progress(mut cmd: Command, length: f64, mut progress: impl FnMut(f32)) -> Result<()> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("couldn't run ffmpeg (is it installed?)")?;
    let mut stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut s = String::new();
        stderr.read_to_string(&mut s).ok();
        s
    });
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let Ok(line) = line else { break };
        if stopped() {
            child.kill().ok();
            child.wait().ok();
            bail!(STOPPED);
        }
        if let Some(us) = line.strip_prefix("out_time_us=")
            && let Ok(us) = us.trim().parse::<f64>()
            && length > 0.0
        {
            progress((us / 1e6 / length).clamp(0.0, 1.0) as f32);
        } else if line == "progress=end" {
            progress(1.0);
        }
    }
    let status = child.wait()?;
    let errors = errors.join().unwrap_or_default();
    if !status.success() {
        let last = errors.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("ffmpeg failed");
        bail!("{last}");
    }
    Ok(())
}

pub fn nautilus_scripts_dir() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
    data.join("nautilus/scripts")
}

/// A few seconds encoded exactly as `verb` would, from `at`: for guessing
/// the result's size and for comparing quality. The caller removes it.
pub struct Sample {
    pub path: PathBuf,
    /// Seconds into the original where it starts.
    pub at: f64,
    pub secs: f64,
    pub bytes: u64,
}

impl Drop for Sample {
    fn drop(&mut self) {
        std::fs::remove_file(&self.path).ok();
    }
}

pub const SAMPLE_SECS: f64 = 3.0;

/// Encodes a sample from the middle of `trim` (or from `at`, if given).
pub fn sample(m: &Media, verb: Verb, trim: &Trim, at: Option<f64>) -> Result<Sample> {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("medipulator-sample-{}-{n}.mp4", std::process::id()));
    let length = trim.length(m);
    let secs = SAMPLE_SECS.min(length);
    let at = at.unwrap_or(trim.start + (length - secs) / 2.0).clamp(0.0, (m.duration - secs).max(0.0));
    // The sample's own bitrate plan must be the whole file's (a 3 s clip
    // "under 25 MB" would get an absurd bitrate), so plan for the whole
    // trim and only encode a slice of it.
    let window = Trim { start: at, end: Some(at + secs) };
    let passlog = std::env::temp_dir().join(format!("medipulator-sample-{}-{n}", std::process::id()));
    let mut result = Ok(());
    for route in routes_for(m, verb) {
        let passes = verb.passes(m, trim, &passlog, route);
        let count = passes.len();
        let mut input = route.input_args();
        input.extend(window.input_args(m));
        result = passes.iter().enumerate().try_for_each(|(i, args)| {
            let target: &Path = if i + 1 == count { &path } else { Path::new(crate::platform::NULL) };
            ffmpeg(&m.path, &input, args, target, secs, |_| {})
        });
        if result.is_ok() || stopped() {
            break;
        }
    }
    result?;
    for ext in ["-0.log", "-0.log.mbtree"] {
        std::fs::remove_file(format!("{}{ext}", passlog.display())).ok();
    }
    let bytes = std::fs::metadata(&path).map(|md| md.len()).unwrap_or(0);
    Ok(Sample { path, at, secs, bytes })
}

impl Sample {
    /// The whole result's size, guessed from this slice.
    pub fn estimate(&self, m: &Media, trim: &Trim) -> u64 {
        (self.bytes as f64 / self.secs.max(0.1) * trim.length(m)) as u64
    }
}
