//! Running ffmpeg on one file, on its own thread, with progress.

use std::io::{BufRead as _, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use anyhow::{Context as _, Result, bail};

use crate::media::{self, Media};
use crate::recipe::{self, Action, Extra, Output, Prepared, Recipe, Timeline};
use crate::speech;
use crate::verbs::Trim;

/// What to do to a file.
#[derive(Clone, Debug)]
pub enum Job {
    /// Make something of it.
    Make(Recipe),
    /// Send it somewhere (made into something first, if asked).
    Send(Sending),
    /// Stitch these together, in this order, each with its own cut.
    Join(Vec<(PathBuf, Trim)>),
}

impl Job {
    pub fn label(&self) -> String {
        match self {
            Job::Make(r) => r.label(),
            Job::Send(s) => match &s.first {
                Some(r) => format!("{} → {}", r.label(), s.dest.name),
                None => format!("to {}", s.dest.name),
            },
            Job::Join(_) => "Join".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Sending {
    pub dest: crate::dest::Destination,
    pub details: crate::dest::Details,
    /// Make it into this first, and send that.
    pub first: Option<Recipe>,
}

#[derive(Debug)]
pub enum Update {
    /// 0..1, or None when there's no telling (uploads).
    Progress(Option<f32>),
    /// Where the sent file can be seen.
    Link(String),
    /// What it's doing, when that's more than its label says (setting up
    /// Demucs the first time).
    Note(String),
    Done(Result<PathBuf, String>),
}

pub fn spawn(input: PathBuf, job: Job) -> async_channel::Receiver<Update> {
    spawn_named(input, job, None).0
}

/// A job that can be stopped (set the flag) and given its result's name
/// (without the extension).
pub fn spawn_named(
    input: PathBuf,
    job: Job,
    name: Option<String>,
) -> (async_channel::Receiver<Update>, Arc<AtomicBool>) {
    let (tx, rx) = async_channel::unbounded();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::spawn(move || {
        STOP.with(|s| *s.borrow_mut() = Some(flag));
        let result = match &job {
            Job::Make(recipe) => make(&input, recipe, name.as_deref(), &tx),
            Job::Send(sending) => send(&input, sending, &tx),
            Job::Join(parts) => join(parts, &tx),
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

// ---------------------------------------------------------------- analysis

/// A file and its cut, as the analyses remember them.
type Key = (PathBuf, u64, u64, u64);

fn key(m: &Media, trim: &Trim) -> Key {
    (m.path.clone(), m.size, trim.start.to_bits(), trim.end.map_or(u64::MAX, f64::to_bits))
}

type Spans = Arc<Vec<(f64, f64)>>;
type Words = Arc<Vec<speech::Word>>;

/// What's been worked out about each file and cut: the pauses, and the
/// words. Shared by size guesses and the real thing, so the speech model
/// runs once.
static SPANS: LazyLock<Mutex<HashMap<Key, Spans>>> = LazyLock::new(Default::default);
static WORDS: LazyLock<Mutex<HashMap<Key, Words>>> = LazyLock::new(Default::default);

/// The kept stretches (pauses out), if they've been worked out already.
pub fn known_spans(m: &Media, trim: &Trim) -> Option<Spans> {
    SPANS.lock().unwrap().get(&key(m, trim)).cloned()
}

/// Works out what's needed and not yet known: the pauses and/or the words
/// (fetching the speech model the first time). Progress 0..1.
fn analyse(
    m: &Media,
    trim: &Trim,
    want_spans: bool,
    want_words: bool,
    mut progress: impl FnMut(f32),
) -> Result<(Option<Spans>, Option<Words>)> {
    let k = key(m, trim);
    let mut spans = want_spans.then(|| SPANS.lock().unwrap().get(&k).cloned()).flatten();
    let mut words = want_words.then(|| WORDS.lock().unwrap().get(&k).cloned()).flatten();
    let need_spans = want_spans && spans.is_none();
    let need_words = want_words && words.is_none();
    if !need_spans && !need_words {
        progress(1.0);
        return Ok((spans, words));
    }
    let audio = speech::decode(m, trim)?;
    if stopped() {
        bail!(STOPPED);
    }
    let decoded = if need_words { 0.06 } else { 1.0 };
    progress(decoded);
    if need_spans {
        let s = Arc::new(speech::keep_spans(&audio, 0.6, 0.15));
        if s.is_empty() {
            bail!("it's all quiet: nothing would be left");
        }
        SPANS.lock().unwrap().insert(k.clone(), s.clone());
        spans = Some(s);
    }
    if need_words {
        // The first time, the model comes down first (most of the wait).
        let fetch = speech::model_dir().is_none();
        let start = if fetch { 0.5 } else { decoded };
        speech::ensure_model(|f| progress(decoded + (start - decoded) * f))?;
        let w = speech::words(&audio, |f| progress(start + (1.0 - start) * f))?;
        if w.is_empty() {
            bail!("no speech heard");
        }
        let w = Arc::new(w);
        WORDS.lock().unwrap().insert(k, w.clone());
        words = Some(w);
    }
    progress(1.0);
    Ok((spans, words))
}

/// The timeline and the captions file for this file under `recipe`,
/// optionally only for a window of it (`from`, `len`: seconds of trimmed
/// source). The caller removes `subs`.
fn prepare(
    spans: Option<&Spans>,
    words: Option<&Words>,
    captions: bool,
    window: Option<(f64, f64)>,
    speed: f64,
) -> Result<(Prepared, Option<Vec<speech::Word>>)> {
    let full = Timeline { spans: spans.map(|s| s.to_vec()), speed };
    let (timeline, shift) = match window {
        Some((from, len)) => (full.window(from, len), from),
        None => (full, 0.0),
    };
    let words = words.map(|w| {
        let shifted: Vec<speech::Word> = w
            .iter()
            .map(|w| speech::Word { text: w.text.clone(), start: w.start - shift, end: w.end - shift })
            .collect();
        recipe::retime(&shifted, &timeline)
    });
    let subs = match (&words, captions) {
        (Some(w), true) => {
            // A plain name: the subtitles filter's path syntax is fussy.
            let path = temp_path("captions", "srt");
            std::fs::write(&path, speech::srt(&speech::cues(w)))?;
            Some(path)
        }
        _ => None,
    };
    Ok((Prepared { timeline, subs, ..Default::default() }, words))
}

/// How fast the result plays.
fn speed_of(recipe: &Recipe, actions: &std::collections::BTreeSet<Action>) -> f64 {
    if actions.contains(&Action::Speed) { recipe.picture.speed.factor() } else { 1.0 }
}

/// Brighten's adjustments, per file and cut.
static LOOKS: LazyLock<Mutex<HashMap<Key, recipe::Look>>> = LazyLock::new(Default::default);

/// Brighten's adjustment for `m` within `trim`, if it's been worked out.
pub fn known_look(m: &Media, trim: &Trim) -> Option<recipe::Look> {
    LOOKS.lock().unwrap().get(&key(m, trim)).copied()
}

/// Brighten's adjustment for `m` within `trim`: from the light of its key
/// frames (signalstats: each frame's average, and its darkest and brightest
/// tenth), or two frames a second if it has too few.
pub fn look(m: &Media, trim: &Trim) -> Result<recipe::Look> {
    if let Some(l) = LOOKS.lock().unwrap().get(&key(m, trim)) {
        return Ok(*l);
    }
    let measure = |keys: bool| -> Result<Vec<[f32; 3]>> {
        let mut cmd = crate::platform::tool("ffmpeg");
        cmd.args(["-hide_banner", "-nostdin", "-loglevel", "error"]);
        if keys {
            cmd.args(["-skip_frame", "nokey"]);
        }
        let vf = format!(
            "{}scale=320:-2,format=yuv420p,signalstats,metadata=print:file=-",
            if keys { "" } else { "fps=2," }
        );
        let out = cmd
            .args(trim.input_args(m))
            .arg("-i")
            .arg(&m.path)
            .args(["-an", "-vf", &vf, "-f", "null", crate::platform::NULL])
            .stdin(Stdio::null())
            .output()
            .context("running ffmpeg")?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mut frames = Vec::new();
        let mut cur = [f32::NAN; 3];
        for line in text.lines() {
            let Some((k, v)) = line.trim().split_once('=') else { continue };
            let Ok(v) = v.parse::<f32>() else { continue };
            // Video range (16..235) to 0..1.
            let v = ((v - 16.0) / 219.0).clamp(0.0, 1.0);
            match k {
                "lavfi.signalstats.YAVG" => cur[0] = v,
                "lavfi.signalstats.YLOW" => cur[1] = v,
                "lavfi.signalstats.YHIGH" => cur[2] = v,
                _ => continue,
            }
            if cur.iter().all(|x| x.is_finite()) {
                frames.push(cur);
                cur = [f32::NAN; 3];
            }
        }
        Ok(frames)
    };
    let mut frames = measure(true)?;
    if frames.len() < 4 {
        frames = measure(false)?;
    }
    if frames.is_empty() {
        bail!("couldn't see the picture's light");
    }
    let mean = |i: usize| frames.iter().map(|f| f[i]).sum::<f32>() / frames.len() as f32;
    let l = recipe::Look::from_light(mean(0), mean(2) - mean(1));
    LOOKS.lock().unwrap().insert(key(m, trim), l);
    Ok(l)
}

// ------------------------------------------------------------------- sound

/// What the sound itself says about a file: which side has the sound, and
/// which mains its hum is at. Read once per file (the whole sound).
static FOUND: LazyLock<Mutex<HashMap<(PathBuf, u64), crate::wave::Found>>> = LazyLock::new(Default::default);

fn found(m: &Media) -> crate::wave::Found {
    let k = (m.path.clone(), m.size);
    if let Some(f) = FOUND.lock().unwrap().get(&k) {
        return *f;
    }
    let env = crate::wave::Envelope::start(m.path.clone(), m.duration);
    while !env.done.load(Ordering::Relaxed) {
        if stopped() {
            env.stop();
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    let f = *env.found.lock().unwrap();
    FOUND.lock().unwrap().insert(k, f);
    f
}

/// Level voices' plans, per file and cut.
static PLANS: LazyLock<Mutex<HashMap<Key, Arc<crate::level::Plan>>>> = LazyLock::new(Default::default);

/// Level voices' plan for `m` within `trim`, if it's been worked out.
pub fn known_plan(m: &Media, trim: &Trim) -> Option<Arc<crate::level::Plan>> {
    PLANS.lock().unwrap().get(&key(m, trim)).cloned()
}

/// Works out how to level the voices of `m` within `trim` (fetching the
/// speakers model first, if `fetch` and it isn't here; without it, None).
pub fn level_plan(m: &Media, trim: &Trim, fetch: bool, mut progress: impl FnMut(f32)) -> Result<Option<Arc<crate::level::Plan>>> {
    if let Some(p) = known_plan(m, trim) {
        progress(1.0);
        return Ok(Some(p));
    }
    // A download takes the first half of the bar; listening the rest.
    let (model, from) = match crate::level::model() {
        Some(p) => (p, 0.0),
        None if fetch => (crate::level::ensure_model(|f| progress(0.5 * f))?, 0.5),
        None => return Ok(None),
    };
    let audio = speech::decode(m, trim)?;
    progress(from + 0.1 * (1.0 - from));
    let segments = crate::level::diarize(&model, &audio)?;
    let plan = Arc::new(crate::level::plan(&audio, &segments));
    progress(1.0);
    PLANS.lock().unwrap().insert(key(m, trim), plan.clone());
    Ok(Some(plan))
}

/// Level voices' filters for the result (`tl`: past any cuts), the
/// commands written to a file that's then `script`; and whether the lift is
/// big enough to want Clean up.
fn level_filters(plan: Option<&crate::level::Plan>, tl: &Timeline) -> Result<(Vec<String>, Option<PathBuf>, bool)> {
    match plan.filter(|p| p.useful()) {
        Some(p) => {
            let path = temp_path("level", "txt");
            std::fs::write(&path, p.commands(tl))?;
            Ok((crate::level::filters(&path), Some(path), p.max_boost > crate::level::CLEAN_ABOVE))
        }
        None => Ok((vec![crate::level::fallback()], None, false)),
    }
}

/// The sound's chain for `recipe` on `m`, before Normalise.
fn sound_chain(m: &Media, recipe: &Recipe, active: &std::collections::BTreeSet<Action>, level: Vec<String>) -> Vec<String> {
    let needs = (active.contains(&Action::BothEars) && recipe.sound.ear.is_none())
        || (active.contains(&Action::RemoveHum) && recipe.sound.mains.is_none());
    let f = if needs { found(m) } else { Default::default() };
    // Both ears on a balanced file (asked for anyway): the louder side.
    let ear = f.one_sided().unwrap_or(if f.channel_power[1] > f.channel_power[0] { 1 } else { 0 });
    recipe.sound_chain(active, ear, f.mains(), level)
}

/// Normalise's first pass: how loud the edited sound is, measured by
/// loudnorm itself (so the second pass lands on the target).
fn measure_loudness(
    m: &Media,
    trim: &Trim,
    timeline: &Timeline,
    chain: &[String],
    target: f32,
    progress: impl FnMut(f32),
) -> Result<crate::sound::Measured> {
    let mut chain = chain.to_vec();
    chain.push(crate::sound::measure_filter(target));
    let (graph, args) = recipe::sound_only(timeline, chain);
    let script = graph.map(|g| {
        let path = temp_path("graph", "txt");
        std::fs::write(&path, g).map(|_| path)
    });
    let script = script.transpose()?;
    let mut cmd = crate::platform::tool("ffmpeg");
    cmd.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "info", "-nostats", "-progress", "pipe:1"])
        .args(trim.input_args(m))
        .arg("-i")
        .arg(&m.path);
    if let Some(p) = &script {
        cmd.arg("-/filter_complex").arg(p);
    }
    cmd.args(&args).args(["-f", "null", crate::platform::NULL]);
    let r = run_reading(cmd, timeline.length(trim.length(m)), progress);
    if let Some(p) = script {
        std::fs::remove_file(p).ok();
    }
    crate::sound::parse_measured(&r?).ok_or_else(|| anyhow::anyhow!("couldn't measure how loud it is"))
}

// ------------------------------------------------------------------ making

fn make(input: &Path, recipe: &Recipe, name: Option<&str>, tx: &async_channel::Sender<Update>) -> Result<PathBuf> {
    let m = media::probe(input)?;
    if !recipe.fits(&m) {
        bail!("{} can't be used on {}", recipe.label(), m.name());
    }
    // Asked for but impossible here: said, never silently dropped.
    for (what, why) in recipe.left_out(&m) {
        eprintln!("medipulator: {}: {what} left out ({why})", m.name());
    }
    let mut actions = recipe.active(&m);
    let extras = recipe.active_extras(&m);
    let output = recipe.output_for(&m);
    let trim = recipe.trim;
    let want_spans = actions.contains(&Action::Tighten);
    let captions = actions.contains(&Action::Captions);
    let want_words = captions || extras.iter().any(|e| e.listens());
    let progress = |f: f32| {
        tx.send_blocking(Update::Progress(Some(f.clamp(0.0, 1.0)))).ok();
    };
    progress(0.0);

    // Shares of the bar: listening, then the main encode, then side files.
    let listen = if want_words {
        if speech::model_dir().is_none() { 0.5 } else { 0.3 }
    } else if want_spans {
        0.05
    } else {
        0.0
    };
    let side_sound = extras.contains(&Extra::Mp3);
    let main_end = if output.is_none() { listen } else if side_sound { 0.9 } else { 1.0 };
    let (spans, words) = analyse(&m, &trim, want_spans, want_words, |f| progress(listen * f))?;
    let (mut prep, words) = prepare(spans.as_ref(), words.as_ref(), captions, None, speed_of(recipe, &actions))?;
    let secs = prep.timeline.length(trim.length(&m));
    // Level voices: who speaks when (the speakers model, fetched the first
    // time), then a gain for each. A big lift lifts the room too, so it
    // brings Clean up along; and it's always normalised.
    let mut level_script = None;
    // Repaired peaks can go past full scale: Normalise brings them back.
    if actions.contains(&Action::Declip) {
        actions.insert(Action::Normalise);
    }
    let mut level = Vec::new();
    let listen = if actions.contains(&Action::LevelVoices) {
        let share = if crate::level::model().is_some() { 0.2 } else { 0.45 };
        let end = listen + (main_end - listen) * share;
        let plan = level_plan(&m, &trim, true, |f| progress(listen + (end - listen) * f))?;
        let (filters, script, clean) = level_filters(plan.as_deref(), &prep.timeline)?;
        if let Some(p) = plan.as_deref() {
            eprintln!(
                "medipulator: {}: {} voices, levels {:?} dB, lifted by up to {:.1} dB{}",
                m.name(),
                p.levels.len(),
                p.levels.iter().map(|l| (l * 10.0).round() / 10.0).collect::<Vec<_>>(),
                p.max_boost,
                if clean && !actions.contains(&Action::CleanUp) { "; cleaned up as well" } else { "" }
            );
        }
        if clean {
            actions.insert(Action::CleanUp);
        }
        actions.insert(Action::Normalise);
        level = filters;
        level_script = script;
        end
    } else {
        listen
    };
    // The sound: its chain, then Normalise (measured first: a share of the
    // bar between listening and making).
    prep.sound = sound_chain(&m, recipe, &actions, level);
    let listen = if actions.contains(&Action::Normalise) && output.is_some_and(|o| o != Output::Webp) {
        let measure_end = listen + (main_end - listen) * 0.25;
        let target = crate::sound::target_lufs(output);
        let measured =
            measure_loudness(&m, &trim, &prep.timeline, &prep.sound, target, |f| progress(listen + (measure_end - listen) * f))?;
        prep.sound.extend(crate::sound::normalise_filters(target, Some(measured)));
        measure_end
    } else {
        listen
    };
    // The picture: Brighten looks at the light first (quick: key frames
    // only); Stabilise looks at the shake in a pass of its own when making.
    let video_out = output.is_some_and(|o| o.is_video());
    let look = if video_out && actions.contains(&Action::Brighten) {
        let l = look(&m, &trim)?;
        eprintln!("medipulator: {}: brightened by {}", m.name(), l.filter());
        Some(l)
    } else {
        None
    };
    let steady = (video_out && actions.contains(&Action::Stabilise)).then(|| temp_path("steady", "trf"));
    if actions.contains(&Action::Fade) {
        prep.fade = Some(secs);
    }
    recipe.picture_into(&mut prep, &actions, &m, steady.as_deref(), look);

    let result = (|| -> Result<Option<PathBuf>> {
        let mut main = None;
        if let Some(Output::Stems(split)) = output {
            let path = recipe.output_path(&m, name).expect("an output");
            stems(&m, split, &trim, &prep, secs, &path, tx, |f| progress(listen + (main_end - listen) * f))?;
            main = Some(path);
        } else if let Some(out) = output {
            let path = recipe.output_path(&m, name).expect("an output");
            // Written under a temporary name, so a half-made file never looks finished.
            let part = part_path(&path);
            let r = encode(&m, out, &trim, &prep, secs, &part, |f| progress(listen + (main_end - listen) * f));
            if let Err(e) = r {
                std::fs::remove_file(&part).ok();
                return Err(e);
            }
            std::fs::rename(&part, &path).context("moving the result into place")?;
            main = Some(path);
        }
        let mut first_side = None;
        for extra in &extras {
            let path = recipe.extra_path(*extra, &m, main.as_deref());
            match extra {
                Extra::Srt => std::fs::write(&path, speech::srt(&speech::cues(words.as_deref().unwrap_or(&[]))))?,
                Extra::Txt => std::fs::write(&path, speech::transcript(words.as_deref().unwrap_or(&[])))?,
                Extra::Mp3 => {
                    let part = part_path(&path);
                    let sound = Prepared {
                        timeline: prep.timeline.clone(),
                        sound: prep.sound.clone(),
                        fade: prep.fade,
                        ..Default::default()
                    };
                    let out = Output::Sound(recipe::SoundFormat::Mp3);
                    let r = encode(&m, out, &trim, &sound, secs, &part, |f| progress(main_end + (1.0 - main_end) * f));
                    if let Err(e) = r {
                        std::fs::remove_file(&part).ok();
                        return Err(e);
                    }
                    std::fs::rename(&part, &path)?;
                }
            }
            first_side.get_or_insert(path);
        }
        Ok(main.or(first_side))
    })();
    if let Some(s) = &prep.subs {
        std::fs::remove_file(s).ok();
    }
    if let Some(s) = level_script {
        std::fs::remove_file(s).ok();
    }
    if let Some(s) = steady {
        std::fs::remove_file(s).ok();
    }
    result?.ok_or_else(|| anyhow::anyhow!("nothing to make"))
}

/// Makes `output` into `out`: all its passes, on the best route that works.
fn encode(
    m: &Media,
    output: Output,
    trim: &Trim,
    prep: &Prepared,
    secs: f64,
    out: &Path,
    mut progress: impl FnMut(f32),
) -> Result<()> {
    let passlog = temp_path("pass", "log").with_extension("");
    let mut result = Ok(());
    for route in routes_for(m, output, prep) {
        let passes = recipe::passes(output, m, prep, secs, &passlog, route);
        let count = passes.len();
        let mut input = route.input_args();
        input.extend(trim.input_args(m));
        for (i, pass) in passes.iter().enumerate() {
            let target: &Path = if i + 1 == count { out } else { Path::new(crate::platform::NULL) };
            result = run_pass(m, &input, pass, target, secs, |f| progress((i as f32 + f) / count as f32));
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

/// One pass: its graph (if any) goes in a file, which `-/filter_complex`
/// reads (a talk can have hundreds of pauses).
fn run_pass(m: &Media, input: &[String], pass: &recipe::Pass, out: &Path, secs: f64, progress: impl FnMut(f32)) -> Result<()> {
    let mut args = Vec::new();
    let script = pass.graph.as_ref().map(|g| {
        let path = temp_path("graph", "txt");
        std::fs::write(&path, g).map(|_| path)
    });
    let script = script.transpose()?;
    if let Some(p) = &script {
        args.extend(["-/filter_complex".to_string(), p.to_string_lossy().into_owned()]);
    }
    args.extend(pass.args.iter().cloned());
    let mut input = input.to_vec();
    input.extend(pass.input.iter().cloned());
    let r = ffmpeg(&m.path, &input, &args, out, secs, progress);
    if let Some(p) = script {
        std::fs::remove_file(p).ok();
    }
    r
}

/// The ways to try making `output` from `m`, best first. Anything cut or
/// drawn on is filtered by the processor (the card's frames can't be).
fn routes_for(m: &Media, output: Output, prep: &Prepared) -> Vec<crate::hw::Route> {
    use crate::hw::Route;
    if !output.uses_card(m, prep.plain()) {
        return vec![Route::Software];
    }
    let mut routes = crate::hw::routes(m);
    if !prep.plain() {
        routes.retain(|r| *r != Route::Card);
    }
    routes
}

/// Sends `input` (or what `first` makes of it) to its destination.
fn send(input: &Path, s: &Sending, tx: &async_channel::Sender<Update>) -> Result<PathBuf> {
    let (file, share) = match &s.first {
        Some(recipe) => {
            // Its own progress fills the first part, the upload the rest.
            let (inner, rx) = async_channel::unbounded();
            let made = std::thread::scope(|scope| {
                let forward = scope.spawn(|| {
                    while let Ok(u) = rx.recv_blocking() {
                        match u {
                            Update::Progress(p) => tx.send_blocking(Update::Progress(p.map(|p| 0.6 * p))).ok(),
                            Update::Note(n) => tx.send_blocking(Update::Note(n)).ok(),
                            _ => None,
                        };
                    }
                });
                let made = make(input, recipe, None, &inner);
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

fn temp_path(what: &str, ext: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("medipulator-{what}-{}-{n}.{ext}", std::process::id()))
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
        vec![crate::verbs::nvenc(20, crate::hw::Route::CardEncode), crate::verbs::h264(20)]
    } else {
        vec![crate::verbs::h264(20)]
    };
    let total: f64 = media.iter().map(|(m, t)| t.length(m)).sum();
    let mut result = Ok(());
    for encoder in encoders {
        let mut cmd = Command::new(base.get_program());
        crate::platform::quiet(&mut cmd);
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

/// Stems: the edited sound as a WAV, split by Demucs (set up first, the
/// first time), then the page's MP3s and the page, in a folder at `path`.
/// Made under a hidden name and moved into place when complete.
#[allow(clippy::too_many_arguments)]
fn stems(
    m: &Media,
    split: recipe::Split,
    trim: &Trim,
    prep: &Prepared,
    secs: f64,
    path: &Path,
    tx: &async_channel::Sender<Update>,
    mut progress: impl FnMut(f32),
) -> Result<()> {
    let note = |s: String| {
        tx.send_blocking(Update::Note(s)).ok();
    };
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let part = path.with_file_name(format!(".{name}.part"));
    std::fs::remove_dir_all(&part).ok();
    std::fs::create_dir_all(&part)?;
    let result = (|| -> Result<()> {
        // Shares of the bar: the sound 5%, the split 85%, the MP3s 10%.
        let whole = part.join("whole.wav");
        let sound = Prepared { timeline: prep.timeline.clone(), sound: prep.sound.clone(), fade: prep.fade, ..Default::default() };
        encode(m, Output::Sound(recipe::SoundFormat::Wav), trim, &sound, secs, &whole, |f| progress(0.05 * f))?;
        if stopped() {
            bail!(STOPPED);
        }
        let python = crate::stems::ensure(note, |p| {
            tx.send_blocking(Update::Progress(p.map(|f| 0.05 * f))).ok();
        })?;
        let on = if crate::stems::processor_only() { " (on the processor: the card's version couldn't be downloaded)" } else { "" };
        note(format!("splitting · {}{on}", split.label()));
        crate::stems::split(&python, &whole, split, &part, note, |f| progress(0.05 + 0.85 * f))?;
        note("making the page".into());
        let title = m.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        crate::stems::page(&part, &title, &whole, split, |f| progress(0.9 + 0.1 * f))?;
        std::fs::remove_file(&whole).ok();
        Ok(())
    })();
    if let Err(e) = result {
        std::fs::remove_dir_all(&part).ok();
        return Err(e);
    }
    std::fs::rename(&part, path).context("moving the stems into place")?;
    Ok(())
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
fn run_with_progress(cmd: Command, length: f64, progress: impl FnMut(f32)) -> Result<()> {
    run_reading(cmd, length, progress).map(|_| ())
}

/// The same, giving back what ffmpeg said on stderr.
fn run_reading(mut cmd: Command, length: f64, mut progress: impl FnMut(f32)) -> Result<String> {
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
    Ok(errors)
}

pub fn nautilus_scripts_dir() -> PathBuf {
    let data = crate::platform::xdg_data();
    data.join("nautilus/scripts")
}

/// A few seconds made exactly as the recipe would make them: for guessing
/// the result's size and for comparing quality. Removed when dropped.
pub struct Sample {
    pub path: PathBuf,
    /// Seconds into the original where its stretch of source starts.
    pub at: f64,
    /// How long the sample itself is.
    pub secs: f64,
    pub bytes: u64,
    /// How the sample's time maps onto its stretch of source.
    window: Timeline,
    /// How long the whole result will be.
    full: f64,
}

impl Drop for Sample {
    fn drop(&mut self) {
        std::fs::remove_file(&self.path).ok();
    }
}

impl Sample {
    /// The whole result's size, guessed from this slice.
    pub fn estimate(&self) -> u64 {
        (self.bytes as f64 / self.secs.max(0.1) * self.full) as u64
    }

    /// A moment in the sample → the same moment in the original.
    pub fn source_time(&self, t: f64) -> f64 {
        self.at + self.window.unmap(t)
    }
}

pub const SAMPLE_SECS: f64 = 3.0;

/// A size guess for a recipe, and the sample it came from (if it took one).
pub struct Weighed {
    pub bytes: u64,
    pub sample: Option<Sample>,
}

/// Guesses the size of what `recipe` makes of `m`, running the whole recipe
/// (its analyses too) on a slice from the middle of the result. The speech
/// model isn't fetched for a guess: without it, captions are left out of the
/// sample (they cost few bytes).
pub fn weigh(m: &Media, recipe: &Recipe) -> Result<Weighed> {
    let output = recipe.output_for(m).ok_or_else(|| anyhow::anyhow!("nothing to weigh"))?;
    let trim = recipe.trim;
    let actions = recipe.active(m);
    let want_spans = actions.contains(&Action::Tighten);
    let captions = actions.contains(&Action::Captions) && speech::model_dir().is_some();
    let (spans, words) = analyse(m, &trim, want_spans, captions, |_| {})?;
    let source = trim.length(m);
    let speed = speed_of(recipe, &actions);
    let (mut whole, _) = prepare(spans.as_ref(), None, false, None, speed)?;
    // Picture actions mean a sample (they change what it costs).
    recipe.picture_into(&mut whole, &actions, m, None, None);
    if actions.contains(&Action::Fade) {
        whole.fade = Some(0.0);
    }
    let full = whole.timeline.length(source);
    if !output.samples(whole.plain() && !captions, m) {
        let bytes = output.quick_estimate(m, full, whole.plain()).unwrap_or(0);
        return Ok(Weighed { bytes, sample: None });
    }
    // A stretch of source that makes about SAMPLE_SECS of result, around
    // the result's middle.
    let kept = (full / source.max(0.001)).clamp(0.05, 1.0);
    let len = (SAMPLE_SECS / kept).min(source);
    let middle = whole.timeline.unmap(full / 2.0);
    let from = (middle - len / 2.0).clamp(0.0, (source - len).max(0.0));
    let (mut prep, _) = prepare(spans.as_ref(), words.as_ref(), captions, Some((from, len)), speed)?;
    // (Level voices costs a whole listen and hardly changes the size: the
    // sample leaves it out, but is normalised as it would be.)
    prep.sound = sound_chain(m, recipe, &actions, Vec::new());
    if actions.contains(&Action::Normalise) || actions.contains(&Action::LevelVoices) || actions.contains(&Action::Declip) {
        prep.sound.extend(crate::sound::normalise_filters(crate::sound::target_lufs(Some(output)), None));
    }
    // The picture as it would be, Stabilise's look included (it counts as
    // part of the sample's cost); no fades in a slice from the middle.
    let look = if actions.contains(&Action::Brighten) && output.is_video() { look(m, &trim).ok() } else { None };
    let steady = (actions.contains(&Action::Stabilise) && output.is_video()).then(|| temp_path("steady", "trf"));
    recipe.picture_into(&mut prep, &actions, m, steady.as_deref(), look);
    let secs = prep.timeline.length(len);
    let path = temp_path("sample", output.extension());
    let window = Trim { start: trim.start + from, end: Some(trim.start + from + len) };
    let r = encode(m, output, &window, &prep, full, &path, |_| {});
    if let Some(s) = &prep.subs {
        std::fs::remove_file(s).ok();
    }
    if let Some(s) = steady {
        std::fs::remove_file(s).ok();
    }
    if let Err(e) = r {
        std::fs::remove_file(&path).ok();
        return Err(e);
    }
    let bytes = std::fs::metadata(&path).map(|md| md.len()).unwrap_or(0);
    let sample = Sample { path, at: window.start, secs, bytes, window: prep.timeline, full };
    Ok(Weighed { bytes: sample.estimate(), sample: Some(sample) })
}
