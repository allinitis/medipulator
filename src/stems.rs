//! Stems: a song split into its parts (vocals, drums, bass …) with Demucs,
//! in a folder with a page that plays them together, each part on or off
//! and louder or quieter while it plays.
//!
//! Demucs is Python (PyTorch), so Medipulator keeps it in an environment of
//! its own, made with uv the first time it's needed: in the data folder
//! (~/.local/share/medipulator/demucs on Linux). uv is the one on the PATH
//! if it works, otherwise a copy downloaded beside the environment. PyTorch
//! comes with graphics-card support when there's an NVIDIA card (a few GB),
//! for the processor otherwise (a few hundred MB).
//!
//! The folder:
//!   Song (stems)/index.html       the player
//!   Song (stems)/stems.json       what's in it
//!   Song (stems)/audio/*.mp3      the original and each part, for the page
//!   Song (stems)/wav/*.wav        each part, lossless (kept here, not sent)

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, anyhow, bail};
use serde::{Deserialize, Serialize};

use crate::recipe::Split;

/// The Demucs that's installed, and the Python it runs on.
const DEMUCS: &str = "demucs==4.1.0";
const PYTHON: &str = "3.12";

/// The page that lists every song in a place's folder, reading
/// `stems-index.json` beside it. Its generator tag says it's ours, so it's
/// only ever written over by itself.
pub const GALLERY: &str = include_str!("stems_gallery.html");
pub const GALLERY_MARK: &str = "medipulator-stems-gallery";
pub const GALLERY_INDEX: &str = "stems-index.json";

/// The page, with `/*STEMS*/null` where what's in the folder goes.
const PAGE: &str = include_str!("stems_player.html");

fn home() -> PathBuf {
    crate::platform::data_dir().join("demucs")
}

fn env_dir() -> PathBuf {
    home().join("env")
}

fn python() -> PathBuf {
    if cfg!(windows) { env_dir().join("Scripts").join("python.exe") } else { env_dir().join("bin").join("python") }
}

/// Written last when setting up, so a half-made environment is never used.
fn ready_mark() -> PathBuf {
    env_dir().join("medipulator-ready")
}

/// Whether Demucs is set up already (the first split won't download).
pub fn ready() -> bool {
    ready_mark().exists() && python().exists()
}

/// Said before the first split: how much there is to download.
pub fn setup_size() -> &'static str {
    if crate::hw::nvenc() { "about 3 GB, once" } else { "about 600 MB, once" }
}

// ------------------------------------------------------------------ setup

/// A uv that works: the downloaded copy, or one on the PATH that can read
/// its settings (an old one can't read a newer system's uv.toml).
fn find_uv() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "uv.exe" } else { "uv" };
    let mut places = vec![home().join(exe)];
    if let Some(path) = std::env::var_os("PATH") {
        places.extend(std::env::split_paths(&path).map(|d| d.join(exe)));
    }
    places.into_iter().filter(|p| p.is_file()).find(|p| {
        let mut c = Command::new(p);
        crate::platform::quiet(&mut c);
        c.args(["cache", "dir"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        c.status().is_ok_and(|s| s.success())
    })
}

/// uv's own build for this computer, from its releases.
fn uv_archive() -> Result<&'static str> {
    Ok(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "uv-x86_64-unknown-linux-gnu.tar.gz",
        ("linux", "aarch64") => "uv-aarch64-unknown-linux-gnu.tar.gz",
        ("macos", "aarch64") => "uv-aarch64-apple-darwin.tar.gz",
        ("macos", "x86_64") => "uv-x86_64-apple-darwin.tar.gz",
        ("windows", "x86_64") => "uv-x86_64-pc-windows-msvc.zip",
        ("windows", "aarch64") => "uv-aarch64-pc-windows-msvc.zip",
        (os, arch) => bail!("stems need uv, and there's no uv to download for {os} on {arch}: install it from astral.sh/uv"),
    })
}

/// Downloads uv beside the environment.
fn fetch_uv(mut progress: impl FnMut(f32)) -> Result<PathBuf> {
    let archive = uv_archive()?;
    std::fs::create_dir_all(home())?;
    let file = home().join(archive);
    let url = format!("https://github.com/astral-sh/uv/releases/latest/download/{archive}");
    crate::speech::download(&url, &file, &mut progress).context("downloading uv")?;
    let unpacked = home().join("uv-unpacked");
    std::fs::remove_dir_all(&unpacked).ok();
    std::fs::create_dir_all(&unpacked)?;
    // tar unpacks .zip too on Windows (bsdtar).
    let mut tar = Command::new(if cfg!(windows) { "tar.exe" } else { "tar" });
    crate::platform::quiet(&mut tar);
    let ok = tar.arg("-xf").arg(&file).arg("-C").arg(&unpacked).status().is_ok_and(|s| s.success());
    std::fs::remove_file(&file).ok();
    if !ok {
        bail!("couldn't unpack uv");
    }
    let exe = if cfg!(windows) { "uv.exe" } else { "uv" };
    let found = find_file(&unpacked, exe).ok_or_else(|| anyhow!("uv's download had no {exe} in it"))?;
    let target = home().join(exe);
    std::fs::rename(&found, &target)?;
    std::fs::remove_dir_all(&unpacked).ok();
    Ok(target)
}

fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(f) = find_file(&p, name) {
                return Some(f);
            }
        } else if p.file_name().is_some_and(|n| n == name) {
            return Some(p);
        }
    }
    None
}

/// uv, with Medipulator's own settings: a Python of uv's (not the
/// system's), fetched if needed, and nothing from the system's uv.toml
/// that could stop it.
fn uv(uv: &Path) -> Command {
    let mut c = Command::new(uv);
    crate::platform::quiet(&mut c);
    c.env("UV_PYTHON_DOWNLOADS", "automatic")
        .env("UV_PYTHON_PREFERENCE", "only-managed")
        .env("UV_NO_PROGRESS", "1")
        // PyTorch's indexes are big pages; a slow line needs longer than 30 s.
        .env("UV_HTTP_TIMEOUT", "120");
    c
}

/// Whether the environment was set up for the processor only, on a
/// computer with an NVIDIA card (it couldn't get the card's build).
pub fn processor_only() -> bool {
    crate::hw::nvenc() && std::fs::read_to_string(ready_mark()).is_ok_and(|s| s.contains("backend=cpu"))
}

/// Which PyTorch to set Demucs up with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// The card's if there is one, else the processor's; whatever's
    /// downloaded already first.
    Best,
    /// The graphics card's, downloaded if need be (`stems-setup card`).
    Card,
    /// The processor's.
    Processor,
}

/// Sets Demucs up if it isn't yet. `note` says what's happening (it takes a
/// while: PyTorch is big); `progress` 0..1 while uv itself downloads.
pub fn ensure(note: impl FnMut(String), progress: impl FnMut(Option<f32>)) -> Result<PathBuf> {
    if ready() {
        return Ok(python());
    }
    setup(Want::Best, note, progress)
}

/// Sets Demucs up afresh (`medipulator stems-setup`).
pub fn setup(want: Want, mut note: impl FnMut(String), mut progress: impl FnMut(Option<f32>)) -> Result<PathBuf> {
    let uv_path = match find_uv() {
        Some(p) => p,
        None => {
            note("getting uv, to set up Demucs".into());
            fetch_uv(|f| progress(Some(f)))?
        }
    };
    let env = env_dir();
    if env.exists() {
        // Left half-made by an earlier try.
        std::fs::remove_dir_all(&env).context("clearing an unfinished Demucs")?;
    }
    note(format!("setting up Demucs: Python {PYTHON}"));
    progress(None);
    run_setup(uv(&uv_path).args(["venv", "--python", PYTHON]).arg(&env))?;
    // The graphics card's build when there's a card (big), else the
    // processor's. If the card's can't be had, the processor's: first
    // from what uv already has, then downloaded (it's much smaller).
    // What's downloaded already is tried first: a slow line can take hours
    // over the card's build, and still be trickling, so never time out.
    let card = crate::hw::nvenc();
    let tries: Vec<(&str, bool)> = match want {
        Want::Best if card => vec![("auto", true), ("cpu", true), ("auto", false), ("cpu", false)],
        Want::Best | Want::Processor => vec![("cpu", true), ("cpu", false)],
        Want::Card => vec![("auto", true), ("auto", false)],
    };
    let mut last = None;
    for (backend, offline) in tries {
        note(match (backend, offline) {
            ("auto", _) => format!("setting up Demucs: PyTorch for the graphics card and the rest ({})", setup_size()),
            (_, true) => "setting up Demucs for the processor, from what's downloaded already".into(),
            _ => "setting up Demucs for the processor (about 600 MB, once)".into(),
        });
        // numpy: Demucs 4.1.0 uses it but forgets to ask for it.
        let mut install = uv(&uv_path);
        install.args(["pip", "install", "--python"]).arg(python()).args(["--torch-backend", backend, DEMUCS, "numpy"]);
        if offline {
            install.arg("--offline");
        }
        match run_setup(&mut install) {
            Ok(()) => {
                std::fs::write(ready_mark(), format!("{DEMUCS}\nbackend={backend}\n"))?;
                if card && backend == "cpu" {
                    eprintln!("medipulator: Demucs is set up for the processor; the graphics card's PyTorch couldn't be downloaded");
                }
                return Ok(python());
            }
            Err(e) if e.to_string() == crate::job::STOPPED => return Err(e),
            Err(e) => {
                eprintln!("medipulator: stems: {backend}{}: {e:#}", if offline { " (offline)" } else { "" });
                last = Some(e);
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow!("couldn't set up Demucs")))
}

/// Runs a setup step, stoppable, saying uv's last words if it fails.
fn run_setup(cmd: &mut Command) -> Result<()> {
    let out = watch(cmd, |_| {})?;
    if !out.0 {
        bail!("setting up Demucs failed: {}", last_words(&out.1));
    }
    Ok(())
}

/// Runs `cmd`, calling `line` with each line (or progress-bar update) it
/// writes on stderr, and killing it if the job is stopped. Gives whether
/// it worked, and everything it said.
fn watch(cmd: &mut Command, mut line: impl FnMut(&str)) -> Result<(bool, String)> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("couldn't run {}", cmd.get_program().to_string_lossy()))?;
    let err = child.stderr.take().unwrap();
    let out = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let tx2 = tx.clone();
    let reader = |mut r: Box<dyn std::io::Read + Send>, tx: std::sync::mpsc::Sender<String>| {
        std::thread::spawn(move || {
            let mut buf = [0u8; 2048];
            let mut acc = String::new();
            while let Ok(n) = r.read(&mut buf) {
                if n == 0 {
                    break;
                }
                acc.push_str(&String::from_utf8_lossy(&buf[..n]));
                while let Some(i) = acc.find(['\r', '\n']) {
                    let l: String = acc.drain(..=i).collect();
                    tx.send(l).ok();
                }
            }
            tx.send(acc).ok();
        })
    };
    let a = reader(Box::new(err), tx);
    let b = reader(Box::new(out), tx2);
    let mut all = String::new();
    loop {
        match rx.recv_timeout(std::time::Duration::from_millis(150)) {
            Ok(l) => {
                let l = l.trim();
                if !l.is_empty() {
                    line(l);
                    all.push_str(l);
                    all.push('\n');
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
    a.join().ok();
    b.join().ok();
    Ok((child.wait()?.success(), all))
}

/// The last thing a tool said that looks like a reason.
fn last_words(all: &str) -> String {
    all.lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.contains("%|"))
        .unwrap_or("no reason given")
        .chars()
        .take(200)
        .collect()
}

// ------------------------------------------------------------------ split

/// Splits `wav` into `split`'s parts, as WAVs in `out` (`vocals.wav` …).
/// On the graphics card when there is one, on the processor if that
/// fails (a long song can run a small card out of memory).
pub fn split(
    python: &Path,
    wav: &Path,
    split: Split,
    out: &Path,
    mut note: impl FnMut(String),
    mut progress: impl FnMut(f32),
) -> Result<()> {
    let first = run_demucs(python, wav, split, out, None, &mut note, &mut progress);
    match first {
        Err(e) if e.to_string() != crate::job::STOPPED && e.to_string().contains("card") => {
            eprintln!("medipulator: stems: {e:#}; trying the processor");
            note("splitting on the processor (the card ran out of room)".into());
            run_demucs(python, wav, split, out, Some("cpu"), &mut note, &mut progress)
        }
        r => r,
    }
}

fn run_demucs(
    python: &Path,
    wav: &Path,
    split: Split,
    out: &Path,
    device: Option<&str>,
    note: &mut impl FnMut(String),
    progress: &mut impl FnMut(f32),
) -> Result<()> {
    let work = out.join(".demucs");
    std::fs::remove_dir_all(&work).ok();
    let mut cmd = low(python);
    cmd.args(["-m", "demucs", "-n", split.model(), "--filename", "{stem}.{ext}", "-o"]).arg(&work);
    if split == Split::Vocals {
        cmd.args(["--two-stems", "vocals"]);
    }
    if let Some(d) = device {
        cmd.args(["-d", d]);
    }
    cmd.arg(wav);
    // Python's output straight through, not held back.
    cmd.env("PYTHONUNBUFFERED", "1");
    // A bag of models shows one bar each, one after another.
    let mut bars = 1.0f32;
    let mut bar = 0.0f32;
    let mut last = 0.0f32;
    let mut said_model = false;
    let (ok, all) = watch(&mut cmd, |l| {
        if let Some(n) = l.split("bag of ").nth(1).and_then(|r| r.split_whitespace().next()?.parse::<f32>().ok()) {
            bars = n.max(1.0);
        }
        // The model's weights, the first time it's used.
        if (l.contains("Downloading") || l.contains(".th")) && !said_model {
            said_model = true;
            note(format!("splitting: getting the {} model, once", split.model()));
        }
        if let Some(p) = tqdm_percent(l) {
            if p + 20.0 < last {
                bar += 1.0;
            }
            last = p;
            progress(((bar + p / 100.0) / bars).min(1.0));
        }
    })?;
    if !ok {
        std::fs::remove_dir_all(&work).ok();
        let why = last_words(&all);
        if all.contains("CUDA out of memory") || all.contains("OutOfMemoryError") || all.contains("CUDA error") {
            bail!("the graphics card ran out of room ({why})");
        }
        bail!("Demucs couldn't split it: {why}");
    }
    // Demucs puts them in a folder named after the model.
    let made = work.join(split.model());
    let wav_dir = out.join("wav");
    std::fs::create_dir_all(&wav_dir)?;
    for stem in split.stems() {
        let from = made.join(format!("{stem}.wav"));
        if !from.exists() {
            bail!("Demucs didn't make the {stem} part");
        }
        std::fs::rename(&from, wav_dir.join(format!("{stem}.wav")))?;
    }
    std::fs::remove_dir_all(&work).ok();
    Ok(())
}

/// Python at low priority, so playback stays smooth.
fn low(python: &Path) -> Command {
    #[cfg(unix)]
    {
        let mut c = Command::new("nice");
        c.args(["-n", "12"]).arg(python);
        c
    }
    #[cfg(not(unix))]
    {
        let mut c = Command::new(python);
        crate::platform::quiet(&mut c);
        c
    }
}

/// tqdm's " 45%|████ …" → 45.
fn tqdm_percent(line: &str) -> Option<f32> {
    let (before, _) = line.split_once("%|")?;
    before.rsplit(|c: char| !c.is_ascii_digit() && c != '.').next()?.parse().ok()
}

// ------------------------------------------------------------------- page

#[derive(Serialize)]
#[derive(Deserialize)]
struct Track {
    id: String,
    name: String,
    file: String,
    color: String,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    title: String,
    model: String,
    split: String,
    made: String,
    tracks: Vec<Track>,
    /// How long it is, and a small picture of its sound (0–100 each), for
    /// the gallery. Folders made before these were added go without.
    #[serde(default)]
    seconds: f64,
    #[serde(default)]
    peaks: Vec<u8>,
}

/// One song in the gallery's list, from its folder's stems.json.
pub fn gallery_entry(folder: &str, json: &str) -> Option<serde_json::Value> {
    let m: Manifest = serde_json::from_str(json).ok()?;
    let parts: Vec<_> = m
        .tracks
        .iter()
        .filter(|t| t.id != "original")
        .map(|t| serde_json::json!({ "name": t.name, "color": t.color }))
        .collect();
    Some(serde_json::json!({
        "folder": folder,
        "title": m.title,
        "split": m.split,
        "made": m.made,
        "seconds": m.seconds,
        "peaks": m.peaks,
        "parts": parts,
    }))
}

/// The gallery's list: newest first.
pub fn gallery_index(mut songs: Vec<serde_json::Value>) -> String {
    let key = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    songs.sort_by(|a, b| key(b, "made").cmp(&key(a, "made")).then(key(a, "title").cmp(&key(b, "title"))));
    serde_json::to_string_pretty(&serde_json::json!({ "songs": songs })).unwrap_or_default()
}

/// How long `whole` is, and its loudness in 160 steps (RMS, 0–100).
fn sound_picture(whole: &Path) -> (f64, Vec<u8>) {
    const RATE: usize = 4000;
    const STEPS: usize = 160;
    let out = crate::platform::tool("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-i"])
        .arg(whole)
        .args(["-vn", "-ac", "1", "-ar", &RATE.to_string(), "-f", "s16le", "-"])
        .stdin(Stdio::null())
        .output();
    let Ok(out) = out else { return (0.0, Vec::new()) };
    let samples: Vec<f32> = out.stdout.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32).collect();
    if samples.is_empty() {
        return (0.0, Vec::new());
    }
    let per = samples.len().div_ceil(STEPS);
    let rms: Vec<f32> =
        samples.chunks(per).map(|c| (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).sqrt()).collect();
    let top = rms.iter().copied().fold(1.0, f32::max);
    (samples.len() as f64 / RATE as f64, rms.iter().map(|v| (v / top * 100.0).round() as u8).collect())
}

/// What a part is called on the page, and its colour.
fn look(stem: &str) -> (&'static str, &'static str) {
    match stem {
        "original" => ("Original", "#c9c4bb"),
        "vocals" => ("Vocals", "#e8a33d"),
        "drums" => ("Drums", "#d9534f"),
        "bass" => ("Bass", "#5b8def"),
        "guitar" => ("Guitar", "#b07be0"),
        "piano" => ("Piano", "#3fb6c6"),
        "no_vocals" => ("Band", "#4fb286"),
        _ => ("Other", "#4fb286"),
    }
}

/// Makes the page's MP3s (from `whole`, the sound that was split, and
/// the parts in `out/wav`) and writes the page. `progress` 0..1.
pub fn page(out: &Path, title: &str, whole: &Path, split: Split, mut progress: impl FnMut(f32)) -> Result<()> {
    let audio = out.join("audio");
    std::fs::create_dir_all(&audio)?;
    let mut sources: Vec<(&str, PathBuf)> = vec![("original", whole.to_path_buf())];
    sources.extend(split.stems().iter().map(|s| (*s, out.join("wav").join(format!("{s}.wav")))));
    let count = sources.len() as f32;
    let mut tracks = Vec::new();
    for (i, (id, from)) in sources.iter().enumerate() {
        if crate::job::stopped() {
            bail!(crate::job::STOPPED);
        }
        let to = audio.join(format!("{id}.mp3"));
        // All at Demucs's 44.1 kHz and the same encoder, so they start on
        // the same sample.
        let status = crate::platform::tool("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y", "-i"])
            .arg(from)
            .args(["-vn", "-ar", "44100", "-c:a", "libmp3lame", "-b:a", "192k"])
            .arg(&to)
            .stdin(Stdio::null())
            .status()
            .context("couldn't run ffmpeg")?;
        if !status.success() {
            bail!("couldn't make the {id} MP3");
        }
        let (name, color) = look(id);
        tracks.push(Track { id: id.to_string(), name: name.into(), file: format!("audio/{id}.mp3"), color: color.into() });
        progress((i + 1) as f32 / count);
    }
    let (seconds, peaks) = sound_picture(whole);
    let manifest = Manifest {
        title: title.to_string(),
        model: split.model().into(),
        split: split.label().into(),
        made: today(),
        tracks,
        seconds,
        peaks,
    };
    let json = serde_json::to_string_pretty(&manifest)?;
    std::fs::write(out.join("stems.json"), &json)?;
    // In the page itself as well, so it needs no second request; "</" can't
    // end the script early.
    let html = PAGE.replace("/*STEMS*/null", &json.replace("</", "<\\/")).replace("{{TITLE}}", &html_escape(title));
    std::fs::write(out.join("index.html"), html)?;
    Ok(())
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Today as 2026-12-17 (UTC), without a date library.
fn today() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let days = (secs / 86_400) as i64;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

/// The folder's name on a server: "Sequence 01 (stems)" → "sequence-01".
/// The same song split the same way again ("… (stems) 2") goes to the same
/// place, so sending it again updates it; other splits get their own
/// ("sequence-01-6-parts").
pub fn web_name(folder: &Path) -> String {
    let split = std::fs::read_to_string(folder.join("stems.json"))
        .ok()
        .and_then(|j| serde_json::from_str::<Manifest>(&j).ok())
        .and_then(|m| Split::ALL.into_iter().find(|s| s.label() == m.split));
    slug_for(folder, split)
}

fn slug_for(folder: &Path, split: Option<Split>) -> String {
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut name = name.split(" (stems").next().unwrap_or_default().to_string();
    if let Some(split) = split.filter(|s| *s != Split::Four) {
        name.push(' ');
        name.push_str(split.label());
    }
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "stems".into() } else { out }
}

/// Whether `dir` is a stems folder this module made.
pub fn is_stems(dir: &Path) -> bool {
    dir.is_dir() && dir.join("stems.json").is_file() && dir.join("index.html").is_file()
}

/// The files of a stems folder that go to a server, as (path inside it,
/// file): the page, its list, and the MP3s; not the WAVs.
pub fn web_files(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut v = Vec::new();
    let audio = dir.join("audio");
    let mut mp3s: Vec<PathBuf> = std::fs::read_dir(&audio)
        .with_context(|| format!("no audio folder in {}", dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "mp3"))
        .collect();
    mp3s.sort();
    for p in mp3s {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        v.push((format!("audio/{name}"), p));
    }
    // The page last: it's only there once everything it plays is.
    v.push(("stems.json".into(), dir.join("stems.json")));
    v.push(("index.html".into(), dir.join("index.html")));
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percents() {
        assert_eq!(tqdm_percent(" 45%|█████     | 31.5/70.2 [00:10<00:12]"), Some(45.0));
        assert_eq!(tqdm_percent("100%|██████████| 70.2/70.2"), Some(100.0));
        assert_eq!(tqdm_percent("Separating track x.wav"), None);
    }

    #[test]
    fn web_names() {
        assert_eq!(web_name(Path::new("/a/Sequence 01 (stems)")), "sequence-01");
        assert_eq!(web_name(Path::new("/a/Ça va! (stems) 2")), "a-va");
        assert_eq!(web_name(Path::new("/a/(stems)")), "stems");
        assert_eq!(slug_for(Path::new("/a/My_Song__ (stems) 3"), Some(Split::Four)), "my-song");
        assert_eq!(slug_for(Path::new("/a/My Song (stems)"), Some(Split::Six)), "my-song-6-parts");
        assert_eq!(slug_for(Path::new("/a/My Song (stems)"), Some(Split::Vocals)), "my-song-voice-band");
    }

    #[test]
    fn gallery_list() {
        let old = r##"{"title":"Old","model":"htdemucs","split":"4 parts","made":"2026-12-16",
            "tracks":[{"id":"original","name":"Original","file":"audio/original.mp3","color":"#ccc"},
                      {"id":"vocals","name":"Vocals","file":"audio/vocals.mp3","color":"#e8a33d"}]}"##;
        let e = gallery_entry("old", old).unwrap();
        assert_eq!(e["parts"].as_array().unwrap().len(), 1, "the original isn't a part");
        assert_eq!(e["seconds"], 0.0);
        let new = old.replace("Old", "New").replace("2026-12-16", "2026-12-17");
        let list = gallery_index(vec![e, gallery_entry("new", &new).unwrap()]);
        let v: serde_json::Value = serde_json::from_str(&list).unwrap();
        assert_eq!(v["songs"][0]["folder"], "new", "newest first");
        assert!(gallery_entry("x", "not json").is_none());
        assert!(GALLERY.contains(GALLERY_MARK));
    }

    #[test]
    fn a_date() {
        let d = today();
        assert_eq!(d.len(), 10);
        assert!(d.starts_with("20"));
    }
}
