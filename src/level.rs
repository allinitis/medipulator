//! Level voices: everyone as loud as each other. The case it's for: an
//! interview filmed on a camera with no microphone of its own, where the
//! person asking is ~20 dB louder than the person answering.
//!
//! Who speaks when comes from NVIDIA's Sortformer diarization model (the one
//! Dictate uses, ~400 MB). Each speaker's loudness is measured over their own
//! turns; a gain curve then brings every speaker up to the loudest, with
//! soft ramps at the turns, the lower gain where voices overlap (so a close
//! voice never blasts), and at most +24 dB. Pauses take the lower gain of
//! the turns either side, so the room isn't pumped up between words.
//! Without the model, or with one voice, ffmpeg's `speechnorm` does a plainer
//! job of it.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow};

use crate::recipe::Timeline;

/// The gain curve's step: 10 ms.
pub const STEP: f64 = 0.01;
/// The most a voice is lifted (dB).
pub const MAX_BOOST: f32 = 24.0;
/// Above this lift, Clean up is turned on too (a big lift lifts the room).
pub const CLEAN_ABOVE: f32 = 12.0;
/// How long a change of gain takes (s).
const RAMP: f64 = 0.08;
/// A speaker heard for less than this isn't measured (a cough, a mistake).
const MIN_SPEECH: f64 = 1.5;

const MODEL: &str = "nemotron-diar/nemotron3_diar_v3.onnx";
const MODEL_URL: &str =
    "https://huggingface.co/altunenes/parakeet-rs/resolve/main/nemotron-3-diarization/nemotron3_diar_v3.onnx";
pub const MODEL_SIZE: &str = "400 MB";

/// Where the speakers model is, if it's anywhere (Medipulator's models, or
/// Dictate's).
pub fn model() -> Option<PathBuf> {
    let mut places = Vec::new();
    if let Some(d) = std::env::var_os("MEDIPULATOR_MODELS") {
        places.push(PathBuf::from(d));
    }
    places.push(crate::speech::models_dir());
    places.push(crate::platform::home().join("Documents/PROJECTS/Dictate/models"));
    places.into_iter().map(|p| p.join(MODEL)).find(|p| p.exists())
}

/// The model, downloaded first if it isn't here.
pub fn ensure_model(progress: impl FnMut(f32)) -> Result<PathBuf> {
    if let Some(p) = model() {
        return Ok(p);
    }
    let path = crate::speech::models_dir().join(MODEL);
    std::fs::create_dir_all(path.parent().unwrap())?;
    let part = path.with_extension("onnx.part");
    crate::speech::download(MODEL_URL, &part, progress)?;
    std::fs::rename(&part, &path).context("putting the speakers model in place")?;
    Ok(path)
}

/// Who speaks when: (speaker, from, to) in seconds of `audio` (16 kHz mono).
pub fn diarize(model: &std::path::Path, audio: &[f32]) -> Result<Vec<(usize, f64, f64)>> {
    use parakeet_rs::sortformer::{DiarizationConfig, Sortformer};
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).clamp(2, 8);
    let config = parakeet_rs::ExecutionConfig::new().with_intra_threads(threads).with_environment(crate::speech::ort_env()?.clone());
    let mut d = Sortformer::with_config(model, Some(config), DiarizationConfig::default())
        .map_err(|e| anyhow!("loading the speakers model: {e}"))?;
    let rate = crate::speech::RATE as f64;
    let segments = d.diarize(audio.to_vec(), crate::speech::RATE, 1).map_err(|e| anyhow!("telling the speakers apart: {e}"))?;
    Ok(segments.into_iter().map(|s| (s.speaker_id, s.start as f64 / rate, s.end as f64 / rate)).collect())
}

/// How to level a recording.
#[derive(Clone, Debug)]
pub struct Plan {
    /// Each speaker's loudness (dB, unweighted, gated like R128), loudest
    /// first; speakers heard too little aren't in it.
    pub levels: Vec<f32>,
    /// The gain (dB) every STEP from the start of the sound.
    pub gains: Arc<Vec<f32>>,
    /// The biggest lift given.
    pub max_boost: f32,
    /// What everyone ends up at (the loudest speaker's level).
    pub target: f32,
}

impl Plan {
    /// Two voices or more, measured: worth levelling this way.
    pub fn useful(&self) -> bool {
        self.levels.len() >= 2
    }

    /// The gain (dB) at `t` seconds.
    #[cfg(test)]
    pub fn gain_at(&self, t: f64) -> f32 {
        let i = (t / STEP).max(0.0);
        let (a, k) = (i as usize, (i - i.floor()) as f32);
        let g = |j: usize| self.gains.get(j.min(self.gains.len().saturating_sub(1))).copied().unwrap_or(0.0);
        g(a) + (g(a + 1) - g(a)) * k
    }

    /// For ffmpeg: commands for a `volume@level` filter (via `asendcmd`),
    /// each time it changes, timed for the result (`tl` maps the source's
    /// time to the result's, past any cuts).
    pub fn commands(&self, tl: &Timeline) -> String {
        let mut out = String::new();
        let mut last = f32::NAN;
        let mut last_t = f64::NEG_INFINITY;
        for (i, &g) in self.gains.iter().enumerate() {
            if (g - last).abs() < 0.1 {
                continue;
            }
            let t = tl.map(i as f64 * STEP);
            if t <= last_t {
                continue;
            }
            out.push_str(&format!("{t:.3} volume@level volume {g:.2}dB;\n"));
            last = g;
            last_t = t;
        }
        out
    }
}

/// Plans the levelling of `audio` (16 kHz mono) spoken as `segments` say.
pub fn plan(audio: &[f32], segments: &[(usize, f64, f64)]) -> Plan {
    let rate = crate::speech::RATE as f64;
    let len = audio.len() as f64 / rate;
    let frames = (len / STEP).ceil() as usize + 1;
    let speakers = segments.iter().map(|s| s.0 + 1).max().unwrap_or(0);
    // Who's speaking in each 10 ms.
    let mut who: Vec<u32> = vec![0; frames];
    for &(s, a, b) in segments {
        let (i, j) = ((a / STEP) as usize, ((b / STEP).ceil() as usize).min(frames));
        for w in &mut who[i.min(frames)..j] {
            *w |= 1 << s.min(31);
        }
    }
    // Each speaker's loudness, over the moments only they speak, in 400 ms
    // blocks gated as R128 gates them.
    let block = (0.4 / STEP) as usize;
    let mut levels: Vec<Option<f32>> = vec![None; speakers];
    for (s, level) in levels.iter_mut().enumerate() {
        let alone: Vec<usize> = (0..frames).filter(|&i| who[i] == 1 << s).collect();
        if (alone.len() as f64) * STEP < MIN_SPEECH {
            continue;
        }
        let power = |i: usize| {
            let (a, b) = (((i as f64 * STEP) * rate) as usize, (((i + 1) as f64 * STEP) * rate) as usize);
            let chunk = &audio[a.min(audio.len())..b.min(audio.len())];
            chunk.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / chunk.len().max(1) as f64
        };
        let blocks: Vec<f64> = alone.chunks(block).map(|c| c.iter().map(|&i| power(i)).sum::<f64>() / c.len() as f64).collect();
        *level = gated(&blocks);
    }
    let measured: Vec<f32> = levels.iter().flatten().copied().collect();
    let target = measured.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let gain_of = |s: usize| levels.get(s).copied().flatten().map(|l| (target - l).clamp(0.0, MAX_BOOST));
    // Each moment's gain: its speaker's; overlapping, the lowest; a pause,
    // filled in below.
    let mut gains: Vec<Option<f32>> = who
        .iter()
        .map(|&w| {
            (0..speakers).filter(|s| w & (1 << s) != 0).filter_map(gain_of).fold(None, |m: Option<f32>, g| Some(m.map_or(g, |m| m.min(g))))
        })
        .collect();
    // Pauses: the lower gain of the turns either side.
    let mut before = vec![None; frames];
    let mut prev = None;
    for i in 0..frames {
        prev = gains[i].or(prev);
        before[i] = prev;
    }
    let mut next = None;
    for i in (0..frames).rev() {
        next = gains[i].or(next);
        if gains[i].is_none() {
            gains[i] = match (before[i], next) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        }
    }
    let raw: Vec<f32> = gains.into_iter().map(|g| g.unwrap_or(0.0)).collect();
    // Ramps: each step spread over RAMP, centred on the change.
    let r = (RAMP / STEP / 2.0) as usize;
    let mut prefix = vec![0.0f64; frames + 1];
    for i in 0..frames {
        prefix[i + 1] = prefix[i] + raw[i] as f64;
    }
    let smooth: Vec<f32> = (0..frames)
        .map(|i| {
            let (a, b) = (i.saturating_sub(r), (i + r + 1).min(frames));
            ((prefix[b] - prefix[a]) / (b - a) as f64) as f32
        })
        .collect();
    let max_boost = smooth.iter().copied().fold(0.0, f32::max);
    let mut levels = measured;
    levels.sort_by(|a, b| b.total_cmp(a));
    Plan { levels, gains: Arc::new(smooth), max_boost, target }
}

/// R128's gating over block powers: dB of what's left.
fn gated(blocks: &[f64]) -> Option<f32> {
    let db = |p: f64| 10.0 * p.max(1e-12).log10();
    let mean = |v: &[f64]| (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64);
    let first: Vec<f64> = blocks.iter().copied().filter(|p| db(*p) > -70.0).collect();
    let rel = db(mean(&first)?) - 10.0;
    let kept: Vec<f64> = first.into_iter().filter(|p| db(*p) > rel).collect();
    mean(&kept).map(|p| db(p) as f32)
}

/// The ffmpeg filters that apply a plan (its commands written to
/// `script`), then catch any peak.
pub fn filters(script: &std::path::Path) -> Vec<String> {
    vec![
        // 10 ms frames, so the gain moves in small steps.
        "asetnsamples=n=480:p=0".into(),
        format!("asendcmd=f='{}'", script.display()),
        "volume@level=volume=0dB:precision=float".into(),
        "alimiter=limit=0.89:attack=5:release=80:level=false".into(),
    ]
}

/// Without the model, or with one voice: ffmpeg evens out the speech by
/// itself (or, without speechnorm, dynaudnorm).
pub fn fallback() -> String {
    if crate::hw::has_filter("speechnorm") { "speechnorm=e=12.5:r=0.0001:l=1".into() } else { "dynaudnorm".into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quiet_voice_comes_up_to_the_loud_one() {
        // Two voices taking turns, one 20 dB quieter, 2 s each, with a
        // half-second pause between.
        let rate = crate::speech::RATE as usize;
        let tone = |amp: f32, secs: f64, n0: usize| -> Vec<f32> {
            (0..(secs * rate as f64) as usize).map(|n| amp * ((n + n0) as f32 * 0.07).sin()).collect()
        };
        let mut audio = Vec::new();
        let mut segs = Vec::new();
        for turn in 0..6 {
            let (s, amp) = if turn % 2 == 0 { (0, 0.3) } else { (1, 0.03) };
            let t0 = audio.len() as f64 / rate as f64;
            audio.extend(tone(amp, 2.0, audio.len()));
            segs.push((s, t0, t0 + 2.0));
            audio.extend(vec![0.0; rate / 2]);
        }
        let p = plan(&audio, &segs);
        assert!(p.useful());
        assert!((p.levels[0] - p.levels[1] - 20.0).abs() < 0.5, "{:?}", p.levels);
        assert!((p.gain_at(1.0)).abs() < 0.01, "the loud one untouched");
        assert!((p.gain_at(3.5) - 20.0).abs() < 0.3, "the quiet one lifted: {}", p.gain_at(3.5));
        // In the pause after the quiet one: the lower of the two (0).
        assert!(p.gain_at(4.75).abs() < 0.01);
        assert!((p.max_boost - 20.0).abs() < 0.3);
        let cmds = p.commands(&Timeline::default());
        assert!(cmds.contains("volume@level volume 20.00dB"), "{cmds}");
    }
}

/// The test from the brief: an interview made of two voices (`a` and `b`,
/// any two recordings of different people), taking turns, the second 20 dB
/// quieter, with a little room noise; levelled as a job would; then each
/// voice's loudness and the true peak, before and after.
pub fn self_test(a: &str, b: &str, dir: &str) -> Result<()> {
    let lufs = |path: &str, filter: &str| -> Result<(f32, f32)> {
        let out = crate::platform::tool("ffmpeg")
            .args(["-hide_banner", "-nostats", "-i", path, "-filter_complex"])
            .arg(format!("{filter}ebur128=peak=true"))
            .args(["-f", "null", "-"])
            .output()?;
        let text = String::from_utf8_lossy(&out.stderr);
        let summary = &text[text.rfind("Summary:").ok_or_else(|| anyhow!("no loudness summary for {path}"))?..];
        let num = |key: &str| -> Option<f32> { summary.split(key).nth(1)?.split_whitespace().next()?.parse().ok() };
        Ok((num("I:").unwrap_or(f32::NAN), num("Peak:").unwrap_or(f32::NAN)))
    };
    let (la, _) = lufs(a, "")?;
    let (lb, _) = lufs(b, "")?;
    // Six turns each way, 6 s long, with a pause of 0.6 s between.
    let turns = 6;
    let (len, pause) = (6.0, 0.6);
    let mut graph = String::new();
    let mut parts = Vec::new();
    let mut spans: Vec<(usize, f64, f64)> = Vec::new();
    let mut t = 0.0;
    for k in 0..turns {
        for (s, gain) in [(0usize, -18.0 - la), (1, -38.0 - lb)] {
            let label = format!("p{k}{s}");
            graph += &format!(
                "[{s}:a]aresample=48000,pan=mono|c0=c0,atrim={}:{},asetpts=PTS-STARTPTS,volume={gain:.2}dB,apad=pad_dur={pause}[{label}];",
                k as f64 * len,
                (k + 1) as f64 * len
            );
            parts.push(format!("[{label}]"));
            spans.push((s, t, t + len));
            t += len + pause;
        }
    }
    graph += &format!(
        "{}concat=n={}:v=0:a=1[speech];anoisesrc=c=pink:r=48000:a=0.003:d={t:.2}[room];[speech][room]amix=inputs=2:normalize=0:duration=first",
        parts.join(""),
        parts.len()
    );
    let input = format!("{dir}/interview.wav");
    let ok = crate::platform::tool("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i", a, "-i", b, "-filter_complex", &graph, &input])
        .status()?
        .success();
    if !ok {
        return Err(anyhow!("couldn't make the interview"));
    }
    let voice = |path: &str, s: usize| -> Result<f32> {
        let pick: Vec<String> =
            spans.iter().filter(|x| x.0 == s).map(|x| format!("between(t,{:.2},{:.2})", x.1 + 0.3, x.2 - 0.3)).collect();
        Ok(lufs(path, &format!("aselect='{}',asetpts=N/SR/TB,", pick.join("+")))?.0)
    };
    println!("before: voice A {:.1} LUFS, voice B {:.1} LUFS", voice(&input, 0)?, voice(&input, 1)?);
    let recipe = crate::recipe::Recipe::parse("wav+level").unwrap();
    let rx = crate::job::spawn(input.clone().into(), crate::job::Job::Make(recipe));
    let made = loop {
        match rx.recv_blocking() {
            Ok(crate::job::Update::Done(r)) => break r.map_err(|e| anyhow!(e))?,
            Ok(_) => {}
            Err(_) => return Err(anyhow!("the job vanished")),
        }
    };
    let made = made.to_string_lossy().into_owned();
    let (va, vb) = (voice(&made, 0)?, voice(&made, 1)?);
    let (whole, peak) = lufs(&made, "")?;
    println!("after:  voice A {va:.1} LUFS, voice B {vb:.1} LUFS · apart {:.1} LU", (va - vb).abs());
    println!("        whole {whole:.1} LUFS, true peak {peak:.1} dBTP");
    println!("{}", if (va - vb).abs() <= 2.0 && peak <= -1.0 { "PASS" } else { "FAIL" });
    println!("made: {made}");
    Ok(())
}
