//! The waveform: the sound drawn as light.
//!
//! What it's made of (all added together, so overlaps bloom):
//! * Silk: a couple of dozen thin strands, each a slow sine weaving through
//!   the sound's envelope with its own phase and drift. Close together they
//!   read as translucent ribbons; three brighter "hero" strands lead.
//! * The spine: a white-hot line along the middle, brighter where it's loud.
//! * Needles: thin spikes at transients (drum hits, consonants), white at
//!   the core, with a small star where they're strongest.
//! * Dust: specks drifting round the loud parts, twinkling.
//! * The playhead: a beam with a flare where it crosses the spine.
//!
//! Colour comes from the sound: violet and blue when quiet or deep, cyan
//! when bright (hiss, cymbals), warming to gold and orange when loud, with
//! a slow iridescent drift along the time like the bubble's soap film.
//! Outside the cut it's dimmed to a ghost.

use std::f32::consts::TAU;
use std::io::Read as _;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The sound, analysed: per bin, how loud and how bright.
#[derive(Clone, Copy, Default)]
pub struct Bin {
    /// RMS, 0..1.
    pub rms: f32,
    /// Peak, 0..1.
    pub peak: f32,
    /// Zero crossings per sample: high for hiss and cymbals, low for bass.
    pub bright: f32,
}

pub struct Envelope {
    pub secs_per_bin: f64,
    pub bins: Mutex<Vec<Bin>>,
    pub done: AtomicBool,
    stop: AtomicBool,
    /// What else the sound told us (once `done`).
    pub found: Mutex<Found>,
}

/// Found while reading the sound, for the sound actions.
#[derive(Clone, Copy, Debug, Default)]
pub struct Found {
    /// Mean power of the left and right channel.
    pub channel_power: [f64; 2],
    /// The two channels were identical throughout (a mono recording).
    pub mono: bool,
    /// Hum energy at 50 Hz's and at 60 Hz's overtones.
    pub hum: [f64; 2],
}

impl Found {
    /// One side near-silent, or far quieter than the other (10 dB): the
    /// side that has the sound.
    pub fn one_sided(&self) -> Option<usize> {
        let [l, r] = self.channel_power;
        if self.mono || l.max(r) < 1e-9 {
            return None;
        }
        (l.max(r) / l.min(r).max(1e-12) > 10.0).then_some(if l >= r { 0 } else { 1 })
    }

    /// Which mains the hum is at, if any: 50 or 60.
    pub fn mains(&self) -> u32 {
        if self.hum[1] > self.hum[0] * 1.3 { 60 } else { 50 }
    }
}

/// Mains hum's overtones (at 50 and at 60 Hz), measured over 0.2 s blocks
/// (fine enough to tell 50 from 60).
struct HumMeter {
    block: Vec<f32>,
    power: [f64; 2],
}

impl HumMeter {
    const LEN: usize = (RATE / 5) as usize;

    fn push(&mut self, x: f32) {
        self.block.push(x);
        if self.block.len() == Self::LEN {
            for (i, mains) in [50.0f32, 60.0].into_iter().enumerate() {
                for k in 1..=3 {
                    self.power[i] += goertzel(&self.block, mains * k as f32) as f64;
                }
            }
            self.block.clear();
        }
    }
}

/// The power of one frequency in a block of samples.
fn goertzel(block: &[f32], freq: f32) -> f32 {
    let w = TAU * freq / RATE as f32;
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for &x in block {
        let s0 = x + c * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    (s1 * s1 + s2 * s2 - c * s1 * s2) / (block.len() * block.len()) as f32
}

const RATE: u32 = 16_000;

impl Envelope {
    /// Analyses the sound of `input` in the background, filling in as it goes.
    pub fn start(input: PathBuf, duration: f64) -> Arc<Self> {
        // 100 bins a second, at most 30 000 bins.
        let secs_per_bin = (duration / 30_000.0).max(0.01);
        let env = Arc::new(Self {
            secs_per_bin,
            bins: Mutex::new(Vec::new()),
            done: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            found: Mutex::new(Found::default()),
        });
        let e = env.clone();
        std::thread::spawn(move || {
            let child = crate::hw::ffmpeg(true)
                .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-i"])
                .arg(&input)
                .args(["-vn", "-ac", "2", "-ar", &RATE.to_string(), "-f", "f32le", "pipe:1"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            let Ok(mut child) = child else {
                e.done.store(true, Ordering::Relaxed);
                return;
            };
            let mut out = child.stdout.take().unwrap();
            let per_bin = ((secs_per_bin * RATE as f64) as usize).max(1);
            // Two channels, interleaved.
            let mut buf = vec![0u8; per_bin * 8];
            let mut batch = Vec::new();
            let (mut ch_sum, mut frames, mut differ) = ([0.0f64; 2], 0u64, false);
            let mut hum = HumMeter { block: Vec::with_capacity(HumMeter::LEN), power: [0.0; 2] };
            while !e.stop.load(Ordering::Relaxed) {
                let mut filled = 0;
                while filled < buf.len() {
                    match out.read(&mut buf[filled..]) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => filled += n,
                    }
                }
                if filled < 8 {
                    break;
                }
                let both: Vec<f32> =
                    buf[..filled / 8 * 8].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
                let samples: Vec<f32> = both
                    .chunks_exact(2)
                    .map(|lr| {
                        ch_sum[0] += (lr[0] * lr[0]) as f64;
                        ch_sum[1] += (lr[1] * lr[1]) as f64;
                        differ |= lr[0] != lr[1];
                        let m = (lr[0] + lr[1]) / 2.0;
                        hum.push(m);
                        m
                    })
                    .collect();
                frames += samples.len() as u64;
                let n = samples.len() as f32;
                let rms = (samples.iter().map(|s| s * s).sum::<f32>() / n).sqrt();
                // The peak of either channel (not of their mix): what clips.
                let peak = both.iter().fold(0.0f32, |m, s| m.max(s.abs()));
                let crossings = samples.windows(2).filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0)).count() as f32;
                batch.push(Bin { rms, peak, bright: crossings / n });
                if batch.len() >= 200 {
                    e.bins.lock().unwrap().append(&mut batch);
                }
                if filled < buf.len() {
                    break;
                }
            }
            e.bins.lock().unwrap().append(&mut batch);
            let n = frames.max(1) as f64;
            *e.found.lock().unwrap() =
                Found { channel_power: [ch_sum[0] / n, ch_sum[1] / n], mono: !differ, hum: hum.power };
            e.done.store(true, Ordering::Relaxed);
            child.kill().ok();
            child.wait().ok();
        });
        env
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Roughly how loud it is over `from..to` seconds (LUFS, as EBU R128
    /// gates it, but without its K-weighting: within a dB or so for
    /// speech). None until it's read, or if it's silent.
    pub fn loudness(&self, from: f64, to: f64) -> Option<f32> {
        if !self.done.load(Ordering::Relaxed) {
            return None;
        }
        let bins = self.bins.lock().unwrap();
        let found = *self.found.lock().unwrap();
        // Mean square of the mid (L+R)/2 → the sum over channels, as R128
        // counts it (a mono file is one channel).
        let channels = if found.mono { 1.0 } else { 2.0 };
        let per = ((0.4 / self.secs_per_bin).round() as usize).max(1);
        let (a, b) = ((from / self.secs_per_bin) as usize, ((to / self.secs_per_bin) as usize).min(bins.len()));
        if a >= b {
            return None;
        }
        let blocks: Vec<f64> = bins[a..b]
            .chunks(per)
            .map(|c| c.iter().map(|x| (x.rms as f64).powi(2)).sum::<f64>() / c.len() as f64 * channels)
            .collect();
        let lufs = |p: f64| -0.691 + 10.0 * p.max(1e-12).log10();
        let gated = |floor: f64| -> Option<f64> {
            let kept: Vec<f64> = blocks.iter().copied().filter(|p| lufs(*p) > floor).collect();
            (!kept.is_empty()).then(|| kept.iter().sum::<f64>() / kept.len() as f64)
        };
        let first = gated(-70.0)?;
        let integrated = gated(lufs(first) - 10.0)?;
        Some(lufs(integrated) as f32)
    }
}

pub struct Params<'a> {
    pub width: usize,
    pub height: usize,
    pub env: &'a Envelope,
    /// Seconds into the sound shown at the left and right edges.
    pub from: f64,
    pub to: f64,
    /// Animation time, and how lively (0..1, higher while playing).
    pub t: f32,
    pub energy: f32,
    /// Where the playhead is (seconds), if shown.
    pub playhead: Option<f64>,
    /// The kept part (seconds).
    pub cut: (f64, f64),
    /// Device pixels per logical pixel (so lines keep their weight).
    pub scale: f32,
    pub opacity: f32,
}

pub struct Image {
    pub width: usize,
    pub height: usize,
    pub bgra: Vec<u8>,
}

/// Gaussian falloff, tabulated: distance in 1/8 px.
struct Falloff(Vec<f32>);

impl Falloff {
    fn new(sigma: f32, reach: f32) -> Self {
        Self((0..=(reach * 8.0) as usize).map(|i| (-(i as f32 / 8.0 / sigma).powi(2)).exp()).collect())
    }

    fn at(&self, d: f32) -> f32 {
        self.0.get((d * 8.0) as usize).copied().unwrap_or(0.0)
    }

    fn reach(&self) -> f32 {
        (self.0.len() / 8) as f32
    }
}

/// Ribbons of fine threads (they read as translucent sheets), and the
/// threads within each.
const RIBBONS: usize = 5;
const THREADS: usize = 9;

/// The bubble's soap-film colour for a film `thickness` nm thick (pastel,
/// then saturated a little).
fn film(thickness: f32) -> [f32; 3] {
    let path = 2.0 * 1.33 * thickness;
    let c = [640.0f32, 530.0, 455.0].map(|wl| 0.5 + 0.5 * (TAU * path / wl).cos());
    let grey = (c[0] + c[1] + c[2]) / 3.0;
    c.map(|v| (grey + (v - grey) * 1.6).clamp(0.0, 1.0))
}

/// The waveform at the size asked: silk for the small strip, neon
/// ribbons when it's big (the theatre).
pub fn render(p: &Params<'_>) -> Image {
    if is_neon(p.height, p.scale) { neon(p) } else { silk(p) }
}

/// Whether a waveform this tall (device pixels) is drawn as neon ribbons.
pub fn is_neon(height: usize, scale: f32) -> bool {
    height as f32 >= 110.0 * scale.max(0.5)
}

fn silk(p: &Params<'_>) -> Image {
    let (w, h) = (p.width.max(2), p.height.max(2));
    let s = p.scale.max(0.5);
    let cy = h as f32 / 2.0;
    let reach_y = h as f32 * 0.46;

    // --- the sound, per column ---
    let (amp, peak, bright, loudness) = columns(p, w);
    // Smoother for the silk (it flows; heroes and needles carry the detail).
    let silk_amp = smooth(&amp, (w / 50).max(2));
    let hero_amp = smooth(&amp, (w / 200).max(1));

    // The colour at each column: violet/blue when deep, cyan when bright,
    // gold and orange when loud; through it, the soap film's slow rainbow.
    let colour: Vec<[f32; 3]> = (0..w)
        .map(|x| {
            let u = x as f32 / w as f32;
            let cool = mix(rgb(0.55, 0.22, 1.00), rgb(0.10, 0.62, 1.00), bright[x]);
            let warm = mix(rgb(1.0, 0.55, 0.10), rgb(1.0, 0.25, 0.30), (peak[x] - 0.55).max(0.0) * 2.0);
            let c = mix(cool, warm, (loudness[x].powf(2.0) * 0.9).min(0.75));
            let sheen = film(380.0 + 420.0 * u + 90.0 * bright[x] + 40.0 * (0.07 * p.t).sin());
            mix(c, sheen, 0.4)
        })
        .collect();

    let core = Falloff::new(0.75 * s, 3.0 * s);
    let glow = Falloff::new(4.0 * s, 13.0 * s);
    let wide = Falloff::new(12.0 * s, 36.0 * s);
    let liveliness = 0.6 + 0.8 * p.energy;

    // A thread's height at column x.
    let thread_y = |r: usize, k: usize, x: usize| -> f32 {
        let (rf, kf, xf) = (r as f32, k as f32, x as f32);
        let hero = k == 0;
        let wavelength = h as f32 * (1.6 + 1.1 * hash(rf * 3.1)) * s.sqrt();
        // Threads of a ribbon fan out a little in phase and size.
        let spread = kf / THREADS as f32;
        let phase = hash(rf * 7.7) * TAU + 0.55 * spread
            + p.t * liveliness * (0.22 + 0.3 * hash(rf * 1.9)) * if r % 2 == 0 { 1.0 } else { -1.0 };
        let breathe = 0.55 + 0.45 * (rf * 1.7 + xf / (h as f32 * 4.0) + p.t * 0.13).sin();
        let base = if hero { hero_amp[x] } else { silk_amp[x] };
        let a = (base * 1.35).min(1.0).max(0.02) * (0.3 + 0.7 * breathe) * (1.0 - 0.35 * spread);
        let fizz = if hero { (peak[x] - amp[x]).max(0.0) * 0.18 * (xf * 0.9 + rf * 5.0 + p.t * 9.0).sin() } else { 0.0 };
        cy + reach_y * (a * (TAU * xf / wavelength + phase).sin() + fizz * a)
    };

    let playhead_x = p.playhead.filter(|at| *at >= p.from && *at <= p.to).map(|at| ((at - p.from) / (p.to - p.from) * w as f64) as f32);
    let cut_a = ((p.cut.0 - p.from) / (p.to - p.from) * w as f64) as f32;
    let cut_b = ((p.cut.1 - p.from) / (p.to - p.from) * w as f64) as f32;

    // Columns in slices, one per thread; each slice has its own light buffer.
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4);
    let chunk = w.div_ceil(threads);
    let mut bgra = vec![0u8; w * h * 4];
    let slices: Vec<(usize, Vec<[f32; 3]>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|n| {
                let (x0, x1) = (n * chunk, ((n + 1) * chunk).min(w));
                let (colour, amp, peak, loudness, silk_amp) = (&colour, &amp, &peak, &loudness, &silk_amp);
                let (core, glow, wide, thread_y) = (&core, &glow, &wide, &thread_y);
                scope.spawn(move || {
                    let sw = x1.saturating_sub(x0);
                    let mut acc = vec![[0.0f32; 3]; sw * h];
                    let mut buf = Slice { acc: &mut acc, x0, w: sw, h };
                    for x in x0..x1 {
                        // --- silk ---
                        for r in 0..RIBBONS {
                            for k in 0..THREADS {
                                let y = thread_y(r, k, x);
                                let y0 = if x == 0 { y } else { thread_y(r, k, x - 1) };
                                let hero = k == 0;
                                let weight = if hero { 0.42 } else { 0.075 } * (0.3 + 0.9 * loudness[x]);
                                let c = colour[x];
                                let tint = if hero { mix(c, rgb(1.0, 1.0, 1.0), 0.15) } else { shift(c, (r * THREADS + k) as f32) };
                                buf.column(x, y0.min(y), y0.max(y), &[(core, weight), (glow, weight * 0.6)], tint);
                            }
                        }
                        // --- the spine ---
                        let l = loudness[x];
                        let c = mix(colour[x], rgb(1.0, 1.0, 1.0), 0.35);
                        buf.column(x, cy, cy, &[(core, 0.25 + 0.6 * l), (glow, 0.08 + 0.3 * l), (wide, 0.06 * l)], c);
                        // --- dust, seeded per moment so it stays put; it twinkles ---
                        let seed = (p.from + (p.to - p.from) * x as f64 / w as f64) * 37.0;
                        let rr = hash(seed as f32 % 9973.0);
                        if rr < 0.22 * l {
                            let spread = (hash(rr * 91.0) - 0.5) * 2.2 * reach_y * silk_amp[x].max(0.1);
                            let twinkle = 0.5 + 0.5 * (p.t * (2.0 + 3.0 * rr) + rr * 40.0).sin();
                            buf.dot(x as f32, cy + spread, 0.9 * s, 0.9 * twinkle, mix(c, rgb(1.0, 1.0, 1.0), 0.5));
                        }
                        // --- needles: only the strongest hits, well apart ---
                        let pk = peak[x];
                        let window = (w / 70).max(4);
                        let (lo, hi) = (x.saturating_sub(window), (x + window).min(w - 1));
                        if pk >= 0.8 && pk >= amp[x] * 1.15 && !(lo..=hi).any(|i| peak[i] > pk || (peak[i] == pk && i < x)) {
                            let len = reach_y * (0.25 + 0.75 * (pk - 0.8) * 5.0).min(1.0);
                            let c = mix(colour[x], rgb(1.0, 1.0, 1.0), 0.3);
                            for y in ((cy - len).max(0.0) as usize)..((cy + len).min(h as f32 - 1.0) as usize) {
                                let fade = 1.0 - ((y as f32 - cy).abs() / len).powf(1.5);
                                buf.add(x as i32, y as i32, c, 0.45 * fade);
                                buf.add(x as i32 + 1, y as i32, c, 0.1 * fade);
                                buf.add(x as i32 - 1, y as i32, c, 0.1 * fade);
                            }
                            if pk > 0.97 {
                                buf.star(x as f32, cy, 10.0 * s * pk, 0.5 * pk, c);
                            }
                        }
                    }
                    // --- the playhead ---
                    if let Some(px) = playhead_x {
                        let reach = glow.reach() as i32;
                        for xi in (px as i32 - reach)..=(px as i32 + reach) {
                            let d = (xi as f32 - px).abs();
                            for y in 0..h {
                                let edge = 1.0 - ((y as f32 - cy).abs() / (h as f32 / 2.0)).powi(3) * 0.6;
                                let k = (core.at(d) * 1.1 + glow.at(d) * 0.25) * edge;
                                buf.add(xi, y as i32, rgb(0.85, 0.95, 1.0), k);
                            }
                        }
                        buf.star(px, cy, 46.0 * s, 1.2, rgb(0.85, 0.92, 1.0));
                    }
                    (x0, acc)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });

    // --- to pixels: soft-clip the light, ghost what's cut away ---
    for (x0, acc) in slices {
        let sw = acc.len() / h;
        for y in 0..h {
            for sx in 0..sw {
                let x = x0 + sx;
                let mut c = acc[y * sw + sx];
                let xf = x as f32;
                if xf < cut_a || xf > cut_b {
                    let grey = (c[0] + c[1] + c[2]) / 3.0;
                    c = c.map(|v| (v * 0.3 + grey * 0.7) * 0.22);
                }
                let out = c.map(|v| 1.0 - (-v * 1.25).exp());
                let a = out[0].max(out[1]).max(out[2]) * p.opacity;
                let o = (y * w + x) * 4;
                if a > 0.0 {
                    let k = p.opacity / a;
                    bgra[o] = to_byte(out[2] * k);
                    bgra[o + 1] = to_byte(out[1] * k);
                    bgra[o + 2] = to_byte(out[0] * k);
                    bgra[o + 3] = to_byte(a);
                }
            }
        }
    }
    Image { width: w, height: h, bgra }
}

// ------------------------------------------------------------- neon ribbons

/// The neon sweep: orange, red-pink, magenta, violet, blue, cyan.
const NEON: [[f32; 3]; 6] = [
    [1.00, 0.55, 0.12],
    [1.00, 0.22, 0.30],
    [1.00, 0.16, 0.72],
    [0.62, 0.22, 1.00],
    [0.28, 0.38, 1.00],
    [0.20, 0.85, 1.00],
];

fn neon_colour(c: f32) -> [f32; 3] {
    let c = c.clamp(0.0, 1.0) * (NEON.len() - 1) as f32;
    let i = (c as usize).min(NEON.len() - 2);
    let f = c - i as f32;
    mix(NEON[i], NEON[i + 1], f * f * (3.0 - 2.0 * f))
}

/// The big waveform. Kept true: how far the ribbons spread is the sound's
/// loudness (smoothed to the screen, never meaningfully above it), silence
/// pulls everything onto one thin line, and the colour leans on how bright
/// the sound is (hiss and s's toward cyan) as it sweeps along the time.
/// Everything else is light: five ribbons of fine threads twisting through
/// that envelope, their edges glowing hardest, a bloom and a coloured haze.
fn neon(p: &Params<'_>) -> Image {
    let (w, h) = (p.width.max(2), p.height.max(2));
    let s = p.scale.max(0.5);
    let cy = h as f32 / 2.0;
    let (amp, _peak, bright, loudness) = columns(p, w);
    let wf = w as f32;
    let r = |div: f32| ((wf / div) as usize).max(1);

    // The envelope: true at screen scale, then smoothed, but never above
    // the truth by more than 2 px; silence is a thin line.
    let truth: Vec<f32> = smooth(&amp, r(260.0)).iter().map(|a| h as f32 * 0.42 * a.clamp(0.0, 1.0)).collect();
    let env: Vec<f32> = smooth(&truth, r(90.0)).iter().zip(&truth).map(|(sm, t)| sm.min(t + 2.0 * s).max(1.5 * s)).collect();
    // The colour: mostly a sweep along the whole recording, leaning on the
    // sound's brightness.
    let bright_s = smooth(&bright, r(18.0));
    let hue: Vec<f32> = (0..w)
        .map(|x| {
            let u = ((p.from + (p.to - p.from) * x as f64 / wf as f64) / p.to.max(1e-6)) as f32;
            0.3 * (bright_s[x] * 1.2 - 0.05).clamp(0.0, 1.0) + 0.7 * u
        })
        .collect();
    // How the ribbons twist: faster where the sound is noisy; drifting
    // slowly with time (faster while playing).
    let period = (h as f32).clamp(200.0 * s, 480.0 * s);
    let noisy = smooth(&bright, r(40.0));
    let liveliness = 0.6 + 0.8 * p.energy;
    let mut base = vec![0.0f32; w];
    let mut acc_phase = -p.t * 0.35 * liveliness;
    for x in 0..w {
        acc_phase += TAU / period * (0.6 + 0.8 * noisy[x]);
        base[x] = acc_phase;
    }

    const RIBBONS: usize = 5;
    let threads = ((h as f32 / s / 12.0) as usize).clamp(8, 30);
    let line = Falloff::new(0.6 * s, 2.4 * s);
    // Brighter than the prototype it came from.
    let boost = 1.35;

    // Each worker draws its own columns: the threads into `fine`, the
    // ribbons' edges into `edges` (they get a bloom of their own).
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4);
    let chunk = w.div_ceil(workers);
    let parts: Vec<(usize, Vec<[f32; 3]>, Vec<[f32; 3]>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|n| {
                let (x0, x1) = (n * chunk, ((n + 1) * chunk).min(w));
                let (env, hue, base, loudness, line) = (&env, &hue, &base, &loudness, &line);
                scope.spawn(move || {
                    let sw = x1.saturating_sub(x0);
                    let mut fine = vec![[0.0f32; 3]; sw * h];
                    let mut edges = vec![[0.0f32; 3]; sw * h];
                    // A ribbon's two edges (-1..1) at column x.
                    let ribbon = |r: usize, x: usize| {
                        let (rf, b) = (r as f32, base[x]);
                        let a = 1.0 + 0.37 * rf;
                        let o = 1.7 * rf;
                        let centre = 0.42 * (b * a * 0.7 + o).sin() + 0.12 * (b * 2.3 + o * 1.3).sin();
                        let half = 0.5 * (b * a + o + 1.1 + 0.6 * (b * 0.21 + rf).sin()).sin();
                        ((centre + half).clamp(-1.0, 1.0), (centre - half).clamp(-1.0, 1.0))
                    };
                    for x in x0..x1 {
                        let xf = x as f32;
                        let gain = boost * (0.55 + 0.9 * loudness[x]);
                        for r in 0..RIBBONS {
                            let (e1, e2) = ribbon(r, x);
                            let (p1, p2) = if x == 0 { (e1, e2) } else { ribbon(r, x - 1) };
                            // Where it twists (the edges cross) it glows.
                            let fold = (1.0 - (e1 - e2).abs() / 0.22).clamp(0.0, 1.0);
                            let c = neon_colour(hue[x] + 0.06 * (r as f32 - RIBBONS as f32 / 2.0) / RIBBONS as f32 + 0.08 * fold);
                            let (a, pa) = (env[x], env[x.saturating_sub(1)]);
                            for k in 0..threads {
                                let t = k as f32 / (threads - 1) as f32;
                                let y = cy - a * (e1 + (e2 - e1) * t);
                                let y0 = cy - pa * (p1 + (p2 - p1) * t);
                                let edge = k == 0 || k == threads - 1;
                                let dots = 0.55 + 0.45 * (TAU * xf / (2.6 * s) + 1.9 * k as f32).cos();
                                let g = if edge { 0.34 } else { 0.12 * dots } * gain * (1.0 + 0.8 * fold);
                                let buf = if edge { &mut edges } else { &mut fine };
                                let (lo, hi) = (y0.min(y), y0.max(y));
                                // A steep run spreads its light over its length.
                                let spread = 1.0 / (1.0 + (hi - lo) / (1.2 * s)).sqrt();
                                let top = (lo - line.reach()).max(0.0) as usize;
                                let bottom = ((hi + line.reach()) as usize).min(h - 1);
                                for py in top..=bottom {
                                    let yf = py as f32 + 0.5;
                                    let d = if yf < lo { lo - yf } else if yf > hi { yf - hi } else { 0.0 };
                                    let k = line.at(d) * g * spread;
                                    if k > 0.0005 {
                                        let px = &mut buf[py * sw + (x - x0)];
                                        for ch in 0..3 {
                                            px[ch] += c[ch] * k;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    (x0, fine, edges)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut img = vec![[0.0f32; 3]; w * h];
    let mut edges = vec![[0.0f32; 3]; w * h];
    for (x0, fine, e) in parts {
        let sw = fine.len() / h;
        for y in 0..h {
            img[y * w + x0..y * w + x0 + sw].copy_from_slice(&fine[y * sw..(y + 1) * sw]);
            edges[y * w + x0..y * w + x0 + sw].copy_from_slice(&e[y * sw..(y + 1) * sw]);
        }
    }

    // The edges glow hardest: their own bloom.
    let (small, sw, sh) = shrink(&edges, w, h, 2);
    let e_glow = blur(&small, sw, sh, 1.5 * s);
    let ex = Stretch::new(w, sw, 2);
    let ey = Stretch::new(h, sh, 2);
    par_rows(&mut img, w, h, |y, row| {
        for (x, px) in row.iter_mut().enumerate() {
            let g = ex.sample(&ey, &e_glow, sw, x, y);
            let e = edges[y * w + x];
            for ch in 0..3 {
                px[ch] += e[ch] + 2.4 * g[ch];
            }
        }
    });
    // A fine line along the middle, so silence still reads.
    for x in 0..w {
        let c = neon_colour(hue[x]);
        for dy in -3i32..=3 {
            let y = cy as i32 + dy;
            if y >= 0 && (y as usize) < h {
                let k = (-((y as f32 + 0.5 - cy) / (0.9 * s)).powi(2)).exp() * 0.4 * boost;
                for ch in 0..3 {
                    img[y as usize * w + x][ch] += c[ch] * k;
                }
            }
        }
    }
    // Outside the cut: a grey ghost.
    let cut_a = ((p.cut.0 - p.from) / (p.to - p.from) * wf as f64) as f32;
    let cut_b = ((p.cut.1 - p.from) / (p.to - p.from) * wf as f64) as f32;
    for y in 0..h {
        for x in 0..w {
            let xf = x as f32;
            if xf < cut_a || xf > cut_b {
                let px = &mut img[y * w + x];
                let g = (px[0] + px[1] + px[2]) / 3.0 * 0.18;
                *px = [g; 3];
            }
        }
    }
    // The playhead: a thin beam, and a flare where it crosses the middle.
    if let Some(at) = p.playhead.filter(|at| *at >= p.from && *at <= p.to) {
        let px = ((at - p.from) / (p.to - p.from) * wf as f64) as f32;
        let x = px as i32;
        for y in 0..h {
            for xi in x - 1..=x + 1 {
                if xi >= 0 && (xi as usize) < w {
                    let v = &mut img[y * w + xi as usize];
                    for ch in 0..3 {
                        v[ch] += 0.25;
                    }
                }
            }
        }
        let reach = (15.0 * s) as i32;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let (xi, yi) = (x + dx, cy as i32 + dy);
                if xi >= 0 && yi >= 0 && (xi as usize) < w && (yi as usize) < h {
                    let k = 3.0 * (-(dx as f32 / (5.0 * s)).powi(2) - (dy as f32 / (5.0 * s)).powi(2)).exp();
                    let v = &mut img[yi as usize * w + xi as usize];
                    for ch in 0..3 {
                        v[ch] += k;
                    }
                }
            }
        }
    }
    // Light: a tight and a wide bloom, and a coloured haze round it all,
    // added up small and stretched back once.
    let (small, sw, sh) = shrink(&img, w, h, 4);
    let tight = blur(&small, sw, sh, 1.5 * s / 4.0);
    let wide = blur(&small, sw, sh, 7.0 * s / 4.0);
    let (tiny, tw, th) = shrink(&small, sw, sh, 4);
    let haze = blur(&tiny, tw, th, 3.0 * s / 4.0);
    let (hx, hy) = (Stretch::new(sw, tw, 4), Stretch::new(sh, th, 4));
    let mut glow = vec![[0.0f32; 3]; sw * sh];
    for y in 0..sh {
        for x in 0..sw {
            let hz = hx.sample(&hy, &haze, tw, x, y);
            let (t, wd) = (tight[y * sw + x], wide[y * sw + x]);
            glow[y * sw + x] = std::array::from_fn(|ch| t[ch] + 1.4 * wd[ch] + 0.6 * hz[ch]);
        }
    }
    let (gx, gy) = (Stretch::new(w, sw, 4), Stretch::new(h, sh, 4));
    let mut bgra = vec![0u8; w * h * 4];
    let opacity = p.opacity;
    let rows = h.div_ceil(4).max(1);
    std::thread::scope(|scope| {
        for (n, out) in bgra.chunks_mut(rows * w * 4).enumerate() {
            let (img, glow, gx, gy) = (&img, &glow, &gx, &gy);
            scope.spawn(move || {
                for (i, o) in out.chunks_exact_mut(4).enumerate() {
                    let at = n * rows * w + i;
                    let (x, y) = (at % w, at / w);
                    let g = gx.sample(gy, glow, sw, x, y);
                    let c: [f32; 3] = std::array::from_fn(|ch| img[at][ch] + g[ch]);
                    // Tone: soft-clip the light; where it piles up, burn
                    // toward white.
                    let l = c[0].max(c[1]).max(c[2]) + 1e-6;
                    let lit = 1.0 - (-1.3 * l).exp();
                    let white = ((l - 2.0) / 4.0).clamp(0.0, 1.0).powf(1.3);
                    let v = c.map(|v| v * lit / l * (1.0 - 0.8 * white) + 0.8 * white * lit);
                    let a = v[0].max(v[1]).max(v[2]).min(1.0) * opacity;
                    if a > 0.002 {
                        let k = opacity / a;
                        o[0] = to_byte(v[2] * k);
                        o[1] = to_byte(v[1] * k);
                        o[2] = to_byte(v[0] * k);
                        o[3] = to_byte(a);
                    }
                }
            });
        }
    });
    Image { width: w, height: h, bgra }
}

/// `img` shrunk `down` times (each block's average).
fn shrink(img: &[[f32; 3]], w: usize, h: usize, down: usize) -> (Vec<[f32; 3]>, usize, usize) {
    let (sw, sh) = ((w / down).max(1), (h / down).max(1));
    let mut small = vec![[0.0f32; 3]; sw * sh];
    for y in 0..(sh * down).min(h) {
        let row = &mut small[(y / down) * sw..(y / down + 1) * sw];
        for x in 0..(sw * down).min(w) {
            let v = img[y * w + x];
            let px = &mut row[x / down];
            for ch in 0..3 {
                px[ch] += v[ch];
            }
        }
    }
    let n = (down * down) as f32;
    for px in &mut small {
        *px = px.map(|v| v / n);
    }
    (small, sw, sh)
}

/// A gaussian blur (`sigma` in this image's own pixels), across then down.
fn blur(img: &[[f32; 3]], w: usize, h: usize, sigma: f32) -> Vec<[f32; 3]> {
    let sg = sigma.max(0.3);
    let reach = (sg * 3.0).ceil() as i32;
    let kernel: Vec<f32> = {
        let k: Vec<f32> = (-reach..=reach).map(|i| (-(i as f32 / sg).powi(2) / 2.0).exp()).collect();
        let total: f32 = k.iter().sum();
        k.iter().map(|v| v / total).collect()
    };
    let pass = |src: &[[f32; 3]], horizontal: bool| -> Vec<[f32; 3]> {
        let mut out = vec![[0.0f32; 3]; w * h];
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0.0f32; 3];
                for (j, k) in kernel.iter().enumerate() {
                    let d = j as i32 - reach;
                    let (xx, yy) = if horizontal {
                        ((x as i32 + d).clamp(0, w as i32 - 1) as usize, y)
                    } else {
                        (x, (y as i32 + d).clamp(0, h as i32 - 1) as usize)
                    };
                    let v = src[yy * w + xx];
                    for ch in 0..3 {
                        sum[ch] += v[ch] * k;
                    }
                }
                out[y * w + x] = sum;
            }
        }
        out
    };
    pass(&pass(img, true), false)
}

/// Stretching a small image back up, along one axis: for each full-size
/// pixel, the two small pixels either side and how far between.
struct Stretch(Vec<(usize, usize, f32)>);

impl Stretch {
    fn new(full: usize, small: usize, down: usize) -> Self {
        Self(
            (0..full)
                .map(|i| {
                    let f = ((i as f32 + 0.5) / down as f32 - 0.5).clamp(0.0, (small - 1) as f32);
                    let i0 = f as usize;
                    (i0, (i0 + 1).min(small - 1), f - i0 as f32)
                })
                .collect(),
        )
    }

    /// The small image `img` (`sw` wide) at full-size pixel (x, y); `self`
    /// is the across stretch, `ys` the down one.
    fn sample(&self, ys: &Stretch, img: &[[f32; 3]], sw: usize, x: usize, y: usize) -> [f32; 3] {
        let (x0, x1, tx) = self.0[x];
        let (y0, y1, ty) = ys.0[y];
        let (a, b, c, d) = (img[y0 * sw + x0], img[y0 * sw + x1], img[y1 * sw + x0], img[y1 * sw + x1]);
        std::array::from_fn(|ch| {
            let top = a[ch] + (b[ch] - a[ch]) * tx;
            let bottom = c[ch] + (d[ch] - c[ch]) * tx;
            top + (bottom - top) * ty
        })
    }
}

/// Runs `f` on each row of `img`, a few rows to a thread.
fn par_rows(img: &mut [[f32; 3]], w: usize, h: usize, f: impl Fn(usize, &mut [[f32; 3]]) + Sync) {
    let rows = h.div_ceil(4).max(1);
    std::thread::scope(|scope| {
        for (n, chunk) in img.chunks_mut(rows * w).enumerate() {
            let f = &f;
            scope.spawn(move || {
                for (r, row) in chunk.chunks_mut(w).enumerate() {
                    f(n * rows + r, row);
                }
            });
        }
    });
}

/// One thread's columns of the light buffer; writes outside them are dropped.
struct Slice<'a> {
    acc: &'a mut [[f32; 3]],
    x0: usize,
    w: usize,
    h: usize,
}

impl Slice<'_> {
    fn add(&mut self, x: i32, y: i32, c: [f32; 3], k: f32) {
        let sx = x - self.x0 as i32;
        if sx < 0 || y < 0 || sx >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let px = &mut self.acc[y as usize * self.w + sx as usize];
        px[0] += c[0] * k;
        px[1] += c[1] * k;
        px[2] += c[2] * k;
    }

    /// A vertical run of light in column `x`, from `y0` to `y1`.
    fn column(&mut self, x: usize, y0: f32, y1: f32, falloffs: &[(&Falloff, f32)], c: [f32; 3]) {
        let reach = falloffs.iter().map(|(f, _)| f.reach()).fold(0.0, f32::max);
        let top = (y0 - reach).max(0.0) as usize;
        let bottom = ((y1 + reach) as usize).min(self.h - 1);
        let sx = x - self.x0;
        for y in top..=bottom {
            let yf = y as f32 + 0.5;
            let d = if yf < y0 { y0 - yf } else if yf > y1 { yf - y1 } else { 0.0 };
            let k: f32 = falloffs.iter().map(|(f, wgt)| f.at(d) * wgt).sum();
            if k > 0.0005 {
                let px = &mut self.acc[y * self.w + sx];
                px[0] += c[0] * k;
                px[1] += c[1] * k;
                px[2] += c[2] * k;
            }
        }
    }

    fn dot(&mut self, x: f32, y: f32, r: f32, k: f32, c: [f32; 3]) {
        let reach = (r * 3.0).ceil() as i32;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let d2 = (dx * dx + dy * dy) as f32 / (r * r);
                self.add(x as i32 + dx, y as i32 + dy, c, k * (-d2).exp());
            }
        }
    }

    /// A four-pointed flare.
    fn star(&mut self, x: f32, y: f32, size: f32, k: f32, c: [f32; 3]) {
        let n = size.ceil() as i32 * 3;
        for d in -n..=n {
            let fade = (-(d as f32 / size).powi(2)).exp() * k;
            self.add(x as i32 + d, y as i32, c, fade);
            self.add(x as i32, y as i32 + d / 2, c, fade * 0.6);
        }
        self.dot(x, y, size * 0.12 + 0.8, k * 1.2, rgb(1.0, 1.0, 1.0));
    }
}

/// Per column: amplitude (0..1, scaled to the loud parts), peak, brightness
/// and loudness (amplitude, eased).
fn columns(p: &Params<'_>, w: usize) -> (Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>) {
    let bins = p.env.bins.lock().unwrap();
    // Scale to the recording's own loud parts (its 97th percentile).
    let norm = {
        let mut r: Vec<f32> = bins.iter().map(|b| b.rms).collect();
        r.sort_by(|a, b| a.total_cmp(b));
        r.get(r.len() * 97 / 100).copied().unwrap_or(0.1).max(0.01)
    };
    let pnorm = {
        let mut r: Vec<f32> = bins.iter().map(|b| b.peak).collect();
        r.sort_by(|a, b| a.total_cmp(b));
        r.get(r.len() * 99 / 100).copied().unwrap_or(0.1).max(0.01)
    };
    let mut amp = vec![0.0; w];
    let mut peak = vec![0.0; w];
    let mut bright = vec![0.0; w];
    let spb = p.env.secs_per_bin;
    for x in 0..w {
        let t0 = p.from + (p.to - p.from) * x as f64 / w as f64;
        let t1 = p.from + (p.to - p.from) * (x + 1) as f64 / w as f64;
        let (i0, i1) = ((t0 / spb) as usize, ((t1 / spb) as usize).max((t0 / spb) as usize + 1));
        let slice = &bins[i0.min(bins.len())..i1.min(bins.len())];
        if slice.is_empty() {
            continue;
        }
        let n = slice.len() as f32;
        amp[x] = (slice.iter().map(|b| b.rms).sum::<f32>() / n / norm).min(1.2).powf(0.8);
        peak[x] = (slice.iter().fold(0.0f32, |m, b| m.max(b.peak)) / pnorm).min(1.0);
        bright[x] = ((slice.iter().map(|b| b.bright).sum::<f32>() / n - 0.03) / 0.25).clamp(0.0, 1.0);
    }
    let loudness = smooth(&amp, 2).iter().map(|a| a.min(1.0)).collect();
    (amp, peak, smooth(&bright, 3), loudness)
}

fn smooth(v: &[f32], r: usize) -> Vec<f32> {
    let n = v.len();
    let mut prefix = vec![0.0f32; n + 1];
    for i in 0..n {
        prefix[i + 1] = prefix[i] + v[i];
    }
    (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(r), (i + r + 1).min(n));
            (prefix[b] - prefix[a]) / (b - a) as f32
        })
        .collect()
}




fn rgb(r: f32, g: f32, b: f32) -> [f32; 3] {
    [r, g, b]
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// A strand's own shade: a small turn of the colour.
fn shift(c: [f32; 3], k: f32) -> [f32; 3] {
    let f = 0.12 * (k * 2.4).sin();
    [c[0] * (1.0 + f), c[1], c[2] * (1.0 - f)]
}

fn hash(seed: f32) -> f32 {
    ((seed * 12.9898).sin() * 43_758.547).fract().abs()
}

fn to_byte(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// For trying looks: the waveform of `input` over a dark background.
pub fn write_png(input: &str, out: &str, width: usize, height: usize, playhead: f64, t: f32) -> anyhow::Result<()> {
    let probe = crate::media::probe(std::path::Path::new(input))?;
    let env = Envelope::start(PathBuf::from(input), probe.duration);
    while !env.done.load(Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let started = std::time::Instant::now();
    let img = render(&Params {
        width,
        height,
        env: &env,
        from: 0.0,
        to: probe.duration,
        t,
        energy: 0.5,
        playhead: Some(playhead),
        cut: (probe.duration * 0.08, probe.duration * 0.9),
        scale: 1.0,
        opacity: 1.0,
    });
    eprintln!("rendered {width}x{height} in {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
    let mut png = image::RgbImage::new(width as u32, height as u32);
    for (i, px) in png.pixels_mut().enumerate() {
        let o = i * 4;
        let a = img.bgra[o + 3] as f32 / 255.0;
        let bg = [6.0, 5.0, 14.0];
        *px = image::Rgb(std::array::from_fn(|ch| {
            let c = img.bgra[o + 2 - ch] as f32;
            (bg[ch] * (1.0 - a) + c * a) as u8
        }));
    }
    png.save(out)?;
    Ok(())
}
