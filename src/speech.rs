//! Words out of the sound: subtitles, captions and transcripts.
//!
//! The model is NVIDIA's Parakeet TDT 0.6B v2 (English, with capitals and
//! punctuation and a time for every word), as in Dictate. It's looked for in
//! $MEDIPULATOR_MODELS, Medipulator's models folder (downloaded there on
//! first use; ~/.local/share/medipulator/models on Linux), then Dictate's
//! models folder.
//!
//! Also the pauses: where the sound drops to the room's own quiet, for
//! cutting them out. That needs no model.

use std::io::Read as _;
use std::path::PathBuf;
use std::process::Stdio;

use anyhow::{Context as _, Result, anyhow, bail};
use parakeet_rs::{ExecutionConfig, ParakeetTDT, TimestampMode, Transcriber};

use crate::media::Media;
use crate::verbs::Trim;

pub const RATE: u32 = 16_000;
const MODEL: &str = "parakeet-tdt-v2";

/// Where the speech model is, if it's anywhere.
pub fn model_dir() -> Option<PathBuf> {
    // Remembered once found (it doesn't move); looked for again until then,
    // since it may be downloaded meanwhile.
    static FOUND: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
    let mut found = FOUND.lock().unwrap();
    if found.is_none() {
        *found = find_model();
    }
    found.clone()
}

/// Where Medipulator keeps the models it downloads.
pub fn models_dir() -> PathBuf {
    crate::platform::data_dir().join("models")
}

/// About how much the model download is, for saying so.
pub const MODEL_SIZE: &str = "660 MB";

pub const MODEL_URL: &str = "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v2-onnx/resolve/main";
const MODEL_FILES: [&str; 4] = ["config.json", "vocab.txt", "decoder_joint-model.int8.onnx", "encoder-model.int8.onnx"];

/// The model, downloaded first if it isn't here (`progress` 0..1 meanwhile;
/// most of it is the encoder). Into a side folder, moved into place only
/// when complete.
pub fn ensure_model(mut progress: impl FnMut(f32)) -> Result<PathBuf> {
    if let Some(dir) = model_dir() {
        return Ok(dir);
    }
    let dir = models_dir().join(MODEL);
    let part = models_dir().join(format!("{MODEL}.part"));
    std::fs::create_dir_all(&part)?;
    // The share of the whole each file is, roughly by size.
    let shares = [0.0, 0.0, 0.014, 0.986];
    let mut done = 0.0;
    for (file, share) in MODEL_FILES.iter().zip(shares) {
        let target = part.join(file);
        if !target.exists() {
            download(&format!("{MODEL_URL}/{file}"), &target, |f| progress(done + share * f))?;
        }
        done += share;
    }
    std::fs::rename(&part, &dir).context("putting the model in place")?;
    model_dir().ok_or_else(|| anyhow!("the model downloaded but can't be found"))
}

/// curl, following redirects, with its progress read; resumable.
pub fn download(url: &str, to: &std::path::Path, mut progress: impl FnMut(f32)) -> Result<()> {
    let tmp = to.with_extension("partial");
    let mut cmd = std::process::Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    crate::platform::quiet(&mut cmd);
    let mut child = cmd
        .args(["-L", "--fail", "--show-error", "--progress-bar", "-C", "-", "-o"])
        .arg(&tmp)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("couldn't run curl")?;
    let mut err = child.stderr.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut buf = [0u8; 1024];
        let mut acc = String::new();
        while let Ok(n) = err.read(&mut buf) {
            if n == 0 {
                break;
            }
            acc.push_str(&String::from_utf8_lossy(&buf[..n]));
            while let Some(i) = acc.find(['\r', '\n']) {
                let line: String = acc.drain(..=i).collect();
                tx.send(line).ok();
            }
        }
        tx.send(acc).ok();
    });
    let mut last = String::new();
    loop {
        match rx.recv_timeout(std::time::Duration::from_millis(200)) {
            Ok(line) => {
                if let Some(p) = line.split_whitespace().find_map(|w| w.strip_suffix('%')?.parse::<f32>().ok()) {
                    progress(p / 100.0);
                } else if !line.trim().is_empty() && !line.trim_start().starts_with('#') {
                    last = line.trim().to_string();
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if crate::job::stopped() {
            child.kill().ok();
            child.wait().ok();
            bail!(crate::job::STOPPED);
        }
    }
    if !child.wait()?.success() {
        bail!("downloading the speech model failed: {}", last.trim_start_matches("curl: "));
    }
    std::fs::rename(&tmp, to)?;
    Ok(())
}

fn find_model() -> Option<PathBuf> {
    let mut places = Vec::new();
    if let Some(d) = std::env::var_os("MEDIPULATOR_MODELS") {
        places.push(PathBuf::from(d));
    }
    places.push(models_dir());
    places.push(crate::platform::home().join("Documents/PROJECTS/Dictate/models"));
    places.into_iter().map(|p| p.join(MODEL)).find(|p| p.join("vocab.txt").exists())
}

/// The sound of `m` (within `trim`), 16 kHz mono.
pub fn decode(m: &Media, trim: &Trim) -> Result<Vec<f32>> {
    let mut child = crate::hw::ffmpeg(false)
        .args(["-hide_banner", "-nostdin", "-loglevel", "error"])
        .args(trim.input_args(m))
        .arg("-i")
        .arg(&m.path)
        .args(["-vn", "-ac", "1", "-ar", &RATE.to_string(), "-f", "f32le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("couldn't run ffmpeg")?;
    let mut bytes = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut bytes)?;
    child.wait()?;
    Ok(bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
}

// ------------------------------------------------------------------ words

#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    /// Seconds from the start of the (trimmed) sound.
    pub start: f64,
    pub end: f64,
}

/// Every word said, with its time. `progress` goes 0..1.
pub fn words(audio: &[f32], mut progress: impl FnMut(f32)) -> Result<Vec<Word>> {
    let dir = model_dir().ok_or_else(|| anyhow!("the speech model isn't here"))?;
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).clamp(2, 8);
    let config = ExecutionConfig::new().with_intra_threads(threads).with_environment(ort_env()?.clone());
    let mut model = ParakeetTDT::from_pretrained(&dir, Some(config))
        .map_err(|e| anyhow!("loading the speech model from {}: {e}", dir.display()))?;
    progress(0.02);
    let pieces = pieces(audio);
    let total = audio.len().max(1) as f32;
    let mut out = Vec::new();
    for (a, b) in pieces {
        if crate::job::stopped() {
            bail!(crate::job::STOPPED);
        }
        let chunk = &audio[a..b];
        if crate::speech::loud(chunk) {
            let result = model
                .transcribe_samples(chunk.to_vec(), RATE, 1, Some(TimestampMode::Words))
                .map_err(|e| anyhow!("speech recognition: {e}"))?;
            let offset = a as f64 / RATE as f64;
            for t in result.tokens {
                let text = t.text.trim();
                if text.is_empty() {
                    continue;
                }
                // Punctuation comes as words of its own: it belongs to the
                // word before.
                let punctuation = text.chars().all(|c| c.is_ascii_punctuation() && c != '\'' && c != '"');
                match out.last_mut() {
                    Some(prev) if punctuation => {
                        let prev: &mut Word = prev;
                        prev.text.push_str(text);
                        prev.end = prev.end.max(offset + t.end as f64);
                    }
                    _ => out.push(Word { text: text.to_string(), start: offset + t.start as f64, end: offset + t.end as f64 }),
                }
            }
        }
        progress(0.02 + 0.98 * b as f32 / total);
    }
    Ok(out)
}

fn ort_env() -> Result<&'static parakeet_rs::ort::environment::Environment> {
    static ENV: std::sync::OnceLock<parakeet_rs::ort::environment::Environment> = std::sync::OnceLock::new();
    if let Some(env) = ENV.get() {
        return Ok(env);
    }
    let env = parakeet_rs::ort::init().with_name("medipulator").build()?;
    Ok(ENV.get_or_init(|| env))
}

/// The model hears best in pieces under half a minute: cut at the quietest
/// moment of each piece's last few seconds, so no word is split.
fn pieces(audio: &[f32]) -> Vec<(usize, usize)> {
    const MAX: usize = 24 * RATE as usize;
    const LOOK: usize = 6 * RATE as usize;
    const WIN: usize = RATE as usize / 50; // 20 ms
    let mut out = Vec::new();
    let mut a = 0;
    while a < audio.len() {
        let mut b = (a + MAX).min(audio.len());
        if b < audio.len() {
            let from = b - LOOK;
            b = (from..b - WIN)
                .step_by(WIN)
                .min_by(|&x, &y| energy(&audio[x..x + WIN]).total_cmp(&energy(&audio[y..y + WIN])))
                .map_or(b, |x| x + WIN / 2);
        }
        out.push((a, b));
        a = b;
    }
    out
}

fn energy(s: &[f32]) -> f32 {
    s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32
}

/// Whether there's anything louder than room noise.
pub fn loud(audio: &[f32]) -> bool {
    audio.chunks(480).any(|w| energy(w).sqrt() > 0.01)
}

// --------------------------------------------------------------- captions

/// One caption: up to two lines, shown from `start` to `end`.
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub lines: Vec<String>,
}

/// Words into captions that read comfortably: at most two lines of ~42
/// characters and ~6 seconds, broken at pauses and sentence ends.
pub fn cues(words: &[Word]) -> Vec<Cue> {
    const LINE: usize = 42;
    let mut out = Vec::new();
    let mut cur: Vec<&Word> = Vec::new();
    let len = |ws: &[&Word]| ws.iter().map(|w| w.text.chars().count() + 1).sum::<usize>();
    for w in words {
        if let Some(last) = cur.last() {
            let gap = w.start - last.end;
            let long = len(&cur) + w.text.chars().count() > LINE * 2;
            let slow = w.end - cur[0].start > 6.0;
            let sentence = last.text.ends_with(['.', '?', '!']) && len(&cur) > 18;
            if gap > 0.7 || long || slow || sentence {
                out.push(cue(&cur, LINE));
                cur.clear();
            }
        }
        cur.push(w);
    }
    if !cur.is_empty() {
        out.push(cue(&cur, LINE));
    }
    // Linger a little (reading time), never into the next.
    for i in 0..out.len() {
        let next = out.get(i + 1).map_or(f64::MAX, |n| n.start - 0.05);
        let c = &mut out[i];
        c.end = (c.end + 0.6).max(c.start + 1.0).min(next).max(c.start + 0.3);
    }
    out
}

fn cue(words: &[&Word], line: usize) -> Cue {
    let text: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
    let joined = text.join(" ");
    let lines = if joined.chars().count() <= line {
        vec![joined]
    } else {
        // Two lines, as even as the words allow.
        let total = joined.chars().count();
        let mut best = (usize::MAX, 1);
        let mut acc = 0;
        for i in 1..text.len() {
            acc += text[i - 1].chars().count() + 1;
            let diff = (2 * acc).abs_diff(total);
            if diff < best.0 {
                best = (diff, i);
            }
        }
        vec![text[..best.1].join(" "), text[best.1..].join(" ")]
    };
    Cue { start: words[0].start, end: words[words.len() - 1].end, lines }
}

pub fn srt(cues: &[Cue]) -> String {
    let t = |s: f64| {
        let ms = (s.max(0.0) * 1000.0).round() as u64;
        format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    };
    cues.iter()
        .enumerate()
        .map(|(i, c)| format!("{}\n{} --> {}\n{}\n", i + 1, t(c.start), t(c.end), c.lines.join("\n")))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Plain text: sentences run on, a new paragraph after a long pause.
pub fn transcript(words: &[Word]) -> String {
    let mut out = String::new();
    let mut last_end = None;
    for w in words {
        match last_end {
            Some(e) if w.start - e > 2.0 => out.push_str("\n\n"),
            Some(_) => out.push(' '),
            None => {}
        }
        out.push_str(&w.text);
        last_end = Some(w.end);
    }
    out.push('\n');
    out
}

// ----------------------------------------------------------------- pauses

/// The stretches to keep (seconds into the trimmed sound) once the pauses
/// are taken out. A pause is ≥ `min_pause` s below the quiet line, set
/// between the room's floor and the speech's level; each cut leaves `pad`
/// s of quiet on either side, so speech never starts abruptly.
pub fn keep_spans(audio: &[f32], min_pause: f64, pad: f64) -> Vec<(f64, f64)> {
    const WIN: usize = RATE as usize / 50; // 20 ms
    let db: Vec<f32> = audio.chunks(WIN).map(|w| 10.0 * energy(w).max(1e-10).log10()).collect();
    if db.is_empty() {
        return Vec::new();
    }
    let mut sorted = db.clone();
    sorted.sort_by(f32::total_cmp);
    let floor = sorted[sorted.len() / 10];
    let speech = sorted[sorted.len() * 9 / 10];
    // A quarter of the way up from the floor, and never above -35 dB.
    let line = (floor + (speech - floor) * 0.25).min(-35.0).max(floor + 3.0);
    let step = WIN as f64 / RATE as f64;
    let total = audio.len() as f64 / RATE as f64;
    let mut keep = Vec::new();
    let mut start = 0.0;
    let mut quiet_from: Option<usize> = None;
    for (i, &d) in db.iter().chain(std::iter::once(&f32::MAX)).enumerate() {
        if d < line {
            quiet_from.get_or_insert(i);
            continue;
        }
        if let Some(q) = quiet_from.take() {
            let (qa, qb) = (q as f64 * step, i as f64 * step);
            let at_end = i >= db.len();
            if qb - qa >= min_pause || (at_end && qb - qa > pad) {
                let end = if q == 0 { 0.0 } else { qa + pad };
                if end > start {
                    keep.push((start, end.min(total)));
                }
                start = if at_end { total } else { (qb - pad).max(end) };
            }
        }
    }
    if start < total {
        keep.push((start, total));
    }
    keep.retain(|(a, b)| b - a > 0.05);
    keep
}

/// An ffmpeg filter graph keeping only `spans` of input 0, joined: outputs
/// [v] and/or [a]. Trim-and-join keeps picture and sound together even for
/// phones' uneven frame rates.
pub fn keep_filter(spans: &[(f64, f64)], video: bool, audio: bool) -> Result<String> {
    if spans.is_empty() {
        bail!("it's all quiet: nothing would be left");
    }
    let mut f = String::new();
    let n = spans.len();
    if video {
        f += &format!("[0:v:0]split={n}{};", (0..n).map(|i| format!("[vs{i}]")).collect::<String>());
    }
    if audio {
        f += &format!("[0:a:0]asplit={n}{};", (0..n).map(|i| format!("[as{i}]")).collect::<String>());
    }
    let mut streams = String::new();
    for (i, (a, b)) in spans.iter().enumerate() {
        if video {
            f += &format!("[vs{i}]trim=start={a:.3}:end={b:.3},setpts=PTS-STARTPTS[v{i}];");
            streams += &format!("[v{i}]");
        }
        if audio {
            f += &format!("[as{i}]atrim=start={a:.3}:end={b:.3},asetpts=PTS-STARTPTS[a{i}];");
            streams += &format!("[a{i}]");
        }
    }
    f += &format!(
        "{streams}concat=n={n}:v={}:a={}{}{}",
        video as u8,
        audio as u8,
        if video { "[v]" } else { "" },
        if audio { "[a]" } else { "" }
    );
    Ok(f)
}

pub fn kept(spans: &[(f64, f64)]) -> f64 {
    spans.iter().map(|(a, b)| b - a).sum()
}
