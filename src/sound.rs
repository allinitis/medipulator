//! The sound actions (Normalise, Clean up, Remove hum, Both ears, EQ):
//! the ffmpeg filters that make them, and the same filters run live in the
//! player, so what's heard while playing is what gets made.
//!
//! The filters are the usual "cookbook" biquads (Robert Bristow-Johnson's),
//! which are also what ffmpeg's `equalizer`, `lowshelf`, `highshelf`,
//! `highpass` and `bandreject` compute, given the same frequency, Q and gain.

use std::f32::consts::PI;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::recipe::Output;

// ------------------------------------------------------------------ biquads

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    LowShelf,
    Peak,
    HighShelf,
    HighPass,
    Notch,
}

/// One filter: its shape, centre (Hz), gain (dB, for peaks and shelves) and
/// width (Q).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub shape: Shape,
    pub freq: f32,
    pub gain: f32,
    pub q: f32,
}

impl Band {
    /// As ffmpeg says it.
    pub fn filter(&self) -> String {
        let (f, q, g) = (self.freq, self.q, self.gain);
        match self.shape {
            Shape::Peak => format!("equalizer=f={f:.1}:t=q:w={q:.3}:g={g:.2}"),
            Shape::LowShelf => format!("lowshelf=f={f:.1}:t=q:w={q:.3}:g={g:.2}"),
            Shape::HighShelf => format!("highshelf=f={f:.1}:t=q:w={q:.3}:g={g:.2}"),
            Shape::HighPass => format!("highpass=f={f:.1}:p=2:t=q:w={q:.3}"),
            Shape::Notch => format!("bandreject=f={f:.1}:t=q:w={q:.3}"),
        }
    }

    pub fn coeffs(&self, rate: f32) -> Coeffs {
        let w0 = 2.0 * PI * (self.freq / rate).min(0.49);
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * self.q.max(0.05));
        let a = 10f32.powf(self.gain / 40.0);
        let sa = 2.0 * a.sqrt() * alpha;
        let (b0, b1, b2, a0, a1, a2) = match self.shape {
            Shape::Peak => (1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a),
            Shape::LowShelf => (
                a * ((a + 1.0) - (a - 1.0) * cos + sa),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                a * ((a + 1.0) - (a - 1.0) * cos - sa),
                (a + 1.0) + (a - 1.0) * cos + sa,
                -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                (a + 1.0) + (a - 1.0) * cos - sa,
            ),
            Shape::HighShelf => (
                a * ((a + 1.0) + (a - 1.0) * cos + sa),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                a * ((a + 1.0) + (a - 1.0) * cos - sa),
                (a + 1.0) - (a - 1.0) * cos + sa,
                2.0 * ((a - 1.0) - (a + 1.0) * cos),
                (a + 1.0) - (a - 1.0) * cos - sa,
            ),
            Shape::HighPass => ((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
            Shape::Notch => (1.0, -2.0 * cos, 1.0, 1.0 + alpha, -2.0 * cos, 1.0 - alpha),
        };
        Coeffs { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Coeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl Coeffs {
    /// How much it lifts (dB) a tone at `freq`.
    pub fn response_db(&self, freq: f32, rate: f32) -> f32 {
        let w = 2.0 * PI * freq / rate;
        let (c1, s1, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
        let (nr, ni) = (self.b0 + self.b1 * c1 + self.b2 * c2, -(self.b1 * s1 + self.b2 * s2));
        let (dr, di) = (1.0 + self.a1 * c1 + self.a2 * c2, -(self.a1 * s1 + self.a2 * s2));
        10.0 * ((nr * nr + ni * ni) / (dr * dr + di * di).max(1e-20)).max(1e-20).log10()
    }
}

/// A filter running: its coefficients and its memory (transposed direct
/// form II).
#[derive(Clone, Copy, Default)]
struct Biquad {
    c: Coeffs,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn run(&mut self, x: f32) -> f32 {
        let y = self.c.b0 * x + self.z1;
        self.z1 = self.c.b1 * x - self.c.a1 * y + self.z2;
        self.z2 = self.c.b2 * x - self.c.a2 * y;
        y
    }
}

// ----------------------------------------------------------------------- EQ

/// The EQ: five bands, each one point on the curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eq {
    pub bands: [Band; 5],
}

/// How far a band can lift or cut (dB), and where they can go (Hz).
pub const EQ_RANGE: f32 = 15.0;
pub const EQ_FREQS: (f32, f32) = (20.0, 20_000.0);

impl Default for Eq {
    fn default() -> Self {
        let b = |shape, freq, q| Band { shape, freq, gain: 0.0, q };
        Eq {
            bands: [
                b(Shape::LowShelf, 90.0, 0.7),
                b(Shape::Peak, 300.0, 1.0),
                b(Shape::Peak, 1200.0, 1.0),
                b(Shape::Peak, 4000.0, 1.0),
                b(Shape::HighShelf, 10_000.0, 0.7),
            ],
        }
    }
}

impl Eq {
    pub fn is_flat(&self) -> bool {
        self.bands.iter().all(|b| b.gain.abs() < 0.05)
    }

    /// The bands that do something, as ffmpeg filters.
    pub fn filters(&self) -> Vec<String> {
        self.bands.iter().filter(|b| b.gain.abs() >= 0.05).map(Band::filter).collect()
    }

    /// The whole curve's lift (dB) at `freq`.
    pub fn response_db(&self, freq: f32) -> f32 {
        self.bands.iter().map(|b| b.coeffs(48_000.0).response_db(freq, 48_000.0)).sum()
    }
}

// ---------------------------------------------------------------- the rest

/// Mains hum: a gentle high-pass under the voice, and narrow notches at the
/// hum's overtones (the high-pass takes the hum itself).
pub fn hum_bands(mains: u32) -> Vec<Band> {
    let mut v = vec![Band { shape: Shape::HighPass, freq: 80.0, gain: 0.0, q: 0.707 }];
    for k in 2..=4 {
        v.push(Band { shape: Shape::Notch, freq: (mains * k) as f32, gain: 0.0, q: 6.0 });
    }
    v
}

/// Clean up: a model-based denoiser if its model has been put in place,
/// else ffmpeg's spectral one, gently.
pub fn clean_filter() -> String {
    let model = crate::platform::xdg_data().join("medipulator/rnnoise.rnnn");
    if model.exists() {
        format!("arnndn=m='{}'", model.display())
    } else {
        "afftdn=nr=12:nf=-50:tn=1".into()
    }
}

/// Repair clipping: each flattened run of samples redrawn from the wave
/// around it. Its peaks may then go past full scale: Normalise follows.
pub const DECLIP: &str = "adeclip";

/// De-ess: a gentle setting. On a test voice, its esses 12 dB down and the
/// voice's ordinary highs untouched.
pub const DEESS: &str = "deesser=i=0.4";

/// Whether the recording really clipped: peaks at full scale that stay
/// there, flat, for runs of samples (astats' flat factor, at the file's own
/// rate). A loud master that only touches full scale isn't. Slow-ish: a
/// pass over the sound; off the main thread.
pub fn clipped(path: &std::path::Path) -> bool {
    let out = crate::hw::ffmpeg(true)
        .args(["-hide_banner", "-nostdin", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-af", "astats=measure_overall=Flat_factor+Peak_level:measure_perchannel=none", "-f", "null", "-"])
        .stdin(std::process::Stdio::null())
        .output();
    let Ok(out) = out else { return false };
    let text = String::from_utf8_lossy(&out.stderr);
    let read = |key: &str| {
        text.lines().rev().find_map(|l| l.split_once(key).and_then(|(_, v)| v.trim().parse::<f64>().ok()))
    };
    let (flat, peak) = (read("Flat factor:").unwrap_or(0.0), read("Peak level dB:").unwrap_or(-99.0));
    flat > 0.5 && peak > -0.5
}

/// Both ears: the good channel in both.
pub fn ear_filter(ear: usize) -> String {
    format!("pan=stereo|c0=c{ear}|c1=c{ear}")
}

/// How loud the result should be (LUFS), for where it's going.
pub fn target_lufs(output: Option<Output>) -> f32 {
    match output {
        Some(Output::YouTube | Output::Instagram) => -14.0,
        Some(Output::Archive) => -23.0,
        _ => -16.0,
    }
}

/// The loudest a peak may be (dBTP).
pub const TRUE_PEAK: f32 = -1.5;

/// What the first, measuring pass of loudnorm found.
#[derive(Clone, Copy, Debug)]
pub struct Measured {
    pub i: f32,
    pub tp: f32,
    pub lra: f32,
    pub thresh: f32,
    pub offset: f32,
}

/// loudnorm as a measurement (its numbers go to stderr as JSON).
pub fn measure_filter(target: f32) -> String {
    format!("loudnorm=I={target}:TP={TRUE_PEAK}:LRA=11:print_format=json")
}

/// Reads loudnorm's JSON out of ffmpeg's stderr.
pub fn parse_measured(stderr: &str) -> Option<Measured> {
    let start = stderr.rfind('{')?;
    let end = stderr[start..].find('}')? + start;
    let v: serde_json::Value = serde_json::from_str(&stderr[start..=end]).ok()?;
    let f = |k: &str| v.get(k)?.as_str()?.trim().parse::<f32>().ok().filter(|x| x.is_finite());
    Some(Measured {
        i: f("input_i")?,
        tp: f("input_tp")?,
        lra: f("input_lra")?,
        thresh: f("input_thresh")?,
        offset: f("target_offset").unwrap_or(0.0),
    })
}

/// Normalise, the last step: loudnorm (as measured, when it was; else in
/// one go), then back to an ordinary rate (loudnorm works at 192 kHz).
pub fn normalise_filters(target: f32, measured: Option<Measured>) -> Vec<String> {
    let norm = match measured {
        Some(m) => format!(
            "loudnorm=I={target}:TP={TRUE_PEAK}:LRA=11:measured_I={:.2}:measured_TP={:.2}:measured_LRA={:.2}:\
             measured_thresh={:.2}:offset={:.2}:linear=true",
            m.i, m.tp, m.lra, m.thresh, m.offset
        ),
        None => format!("loudnorm=I={target}:TP={TRUE_PEAK}:LRA=11"),
    };
    vec![norm, "aresample=48000".into()]
}

// --------------------------------------------------------------------- live

/// What the player should do to the sound right now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fx {
    pub eq: Option<Eq>,
    /// Remove hum at these mains (50 or 60 Hz).
    pub hum: Option<u32>,
    /// Both ears: this channel in both.
    pub ear: Option<usize>,
    /// Normalise: lift (dB) to bring it to its target, and a limiter.
    pub normalise: Option<f32>,
    /// Level voices: its gain curve.
    pub level: Option<LevelCurve>,
}

/// Level voices' gains (dB), one every `level::STEP` from `start` seconds
/// into the file. Equal if it's the same curve (not compared gain by gain:
/// it's checked every frame).
#[derive(Clone, Debug)]
pub struct LevelCurve {
    pub start: f64,
    pub gains: std::sync::Arc<Vec<f32>>,
}

impl PartialEq for LevelCurve {
    fn eq(&self, other: &Self) -> bool {
        self.start == other.start && std::sync::Arc::ptr_eq(&self.gains, &other.gains)
    }
}

/// Shared between the studio (which sets it) and the sound callback (which
/// picks up changes).
#[derive(Default)]
pub struct Live {
    fx: Mutex<Fx>,
    version: AtomicU64,
}

impl Live {
    pub fn set(&self, fx: Fx) {
        let mut cur = self.fx.lock().unwrap();
        if *cur != fx {
            *cur = fx;
            self.version.fetch_add(1, Ordering::Release);
        }
    }
}

/// The live effects, run on each frame of sound in the output callback.
pub struct Dsp {
    channels: usize,
    rate: f32,
    seen: u64,
    bands: Vec<Band>,
    /// One chain of filters per channel.
    chains: Vec<Vec<Biquad>>,
    ear: Option<usize>,
    /// The gain now and where it's heading (linear), so a change glides.
    gain: f32,
    gain_to: f32,
    limit: bool,
    level: Option<LevelCurve>,
    /// Where in the file the next frame is (s), for Level voices' curve.
    at: f64,
    /// How far `at` moves each frame played.
    step: f64,
}

impl Dsp {
    /// `from`: where in the file playing starts (s).
    /// `speed`: how many seconds of the file each second played covers.
    pub fn new(channels: usize, rate: u32, from: f64, speed: f64) -> Self {
        Dsp {
            channels,
            rate: rate as f32,
            seen: u64::MAX,
            bands: Vec::new(),
            chains: vec![Vec::new(); channels],
            ear: None,
            gain: 1.0,
            gain_to: 1.0,
            limit: false,
            level: None,
            at: from,
            step: speed / rate as f64,
        }
    }

    /// Picks up new settings (cheap when there are none).
    pub fn refresh(&mut self, live: &Live) {
        let v = live.version.load(Ordering::Acquire);
        if v == self.seen {
            return;
        }
        // Never wait in the sound callback: try again next time.
        let Ok(fx) = live.fx.try_lock() else { return };
        self.seen = v;
        let mut bands = Vec::new();
        if let Some(mains) = fx.hum {
            bands.extend(hum_bands(mains));
        }
        if let Some(eq) = &fx.eq {
            bands.extend(eq.bands.iter().filter(|b| b.gain.abs() >= 0.05));
        }
        let same_shape = bands.len() == self.bands.len() && bands.iter().zip(&self.bands).all(|(a, b)| a.shape == b.shape);
        for chain in &mut self.chains {
            if !same_shape {
                *chain = vec![Biquad::default(); bands.len()];
            }
            // New coefficients, same memory: a dragged band changes smoothly.
            for (f, b) in chain.iter_mut().zip(&bands) {
                f.c = b.coeffs(self.rate);
            }
        }
        self.bands = bands;
        self.ear = fx.ear.filter(|e| *e < self.channels);
        self.gain_to = fx.normalise.map_or(1.0, |db| 10f32.powf(db / 20.0));
        self.limit = fx.normalise.is_some() || fx.level.is_some();
        self.level = fx.level.clone();
    }

    /// One frame (a sample per channel), in place.
    pub fn frame(&mut self, frame: &mut [f32]) {
        if let Some(e) = self.ear {
            let v = frame[e];
            frame.fill(v);
        }
        // Level voices' gain here (its curve has its own ramps).
        let level = self.level.as_ref().map_or(1.0, |c| {
            let i = ((self.at - c.start) / crate::level::STEP).max(0.0);
            let (a, k) = (i as usize, (i - i.floor()) as f32);
            let g = |j: usize| c.gains.get(j.min(c.gains.len().saturating_sub(1))).copied().unwrap_or(0.0);
            10f32.powf((g(a) + (g(a + 1) - g(a)) * k) / 20.0)
        });
        self.at += self.step;
        // ~20 ms glide.
        self.gain += (self.gain_to * level - self.gain) * (1.0 - (-1.0 / (0.02 * self.rate)).exp());
        for (c, s) in frame.iter_mut().enumerate().take(self.channels) {
            let mut x = *s;
            for f in &mut self.chains[c] {
                x = f.run(x);
            }
            x *= self.gain;
            if self.limit {
                x = soft_limit(x);
            }
            *s = x;
        }
    }
}

/// Lets peaks through untouched up to −3 dBFS, then rounds them off
/// smoothly toward −1.5 dBFS and never past it: where the made file's peaks
/// stop too (loudnorm's TRUE_PEAK), so the meter shows them caught.
fn soft_limit(x: f32) -> f32 {
    const KNEE: f32 = 0.708;
    const CEILING: f32 = 0.835;
    let a = x.abs();
    if a <= KNEE {
        x
    } else {
        x.signum() * (KNEE + (CEILING - KNEE) * ((a - KNEE) / (CEILING - KNEE)).tanh())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caught_peaks_stay_under_the_red_line() {
        // However loud, never at the meter's over (−1.5 dB, 0.841);
        // quiet sound untouched.
        for x in [0.9f32, 1.0, 1.5, 4.0, 100.0] {
            assert!(soft_limit(x) < 0.841 && soft_limit(-x) > -0.841, "{x} → {}", soft_limit(x));
        }
        assert_eq!(soft_limit(0.5), 0.5);
    }

    #[test]
    fn a_peak_lifts_its_own_frequency_by_its_gain() {
        let b = Band { shape: Shape::Peak, freq: 1000.0, gain: 6.0, q: 1.0 };
        let c = b.coeffs(48_000.0);
        assert!((c.response_db(1000.0, 48_000.0) - 6.0).abs() < 0.01);
        assert!(c.response_db(50.0, 48_000.0).abs() < 0.1, "far away: untouched");
        let shelf = Band { shape: Shape::LowShelf, freq: 100.0, gain: -9.0, q: 0.7 };
        assert!((shelf.coeffs(48_000.0).response_db(20.0, 48_000.0) + 9.0).abs() < 0.5);
        assert!(Eq::default().is_flat() && Eq::default().filters().is_empty());
    }

    #[test]
    fn the_live_filter_does_what_the_curve_says() {
        // A 1 kHz tone through a +6 dB peak at 1 kHz comes out twice as big.
        let live = Live::default();
        let mut eq = Eq::default();
        eq.bands[2] = Band { shape: Shape::Peak, freq: 1000.0, gain: 6.0, q: 1.0 };
        live.set(Fx { eq: Some(eq), ..Default::default() });
        let mut dsp = Dsp::new(1, 48_000, 0.0, 1.0);
        dsp.refresh(&live);
        let mut peak: f32 = 0.0;
        for n in 0..48_000 {
            let mut s = [0.25 * (2.0 * PI * 1000.0 * n as f32 / 48_000.0).sin()];
            dsp.frame(&mut s);
            if n > 24_000 {
                peak = peak.max(s[0].abs());
            }
        }
        assert!((20.0 * (peak / 0.25).log10() - 6.0).abs() < 0.1, "{peak}");
    }

    #[test]
    fn loudnorm_numbers_are_read() {
        let err = "[Parsed_loudnorm_0 @ 0x1]\n{\n\t\"input_i\" : \"-27.61\",\n\t\"input_tp\" : \"-4.47\",\n\t\
                   \"input_lra\" : \"18.06\",\n\t\"input_thresh\" : \"-39.20\",\n\t\"target_offset\" : \"0.58\"\n}\n";
        let m = parse_measured(err).unwrap();
        assert_eq!((m.i, m.tp, m.offset), (-27.61, -4.47, 0.58));
        assert!(normalise_filters(-16.0, Some(m))[0].contains("measured_I=-27.61"));
    }
}

/// For checking that what's heard is what's made: white noise through the
/// live filters and through ffmpeg's, compared sample by sample.
pub fn check() -> anyhow::Result<()> {
    use std::io::Write as _;
    let rate = 48_000u32;
    let mut seed = 1u32;
    let noise: Vec<f32> = (0..rate * 3)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            0.2 * ((seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0)
        })
        .collect();
    let mut eq = Eq::default();
    for (b, (g, q)) in eq.bands.iter_mut().zip([(6.0, 0.7), (-4.0, 1.4), (3.0, 1.0), (-6.0, 2.0), (4.0, 0.7)]) {
        b.gain = g;
        b.q = q;
    }
    let mut filters: Vec<String> = hum_bands(50).iter().map(Band::filter).collect();
    filters.extend(eq.filters());
    let input = std::env::temp_dir().join(format!("medipulator-fxcheck-{}.raw", std::process::id()));
    std::fs::File::create(&input)?.write_all(&noise.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>())?;
    let out = crate::platform::tool("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-f", "f32le", "-ar", &rate.to_string(), "-ac", "1", "-i"])
        .arg(&input)
        .args(["-af", &filters.join(","), "-f", "f32le", "-"])
        .output()?;
    std::fs::remove_file(&input).ok();
    let theirs: Vec<f32> = out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let live = Live::default();
    live.set(Fx { eq: Some(eq), hum: Some(50), ..Default::default() });
    let mut dsp = Dsp::new(1, rate, 0.0, 1.0);
    dsp.refresh(&live);
    let ours: Vec<f32> = noise.iter().map(|&x| {
        let mut s = [x];
        dsp.frame(&mut s);
        s[0]
    }).collect();
    let n = ours.len().min(theirs.len());
    let (mut diff, mut power) = (0.0f64, 0.0f64);
    for i in 0..n {
        diff += ((ours[i] - theirs[i]) as f64).powi(2);
        power += (theirs[i] as f64).powi(2);
    }
    println!("filters: {}", filters.join(","));
    println!("{n} samples · difference {:.1} dB below the sound", 10.0 * (power / diff.max(1e-30)).log10());
    Ok(())
}
