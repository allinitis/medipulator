//! Stills from a file, through ffmpeg: the picture inside the bubble, the
//! trim filmstrip, and the before/after frames for comparing quality.

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};

/// How the theatre shows a frame, as the picture actions will make it:
/// Brighten's lift, Colour's grade, then turned.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Styling {
    pub turn: Option<crate::recipe::Turn>,
    pub look: Option<crate::recipe::Look>,
    pub grade: Option<crate::recipe::Grade>,
    /// The vignette's middle and reach, as parts of the frame (x, y, and
    /// the half diagonal in pixels over the frame's width): the reframed
    /// picture's, since the vignette comes after the crop.
    pub vignette_box: (f32, f32, f32, f32),
}

impl Styling {
    fn is_plain(&self) -> bool {
        self.turn.is_none() && self.look.is_none() && self.grade.is_none()
    }
}

/// The colour work of `Styling`, ready per pixel: as ffmpeg's filters do
/// it, in their order (eq on the brightness with the colour around it
/// scaled; exposure as a gain; the mixer's gains; the vignette's cos⁴).
struct Tone {
    look: Option<(Vec<f32>, f32)>,
    exposure: f32,
    eq: Option<(Vec<f32>, f32)>,
    gains: [f32; 3],
    vignette: Option<(f32, f32, f32, f32, f32)>,
    aspect: f32,
}

/// eq's curve on the brightness (0..255 in, 0..255 out).
fn eq_curve(contrast: f32, brightness: f32, gamma: f32) -> Vec<f32> {
    (0..256)
        .map(|i| {
            let v = (i as f32 / 255.0 - 0.5) * contrast + 0.5 + brightness;
            if v <= 0.0 { 0.0 } else { (v.powf(1.0 / gamma) * 255.0).min(255.0) }
        })
        .collect()
}

impl Tone {
    fn new(s: &Styling) -> Tone {
        let look = s.look.map(|l| (eq_curve(l.contrast, 0.0, l.gamma), l.saturation));
        let g = s.grade.unwrap_or_default();
        let eq = s.grade.map(|g| (eq_curve(g.contrast, g.brightness, g.gamma()), g.saturation));
        let (x, y, reach, aspect) = s.vignette_box;
        Tone {
            look,
            exposure: 2f32.powf(g.exposure),
            eq,
            gains: g.gains(),
            vignette: (g.vignette > 1e-3).then_some((x, y, reach, g.angle(), 0.0)),
            aspect,
        }
    }

    fn apply(&self, px: &mut [u8], fx: f32, fy: f32) {
        let mut c = [px[0] as f32, px[1] as f32, px[2] as f32];
        let lift = |c: &mut [f32; 3], curve: &[f32], sat: f32| {
            let luma = (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]).clamp(0.0, 255.0);
            let to = curve[luma as usize];
            for v in c.iter_mut() {
                *v = to + (*v - luma) * sat;
            }
        };
        if let Some((curve, sat)) = &self.look {
            lift(&mut c, curve, *sat);
        }
        if self.exposure != 1.0 {
            for v in c.iter_mut() {
                *v = (*v * self.exposure).clamp(0.0, 255.0);
            }
        }
        if let Some((curve, sat)) = &self.eq {
            lift(&mut c, curve, *sat);
        }
        for (v, g) in c.iter_mut().zip(self.gains) {
            *v *= g;
        }
        if let Some((x, y, reach, angle, _)) = self.vignette {
            // Distance from the middle, over the half diagonal (both in
            // widths of the frame, so circles stay round).
            let d = ((fx - x).powi(2) + ((fy - y) / self.aspect).powi(2)).sqrt() / reach;
            let k = if d >= 1.0 { 0.0 } else { (angle * d).cos().powi(4) };
            for v in c.iter_mut() {
                *v *= k;
            }
        }
        for (p, v) in px.iter_mut().zip(c) {
            *p = v.clamp(0.0, 255.0) as u8;
        }
    }
}

/// A decoded still, RGB, 8 bits a channel.
#[derive(Clone)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

impl Picture {
    /// For gpui: BGRA, straight alpha.
    pub fn render_image(&self) -> Arc<gpui::RenderImage> {
        let mut bgra = Vec::with_capacity(self.w * self.h * 4);
        for px in self.rgb.chunks_exact(3) {
            bgra.extend_from_slice(&[px[2], px[1], px[0], 255]);
        }
        let buffer = image::RgbaImage::from_raw(self.w as u32, self.h as u32, bgra).expect("picture size");
        Arc::new(gpui::RenderImage::new(vec![image::Frame::new(buffer)]))
    }

    /// For gpui, as it will be made (see `Styling`).
    pub fn render_styled(&self, style: &Styling) -> Arc<gpui::RenderImage> {
        if style.is_plain() {
            return self.render_image();
        }
        let (w, h, out) = self.styled_bgra(style);
        let buffer = image::RgbaImage::from_raw(w as u32, h as u32, out).expect("picture size");
        Arc::new(gpui::RenderImage::new(vec![image::Frame::new(buffer)]))
    }

    /// The pixels of `render_styled`, BGRA: (width, height, pixels). The
    /// colour is worked a band of rows per thread; then it's turned.
    pub fn styled_bgra(&self, style: &Styling) -> (usize, usize, Vec<u8>) {
        use crate::recipe::Turn;
        let (w, h) = (self.w, self.h);
        let mut rgb = self.rgb.clone();
        if style.look.is_some() || style.grade.is_some() {
            let tone = Tone::new(style);
            let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8);
            let rows = h.div_ceil(threads).max(1);
            std::thread::scope(|scope| {
                for (n, band) in rgb.chunks_mut(rows * w * 3).enumerate() {
                    let tone = &tone;
                    scope.spawn(move || {
                        for (r, row) in band.chunks_mut(w * 3).enumerate() {
                            let y = n * rows + r;
                            for (x, px) in row.chunks_exact_mut(3).enumerate() {
                                tone.apply(px, x as f32 / w as f32, y as f32 / h as f32);
                            }
                        }
                    });
                }
            });
        }
        let (ow, oh) = if style.turn.is_some_and(Turn::sideways) { (h, w) } else { (w, h) };
        let mut out = vec![0u8; ow * oh * 4];
        // Each output row gathers its pixels from where they were, a band
        // of rows per thread.
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8);
        let rows = oh.div_ceil(threads).max(1);
        let rgb = &rgb;
        std::thread::scope(|scope| {
            for (n, band) in out.chunks_mut(rows * ow * 4).enumerate() {
                scope.spawn(move || {
                    for (r, row) in band.chunks_mut(ow * 4).enumerate() {
                        let dy = n * rows + r;
                        for (dx, px) in row.chunks_exact_mut(4).enumerate() {
                            let (x, y) = match style.turn {
                                None => (dx, dy),
                                Some(Turn::Right) => (dy, h - 1 - dx),
                                Some(Turn::Left) => (w - 1 - dy, dx),
                                Some(Turn::Half) => (w - 1 - dx, h - 1 - dy),
                                Some(Turn::Mirror) => (w - 1 - dx, dy),
                            };
                            let i = (y * w + x) * 3;
                            px.copy_from_slice(&[rgb[i + 2], rgb[i + 1], rgb[i], 255]);
                        }
                    }
                });
            }
        });
        (ow, oh, out)
    }

    /// Bilinear sample at (x, y) in pixels, clamped at the edges; 0..1.
    pub fn sample(&self, x: f32, y: f32) -> [f32; 3] {
        let x = x.clamp(0.0, (self.w - 1) as f32);
        let y = y.clamp(0.0, (self.h - 1) as f32);
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let at = |x: usize, y: usize, c: usize| self.rgb[(y * self.w + x) * 3 + c] as f32 / 255.0;
        std::array::from_fn(|c| {
            let top = at(x0, y0, c) * (1.0 - fx) + at(x1, y0, c) * fx;
            let bottom = at(x0, y1, c) * (1.0 - fx) + at(x1, y1, c) * fx;
            top * (1.0 - fy) + bottom * fy
        })
    }
}

/// One frame at `at` seconds, run through `filter`, which must make it
/// exactly `w` × `h`. `quick`: the keyframe at or before `at` instead of the
/// exact frame. Exact means decoding forward from that keyframe, which for
/// big video (8K HEVC) takes seconds; the keyframe alone is about one.
fn grab(input: &Path, at: f64, filter: &str, w: usize, h: usize, quick: bool) -> Result<Picture> {
    let mut cmd = crate::hw::ffmpeg(true);
    cmd.args(["-hide_banner", "-nostdin", "-loglevel", "error"]);
    if quick {
        cmd.args(["-skip_frame", "nokey", "-noaccurate_seek"]);
    }
    let out = cmd
        .args(["-ss", &format!("{:.3}", at.max(0.0))])
        .arg("-i")
        .arg(input)
        .args(["-frames:v", "1", "-vf", filter, "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .context("couldn't run ffmpeg")?;
    if out.stdout.len() != w * h * 3 {
        bail!("no frame at {at:.1}s ({})", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(Picture { w, h, rgb: out.stdout })
}

/// A square crop from the middle, for inside the bubble.
pub fn square(input: &Path, at: f64, side: usize) -> Result<Picture> {
    let f = format!("scale={side}:{side}:force_original_aspect_ratio=increase,crop={side}:{side}");
    grab(input, at, &f, side, side, true)
}

/// A filmstrip cell: filled and cropped to `w` × `h`.
pub fn cell(input: &Path, at: f64, w: usize, h: usize) -> Result<Picture> {
    let f = format!("scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h}");
    grab(input, at, &f, w, h, true)
}

/// What to look at when comparing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// The whole frame, fitted into the panel.
    Whole,
    /// The middle at 100% of the original's pixels, where artefacts show.
    Actual,
}

/// A frame at the original's geometry (`ow` × `oh`, the result is scaled
/// back up to it first if it was made smaller), shown as `view` in a
/// `w` × `h` panel.
pub fn compare_frame(input: &Path, at: f64, ow: u32, oh: u32, view: View, w: usize, h: usize) -> Result<Picture> {
    let to_original = format!("scale={ow}:{oh}:flags=bicubic");
    let f = match view {
        View::Whole => format!("{to_original},scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:-1:-1:color=0x0b0b0d"),
        View::Actual => {
            // Smaller originals are padded rather than enlarged.
            format!("{to_original},crop='min({w},iw)':'min({h},ih)',pad={w}:{h}:-1:-1:color=0x0b0b0d")
        }
    };
    grab(input, at, &f, w, h, false)
}

/// The exact frame at `at`, scaled to `w` × `h` (the caller keeps the
/// aspect). Uses the GPU's decoder when there is one that takes the file.
pub fn exact(input: &Path, at: f64, w: usize, h: usize) -> Result<Picture> {
    let out = crate::platform::tool("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-hwaccel", "auto"])
        .args(["-ss", &format!("{:.3}", at.max(0.0))])
        .arg("-i")
        .arg(input)
        .args(["-frames:v", "1", "-vf", &format!("scale={w}:{h}:flags=bicubic")])
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .context("couldn't run ffmpeg")?;
    if out.stdout.len() != w * h * 3 {
        bail!("no frame at {at:.1}s");
    }
    Ok(Picture { w, h, rgb: out.stdout })
}

/// The keyframe at or before `at`, scaled to `w` × `h`: about a second even
/// for 8K, for scrubbing before the proxy has got there.
pub fn quick(input: &Path, at: f64, w: usize, h: usize) -> Result<Picture> {
    grab(input, at, &format!("scale={w}:{h}:flags=fast_bilinear"), w, h, true)
}

/// Before and after for comparing, `w` × `h` each.
///
/// * `Whole`: both whole frames, fitted into the panel.
/// * `Actual`: 1:1 with the *result's* pixels (the original shrunk to the
///   result's size beside it), at the most detailed spot of the frame,
///   where compression shows first. (The original's own 100% would show a
///   tiny, often featureless patch of an 8K frame.)
pub fn compare_pair(
    original: &Path,
    at: f64,
    result: &Path,
    result_at: f64,
    (ow, oh): (u32, u32),
    (rw, rh): (u32, u32),
    view: View,
    w: usize,
    h: usize,
) -> Result<(Picture, Picture)> {
    if view == View::Whole {
        let before = compare_frame(original, at, ow, oh, view, w, h)?;
        let after = compare_frame(result, result_at, ow, oh, view, w, h)?;
        return Ok((before, after));
    }
    let (rw, rh) = (rw.max(2) as usize, rh.max(2) as usize);
    let scale = format!("scale={rw}:{rh}:flags=bicubic");
    let before = grab(original, at, &scale, rw, rh, false)?;
    let after = grab(result, result_at, &scale, rw, rh, false)?;
    let (cw, ch) = (w.min(rw), h.min(rh));
    let (x, y) = busiest(&before, cw, ch);
    Ok((before.crop_padded(x, y, cw, ch, w, h), after.crop_padded(x, y, cw, ch, w, h)))
}

/// The top-left of the `cw` × `ch` window with the most fine detail.
fn busiest(p: &Picture, cw: usize, ch: usize) -> (usize, usize) {
    if cw >= p.w && ch >= p.h {
        return (0, 0);
    }
    // Detail per 8×8 block: how much neighbouring pixels differ.
    const B: usize = 8;
    let (bw, bh) = (p.w / B, p.h / B);
    let luma = |x: usize, y: usize| {
        let i = (y * p.w + x) * 3;
        p.rgb[i] as i32 * 2 + p.rgb[i + 1] as i32 * 5 + p.rgb[i + 2] as i32
    };
    let mut detail = vec![0i64; bw * bh];
    for by in 0..bh {
        for bx in 0..bw {
            let mut d = 0i64;
            for y in by * B..(by * B + B).min(p.h - 1) {
                for x in bx * B..(bx * B + B).min(p.w - 1) {
                    let c = luma(x, y);
                    d += ((c - luma(x + 1, y)).abs() + (c - luma(x, y + 1)).abs()) as i64;
                }
            }
            detail[by * bw + bx] = d;
        }
    }
    let (kw, kh) = ((cw / B).max(1), (ch / B).max(1));
    let mut best = (i64::MIN, 0, 0);
    for by in 0..=bh.saturating_sub(kh) {
        for bx in 0..=bw.saturating_sub(kw) {
            let mut sum = 0;
            for y in by..by + kh {
                sum += detail[y * bw + bx..y * bw + bx + kw].iter().sum::<i64>();
            }
            // A little preference for the middle, all else equal.
            let off = ((bx as f32 + kw as f32 / 2.0) / bw as f32 - 0.5).abs()
                + ((by as f32 + kh as f32 / 2.0) / bh as f32 - 0.5).abs();
            let score = sum - (sum as f32 * 0.15 * off) as i64;
            if score > best.0 {
                best = (score, bx, by);
            }
        }
    }
    ((best.1 * B).min(p.w - cw), (best.2 * B).min(p.h - ch))
}

impl Picture {
    /// The `cw` × `ch` piece at (x, y), centred in a dark `w` × `h` frame.
    fn crop_padded(&self, x: usize, y: usize, cw: usize, ch: usize, w: usize, h: usize) -> Picture {
        let mut rgb = [0x0b, 0x0b, 0x0d].repeat(w * h);
        let (ox, oy) = ((w - cw) / 2, (h - ch) / 2);
        for row in 0..ch {
            let src = ((y + row) * self.w + x) * 3;
            let dst = ((oy + row) * w + ox) * 3;
            rgb[dst..dst + cw * 3].copy_from_slice(&self.rgb[src..src + cw * 3]);
        }
        Picture { w, h, rgb }
    }
}
