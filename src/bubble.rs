//! The soap bubble: a little software "shader". Every frame each pixel of the
//! bubble is worked out on the CPU and handed to the GPU as an image. The
//! bubble is only about 120 px across, so this takes well under a
//! millisecond.
//!
//! What makes it look like a bubble:
//! * Thin-film colour. The soap film is a few hundred nanometres thick, and
//!   light reflected off its front and back interferes. Each of red, green
//!   and blue is brightened or cancelled depending on the thickness, which
//!   gives the swirling rainbow. The thickness flows slowly (faster when you
//!   speak), and the film is thicker at the bottom, where soap drains.
//! * Fresnel. A film reflects far more light at a glancing angle, so the
//!   middle is nearly clear and the colour gathers towards the rim.
//! * Reflections of a bright window: a soft crescent on one side, and two
//!   sharp highlights.
//! * Little bubbles rising inside.
//!
//! The outline is the same audio-rippled edge the neon ring used.

use std::f32::consts::TAU;

pub const BANDS: usize = 6;

pub struct Params<'a> {
    /// Radius in device pixels.
    pub radius: f32,
    /// Squash (a resting droplet is wider than tall).
    pub sx: f32,
    pub sy: f32,
    pub t: f32,
    /// Advances with time, faster while there's sound: drives the swirl and
    /// the rising bubbles.
    pub flow: f32,
    /// 0..1, how loud.
    pub level: f32,
    pub levels: [f32; BANDS],
    /// The voice's hue (red for the bot, green for you), mixed in lightly.
    pub hue: f32,
    /// 0..1: how strongly the hue tints the film.
    pub tint: f32,
    /// 0..1, faded overall (asleep, menu open).
    pub opacity: f32,
    /// 0: a soap bubble (the live bubble). 1: nearly clear glass with a faint
    /// shimmer at the rim (Desk's documents): the film paler and drawn in to
    /// the edge, the middle clearer, fewer bubbles inside.
    pub glass: f32,
    /// 0..1: how full of glowing liquid (a job's progress); 0 = empty.
    pub fill: f32,
    /// A picture seen through the bubble (the file it holds), magnified a
    /// little like a lens, and how strongly (0..1).
    pub inside: Option<(&'a crate::frames::Picture, f32)>,
    /// Some(n): instead of the drifting decoration, `n` larger bubbles
    /// slowly circling inside, one per thing being done (see `mark`).
    pub marks: Option<usize>,
}

/// An image of the bubble, centred: `side` × `side` pixels, BGRA, straight
/// (not premultiplied) alpha, as gpui wants.
pub struct Image {
    pub side: usize,
    pub bgra: Vec<u8>,
}

const EDGE_STEPS: usize = 256;
const INNER_BUBBLES: usize = 9;

/// Light-ish wavelengths for red, green and blue, in nanometres.
const WAVELENGTHS: [f32; 3] = [640.0, 530.0, 455.0];
const SOAP_INDEX: f32 = 1.33;

pub fn render(p: &Params<'_>) -> Image {
    let r = p.radius.max(1.0);
    let reach = 1.25 * p.sx.max(p.sy);
    let side = ((2.0 * r * reach).ceil() as usize + 4).max(4);
    let half = side as f32 / 2.0;
    let mut bgra = vec![0u8; side * side * 4];

    // The rippled edge, as a radius (1 = round) per angle.
    let edge: Vec<f32> = (0..=EDGE_STEPS)
        .map(|k| ring_radius(1.0, &p.levels, k as f32 / EDGE_STEPS as f32 * TAU, p.t))
        .collect();
    let edge_at = |u: f32, v: f32| {
        let a = v.atan2(u).rem_euclid(TAU) / TAU * EDGE_STEPS as f32;
        let i = (a as usize).min(EDGE_STEPS - 1);
        let f = a - i as f32;
        edge[i] + (edge[i + 1] - edge[i]) * f
    };

    let tint = hsl_to_rgb(p.hue, 0.85, 0.6);
    let bubbles = match p.marks {
        Some(n) => (0..n)
            .map(|i| {
                let (x, y, r) = mark(i, n, p.flow);
                Inner { x, y, r, hue: hash(i as f32 * 3.3 + 0.4), alpha: 0.95 }
            })
            .collect(),
        None => inner_bubbles(p.flow),
    };
    // Two window highlights, as light directions.
    let key = normalize([-0.42, -0.55, 0.72]);
    let fill = normalize([0.55, 0.50, 0.67]);
    let swirl_amp = 70.0 * (1.0 + 1.2 * p.level);

    for j in 0..side {
        let py = j as f32 + 0.5 - half;
        let v = py / (r * p.sy);
        for i in 0..side {
            let px = i as f32 + 0.5 - half;
            let u = px / (r * p.sx);
            let e = edge_at(u, v);
            let d = (u * u + v * v).sqrt() / e;
            // Antialiased edge, about one pixel wide.
            let cover = ((1.0 - d) * r * e + 0.5).clamp(0.0, 1.0);
            if cover <= 0.0 {
                continue;
            }
            let nd = d.min(1.0);
            let (nx, ny) = (u / e, v / e);
            let z = (1.0 - nd * nd).max(0.0).sqrt();

            // --- the film's thickness, flowing ---
            let a = 1.3 * nd * nd + 0.22 * p.flow;
            let (sa, ca) = a.sin_cos();
            let (qx, qy) = (nx * ca - ny * sa, nx * sa + ny * ca);
            let swirl = (2.2 * qx + 0.7 * p.flow).sin()
                + (2.6 * qy - 0.5 * p.flow + 1.3).sin()
                + 0.5 * (4.1 * (qx + qy) + 1.1 * p.flow).sin();
            let thickness = 430.0 + swirl_amp * swirl + 170.0 * ny;
            // Light bends into the film: the path through it is a bit shorter
            // at a glancing angle.
            let sin_t = nd / SOAP_INDEX;
            let path = 2.0 * SOAP_INDEX * thickness * (1.0 - sin_t * sin_t).sqrt();
            let mut film = [0.0f32; 3];
            for (c, wl) in film.iter_mut().zip(WAVELENGTHS) {
                *c = 0.5 + 0.5 * (TAU * path / wl).cos();
            }
            // A touch more saturation, then the voice's tint.
            let grey = (film[0] + film[1] + film[2]) / 3.0;
            for (c, t) in film.iter_mut().zip(tint) {
                // Pastel, like real soap film: lifted towards white.
                let s = (grey + (*c - grey) * (1.1 - 0.85 * p.glass)).clamp(0.0, 1.0);
                let s = (0.2 + 0.45 * p.glass) + (0.8 - 0.45 * p.glass) * s;
                *c = s * (1.0 - p.tint) + t * p.tint * (0.4 + 0.6 * s);
            }

            // --- how much of it we see ---
            // Glass keeps its colour tight to the rim.
            let fresnel = (1.0 - z).powf(1.4 + 1.8 * p.glass);
            // A soft crescent: the window reflected in the left-hand rim.
            // Its inner edge is a circle offset to the right, which makes the
            // crescent shape.
            let inner = ((nx - 0.28).powi(2) + (ny + 0.05).powi(2)).sqrt();
            let crescent = smoothstep(0.62, 0.8, inner) * smoothstep(0.98, 0.88, nd) * smoothstep(-0.1, 0.5, -nx);
            // ... and a fainter one, opposite.
            let back = 0.45 * smoothstep(0.7, 0.97, nd) * smoothstep(0.2, 0.8, 0.8 * nx + 0.45 * ny);
            let spec = dot([nx, ny, z], key).max(0.0).powf(90.0) + 0.6 * dot([nx, ny, z], fill).max(0.0).powf(260.0);
            // A crisp line right at the rim.
            let line = (-((1.0 - d).max(0.0) * r * e / 1.6).powi(2)).exp();

            let glow = 0.5 + 0.65 * fresnel + 0.35 * (crescent + back);
            let mut rgb = [0.0f32; 3];
            for (o, c) in rgb.iter_mut().zip(film) {
                // Reflections in glass are white, not film-coloured.
                let reflect = (0.4 + 0.6 * c) * (1.0 - p.glass) + 0.95 * p.glass;
                *o = c * glow + 0.45 * (crescent + back) * reflect + spec + 0.35 * line;
            }
            let film_alpha = (0.05 + 0.85 * fresnel) * (1.0 - 0.6 * p.glass);
            let mut alpha =
                film_alpha + 0.45 * (crescent + back) * (1.0 - 0.75 * p.glass) + spec + 0.5 * line;

            // --- little bubbles rising inside ---
            for b in &bubbles {
                let (dx, dy) = ((nx - b.x) / b.r, (ny - b.y) / b.r);
                let dd = (dx * dx + dy * dy).sqrt();
                if dd > 1.15 || b.alpha <= 0.0 {
                    continue;
                }
                let rim = smoothstep(0.55, 1.0, dd) * (1.0 - smoothstep(1.0, 1.15, dd));
                let hl = (1.0 - ((dx + 0.38).powi(2) + (dy + 0.42).powi(2)).sqrt() / 0.28).max(0.0);
                let hue = b.hue + 0.15 * dy;
                let c = hsl_to_rgb(hue, 0.9, 0.7);
                let fade = 1.0 - 0.75 * p.glass;
                let k = b.alpha * fade * (0.75 * rim);
                for (o, c) in rgb.iter_mut().zip(c) {
                    *o += k * c + b.alpha * fade * hl;
                }
                alpha += k + b.alpha * fade * hl;
            }

            // --- progress: glowing liquid behind the film ---
            if p.fill > 0.0 {
                let surface = 1.0 - 2.0 * p.fill.min(1.0)
                    + 0.035 * (5.0 * nx + 2.3 * p.t).sin()
                    + 0.02 * (9.0 * nx - 3.1 * p.t).sin();
                let below = smoothstep(surface - 0.02, surface + 0.02, ny);
                let meniscus = (-((ny - surface) / 0.025).powi(2)).exp();
                if below > 0.0 || meniscus > 0.01 {
                    let depth = (ny - surface).max(0.0);
                    let lc = hsl_to_rgb(p.hue + 0.06 * ny + 0.03 * (3.0 * nx + p.flow).sin(), 0.85, 0.5 + 0.12 * (1.0 - depth));
                    let la = below * (0.42 + 0.3 * (1.0 - z)) + 0.6 * meniscus;
                    let lc = lc.map(|c| c + 0.7 * meniscus);
                    let a = alpha.clamp(0.0, 1.0);
                    let out = a + la * (1.0 - a);
                    if out > 0.0 {
                        for (o, l) in rgb.iter_mut().zip(lc) {
                            *o = (*o * a + l * la * (1.0 - a)) / out;
                        }
                    }
                    alpha = out;
                }
            }

            // --- the picture inside, behind everything ---
            if let Some((pic, strength)) = p.inside
                && strength > 0.0
            {
                // A lens: the middle magnified, the rim drawn in; each colour
                // bent a touch differently, for a rainbow fringe at the edge.
                let half = pic.w.min(pic.h) as f32 / 2.0;
                let mut pc = [0.0f32; 3];
                for (c, o) in pc.iter_mut().enumerate() {
                    let k = (0.72 + 0.3 * nd * nd) * (1.0 + 0.018 * (c as f32 - 1.0) * nd * nd);
                    let sx = pic.w as f32 / 2.0 + nx * k * half;
                    let sy = pic.h as f32 / 2.0 + ny * k * half;
                    *o = pic.sample(sx, sy)[c];
                }
                let pa = strength * (1.0 - 0.75 * fresnel) * (1.0 - smoothstep(0.86, 1.0, nd));
                let a = alpha.clamp(0.0, 1.0);
                let out = a + pa * (1.0 - a);
                if out > 0.0 {
                    for (o, c) in rgb.iter_mut().zip(pc) {
                        *o = (*o * a + c * pa * (1.0 - a)) / out;
                    }
                }
                alpha = out;
            }

            let alpha = (alpha.clamp(0.0, 1.0) * cover * p.opacity).clamp(0.0, 1.0);
            let o = (j * side + i) * 4;
            // Colours are worked out for full opacity; keep them in range.
            bgra[o] = to_byte(rgb[2]);
            bgra[o + 1] = to_byte(rgb[1]);
            bgra[o + 2] = to_byte(rgb[0]);
            bgra[o + 3] = to_byte(alpha);
        }
    }
    Image { side, bgra }
}

struct Inner {
    x: f32,
    y: f32,
    r: f32,
    hue: f32,
    alpha: f32,
}

/// Where the `i`th of `n` marks is: (x, y, radius), in units of the big
/// bubble's radius from its centre (y down). They circle slowly in the lower
/// half, clear of the rim and the highlight.
pub fn mark(i: usize, n: usize, flow: f32) -> (f32, f32, f32) {
    let n = n.max(1) as f32;
    let fi = i as f32;
    let r = if n > 4.0 { 0.13 } else { 0.16 };
    // Spread round a ring, turning slowly, each bobbing a little.
    let a = std::f32::consts::TAU * fi / n + 0.04 * flow + 0.6;
    let ring = if n <= 1.0 { 0.0 } else { 0.38 };
    let x = ring * a.cos() + 0.03 * (0.5 * flow + fi * 1.7).sin();
    let y = 0.12 + 0.75 * ring * a.sin() + 0.03 * (0.37 * flow + fi * 2.3).cos();
    (x, y, r)
}

/// Bubbles drifting up through the big one, each on its own loop.
fn inner_bubbles(flow: f32) -> Vec<Inner> {
    (0..INNER_BUBBLES)
        .map(|b| {
            let fb = b as f32;
            let speed = 0.05 + 0.05 * hash(fb * 4.1);
            let phase = (hash(fb * 7.3) + flow * speed).fract();
            let y = 0.75 - 1.5 * phase;
            let x = (hash(fb * 2.9) - 0.5) * 1.1 + 0.06 * (flow * 0.6 + fb).sin();
            let r = 0.035 + 0.065 * hash(fb * 5.7);
            // Fade in at the bottom, out at the top, and near the big rim.
            let life = smoothstep(0.0, 0.15, phase) * (1.0 - smoothstep(0.8, 1.0, phase));
            let room = 1.0 - smoothstep(0.62, 0.85, (x * x + y * y).sqrt() + r);
            Inner { x, y, r, hue: hash(fb * 3.3), alpha: 0.9 * life * room }
        })
        .collect()
}

fn hash(seed: f32) -> f32 {
    ((seed * 12.9898).sin() * 43_758.547).fract().abs()
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalize(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt();
    [a[0] / l, a[1] / l, a[2] / l]
}

fn to_byte(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    // Standard HSL: l - a * max(-1, min(k - 3, 9 - k, 1)), a = s * min(l, 1 - l).
    let h = h.rem_euclid(1.0);
    let a = s * l.min(1.0 - l);
    let f = |n: f32| {
        let k = (n + h * 12.0) % 12.0;
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [f(0.0), f(8.0), f(4.0)]
}

/// For trying looks without the app: draws the bubble over a dusky
/// background and writes it to a PNG. `level` 0..1, `hue` 0..1.
pub fn write_png(
    path: &str,
    level: f32,
    hue: f32,
    t: f32,
    glass: f32,
    tint: f32,
    fill: f32,
) -> anyhow::Result<()> {
    let p = Params {
        radius: 150.0,
        sx: 1.0,
        sy: 1.0,
        t,
        flow: t * (1.0 + 2.0 * level),
        level,
        // Speech is loudest in the low bands.
        levels: std::array::from_fn(|i| level * (1.0 - 0.13 * i as f32)),
        hue,
        tint,
        opacity: 1.0,
        glass,
        fill,
        inside: None,
        marks: None,
    };
    let img = render(&p);
    let side = img.side;
    let mut out = image::RgbImage::new(side as u32, side as u32);
    for (i, px) in out.pixels_mut().enumerate() {
        let (x, y) = ((i % side) as f32 / side as f32, (i / side) as f32 / side as f32);
        // A dark plum-to-blue background, a bit like a desktop.
        // Glass is previewed on Desk's near-black page.
        let bg = if glass > 0.0 {
            [0.043, 0.043, 0.050]
        } else {
            [0.12 + 0.25 * x, 0.06 + 0.05 * y, 0.22 + 0.15 * (1.0 - x)]
        };
        let o = i * 4;
        let a = img.bgra[o + 3] as f32 / 255.0;
        let c = [img.bgra[o + 2], img.bgra[o + 1], img.bgra[o]].map(|c| c as f32 / 255.0);
        *px = image::Rgb(std::array::from_fn(|k| to_byte(bg[k] * (1.0 - a) + c[k] * a)));
    }
    out.save(path)?;
    Ok(())
}

/// The app's icon: the bubble, a little alive, on nothing, `side` pixels.
pub fn write_icon(path: &str, side: u32) -> anyhow::Result<()> {
    // Rendered big then shrunk, so the rim stays smooth at any size.
    let big = 1024.0;
    let p = Params {
        radius: big / 2.0 / 1.25 - 2.0,
        sx: 1.0,
        sy: 1.0,
        t: 2.0,
        flow: 2.6,
        level: 0.15,
        levels: std::array::from_fn(|i| 0.15 * (1.0 - 0.13 * i as f32)),
        hue: 0.62,
        tint: 0.25,
        opacity: 1.0,
        glass: 0.0,
        fill: 0.55,
        inside: None,
        marks: None,
    };
    let img = render(&p);
    let n = img.side as u32;
    let mut out = image::RgbaImage::new(n, n);
    for (i, px) in out.pixels_mut().enumerate() {
        let o = i * 4;
        *px = image::Rgba([img.bgra[o + 2], img.bgra[o + 1], img.bgra[o], img.bgra[o + 3]]);
    }
    image::imageops::resize(&out, side, side, image::imageops::FilterType::Lanczos3).save(path)?;
    Ok(())
}

/// The bubble's rippled outline, as a radius per angle (copied from Dictate's
/// visualizer): each band of "sound" adds a slow wave round the rim.
pub fn ring_radius(base: f32, levels: &[f32; BANDS], theta: f32, t: f32) -> f32 {
    let mut r = 1.0;
    for (i, level) in levels.iter().enumerate() {
        let k = (i + 2) as f32;
        let dir = if i % 2 == 0 { 1.0 } else { -1.0 };
        let phase = t * (0.4 + 0.25 * i as f32) * dir + i as f32 * 1.3;
        let amp = 0.010 + 0.16 * level / (1.0 + 0.3 * i as f32);
        r += amp * (k * theta + phase).sin();
    }
    base * r
}
