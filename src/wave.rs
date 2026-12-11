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
        });
        let e = env.clone();
        std::thread::spawn(move || {
            let child = crate::hw::ffmpeg(true)
                .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-i"])
                .arg(&input)
                .args(["-vn", "-ac", "1", "-ar", &RATE.to_string(), "-f", "f32le", "pipe:1"])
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
            let mut buf = vec![0u8; per_bin * 4];
            let mut batch = Vec::new();
            while !e.stop.load(Ordering::Relaxed) {
                let mut filled = 0;
                while filled < buf.len() {
                    match out.read(&mut buf[filled..]) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => filled += n,
                    }
                }
                if filled < 4 {
                    break;
                }
                let samples: Vec<f32> =
                    buf[..filled / 4 * 4].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
                let n = samples.len() as f32;
                let rms = (samples.iter().map(|s| s * s).sum::<f32>() / n).sqrt();
                let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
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
            e.done.store(true, Ordering::Relaxed);
            child.kill().ok();
            child.wait().ok();
        });
        env
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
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

pub fn render(p: &Params<'_>) -> Image {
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
