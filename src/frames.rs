//! Stills from a file, through ffmpeg: the picture inside the bubble, the
//! trim filmstrip, and the before/after frames for comparing quality.

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};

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
