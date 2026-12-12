//! Drawing the soap bubble into a window.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Bounds, Corners, Window, point, px, size};

use crate::bubble::{self, BANDS};

/// Recent frames' images, freed a little after they're replaced. (Freeing
/// one straight away can pull its texture out from under an upload that
/// hasn't reached the GPU yet, when a frame is drawn but not shown, and gpui
/// panics.)
pub type Cache = Rc<RefCell<VecDeque<(Arc<gpui::RenderImage>, Instant)>>>;

const KEEP: Duration = Duration::from_millis(250);

/// The bubble is worked out per pixel on the CPU; past this radius (device
/// pixels) it's drawn smaller and scaled up, which a soft bubble hides well.
const MAX_RENDER_RADIUS: f32 = 150.0;

#[derive(Clone, Copy)]
pub struct Look {
    /// 0..1: how lively (ripples, swirl).
    pub activity: f32,
    pub hue: f32,
    pub tint: f32,
    pub glass: f32,
    pub fill: f32,
    pub opacity: f32,
    pub flow: f32,
    pub t: f32,
    /// Little bubbles inside for what's being done (see `bubble::mark`).
    pub marks: Option<usize>,
}

/// Made-up "sound" for the rim: slow waves, stronger when busy.
pub fn levels(activity: f32, t: f32) -> [f32; BANDS] {
    std::array::from_fn(|i| {
        let f = i as f32;
        activity * (0.55 + 0.45 * (t * (0.9 + 0.55 * f) + 1.7 * f).sin()) * (1.0 - 0.1 * f)
    })
}

pub fn bubble(window: &mut Window, cx: f32, cy: f32, radius: f32, look: Look, cache: &Cache) {
    bubble_with(window, cx, cy, radius, look, None, cache);
}

/// The bubble with a picture seen through it (and how strongly).
pub fn bubble_with(
    window: &mut Window,
    cx: f32,
    cy: f32,
    radius: f32,
    look: Look,
    inside: Option<(&crate::frames::Picture, f32)>,
    cache: &Cache,
) {
    if radius <= 0.5 || look.opacity <= 0.0 {
        return;
    }
    let scale = window.scale_factor();
    let device_r = (radius * scale).min(MAX_RENDER_RADIUS);
    let img = bubble::render(&bubble::Params {
        radius: device_r,
        sx: 1.0,
        sy: 1.0,
        t: look.t,
        flow: look.flow,
        level: look.activity,
        levels: levels(look.activity, look.t),
        hue: look.hue,
        tint: look.tint,
        opacity: look.opacity,
        glass: look.glass,
        fill: look.fill,
        inside,
        marks: look.marks,
    });
    let side = img.side as u32;
    let Some(buffer) = image::RgbaImage::from_raw(side, side, img.bgra) else { return };
    let data = Arc::new(gpui::RenderImage::new(vec![image::Frame::new(buffer)]));
    // Logical pixels per rendered pixel.
    let k = radius / device_r;
    let half = img.side as f32 * k / 2.0;
    let bounds = Bounds::new(point(px(cx - half), px(cy - half)), size(px(half * 2.0), px(half * 2.0)));
    if window.paint_image(bounds, Corners::default(), data.clone(), 0, false).is_err() {
        return;
    }
    let mut cache = cache.borrow_mut();
    cache.push_back((data, Instant::now()));
    while cache.len() > 2 && cache.front().is_some_and(|(_, at)| at.elapsed() > KEEP) {
        if let Some((old, _)) = cache.pop_front() {
            window.drop_image(old).ok();
        }
    }
}

/// Moves `value` towards `target`, `rate` per second (exponential).
pub fn ease(value: &mut f32, target: f32, rate: f32, dt: f32) {
    *value += (target - *value) * (1.0 - (-rate * dt).exp());
}

/// Paints a picture that changes often (video), freeing earlier ones a
/// little later, like the bubble's frames.
pub fn picture(
    window: &mut Window,
    bounds: Bounds<gpui::Pixels>,
    radius: f32,
    image: &Arc<gpui::RenderImage>,
    cache: &Cache,
) {
    if window.paint_image(bounds, Corners::all(px(radius)), image.clone(), 0, false).is_err() {
        return;
    }
    let mut cache = cache.borrow_mut();
    if !cache.back().is_some_and(|(last, _)| Arc::ptr_eq(last, image)) {
        cache.push_back((image.clone(), Instant::now()));
    }
    while cache.len() > 2 && cache.front().is_some_and(|(_, at)| at.elapsed() > KEEP) {
        if let Some((old, _)) = cache.pop_front() {
            window.drop_image(old).ok();
        }
    }
}

/// The waveform, drawn at the screen's own resolution into `bounds`.
///
/// It's costly (all those threads of light), so it's drawn again only
/// ~30 times a second while playing or being changed, ~12 while it only
/// drifts; in between the last picture is shown again.
pub fn wave(window: &mut Window, bounds: Bounds<gpui::Pixels>, params: WaveLook<'_>, cache: &Cache, memo: &WaveMemo) {
    let scale = window.scale_factor();
    let (w, h) = (f32::from(bounds.size.width) * scale, f32::from(bounds.size.height) * scale);
    if w < 2.0 || h < 2.0 {
        return;
    }
    let size = (w as usize, h as usize);
    if crate::wave::is_neon(size.1, scale) {
        neon_wave(window, bounds, params, scale, size, cache, memo);
        return;
    }
    let key = (params.playhead.map(|p| (p * 1000.0) as i64), (params.cut.0 * 1000.0) as i64, (params.cut.1 * 1000.0) as i64);
    if let Some(m) = memo.borrow().as_ref() {
        let busy = params.energy > 0.5 || m.key != key;
        let every = std::time::Duration::from_millis(if busy { 33 } else { 83 });
        if m.size == size && m.at.elapsed() < every {
            let image = m.image.clone();
            picture(window, bounds, 0.0, &image, cache);
            return;
        }
    }
    let img = crate::wave::render(&crate::wave::Params {
        width: w as usize,
        height: h as usize,
        env: params.env,
        from: 0.0,
        to: params.duration,
        t: params.t,
        energy: params.energy,
        playhead: params.playhead,
        cut: params.cut,
        scale,
        opacity: params.opacity,
    });
    let Some(buffer) = image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bgra) else { return };
    let data = Arc::new(gpui::RenderImage::new(vec![image::Frame::new(buffer)]));
    picture(window, bounds, 0.0, &data, cache);
    *memo.borrow_mut() = Some(WaveDrawn { at: Instant::now(), image: data, size, key, wanted: None });
}

/// The big waveform (the theatre's). Its ribbons are too costly to draw
/// every frame, so they're drawn once and kept: again only when the size
/// settles somewhere new, the sound is still being read, or it fades. The
/// cut and the playhead are laid over them.
fn neon_wave(
    window: &mut Window,
    bounds: Bounds<gpui::Pixels>,
    params: WaveLook<'_>,
    scale: f32,
    dims: (usize, usize),
    cache: &Cache,
    memo: &WaveMemo,
) {
    let loading = !params.env.done.load(std::sync::atomic::Ordering::Relaxed);
    let key = (None, -1, (params.opacity * 20.0).round() as i64);
    let redraw = match memo.borrow_mut().as_mut() {
        None => true,
        // A new size: keep stretching the old picture while it's changing
        // (the theatre opening); draw anew once it's held for a moment.
        Some(m) if m.size != dims => match m.wanted {
            Some((want, since)) if want == dims => since.elapsed() >= Duration::from_millis(150),
            _ => {
                m.wanted = Some((dims, Instant::now()));
                false
            }
        },
        Some(m) => m.key != key || (loading && m.at.elapsed() > Duration::from_millis(400)),
    };
    if redraw {
        let img = crate::wave::render(&crate::wave::Params {
            width: dims.0,
            height: dims.1,
            env: params.env,
            from: 0.0,
            to: params.duration,
            t: 0.0,
            energy: 0.0,
            playhead: None,
            cut: (0.0, params.duration),
            scale,
            opacity: params.opacity,
        });
        if let Some(buffer) = image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bgra) {
            let data = Arc::new(gpui::RenderImage::new(vec![image::Frame::new(buffer)]));
            *memo.borrow_mut() = Some(WaveDrawn { at: Instant::now(), image: data, size: dims, key, wanted: None });
        }
    }
    let Some(image) = memo.borrow().as_ref().map(|m| m.image.clone()) else { return };
    picture(window, bounds, 0.0, &image, cache);

    let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (bw, bh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let at = |t: f64| x0 + bw * (t / params.duration.max(1e-6)).clamp(0.0, 1.0) as f32;
    let quad = |window: &mut Window, x: f32, y: f32, w: f32, h: f32, r: f32, c: gpui::Hsla| {
        if w > 0.0 && h > 0.0 {
            window.paint_quad(gpui::fill(Bounds::new(point(px(x), px(y)), size(px(w), px(h))), c).corner_radii(px(r)));
        }
    };
    // Outside the cut: veiled, nearly to the dark.
    let veil = gpui::hsla(0.0, 0.0, 0.045, 0.8 * params.opacity);
    let (a, b) = (at(params.cut.0), at(params.cut.1));
    quad(window, x0, y0, a - x0, bh, 0.0, veil);
    quad(window, b, y0, x0 + bw - b, bh, 0.0, veil);
    // The playhead: a thin beam, and a flare where it crosses the middle.
    if let Some(t) = params.playhead {
        let x = at(t);
        let cy = y0 + bh / 2.0;
        let o = params.opacity;
        quad(window, x - 0.75, y0, 1.5, bh, 0.0, gpui::hsla(0.6, 0.3, 0.95, 0.55 * o));
        for (r, a) in [(22.0, 0.05), (12.0, 0.12), (6.0, 0.3), (3.0, 0.9)] {
            quad(window, x - r, cy - r, 2.0 * r, 2.0 * r, r, gpui::hsla(0.6, 0.4, 0.97, a * o));
        }
    }
}

/// The last waveform drawn.
pub type WaveMemo = Rc<RefCell<Option<WaveDrawn>>>;

pub struct WaveDrawn {
    at: Instant,
    image: Arc<gpui::RenderImage>,
    size: (usize, usize),
    key: (Option<i64>, i64, i64),
    /// A size it's been asked for lately, and since when (the big
    /// waveform waits for the size to settle before drawing anew).
    wanted: Option<((usize, usize), Instant)>,
}

pub struct WaveLook<'a> {
    pub env: &'a crate::wave::Envelope,
    pub duration: f64,
    pub t: f32,
    pub energy: f32,
    pub playhead: Option<f64>,
    pub cut: (f64, f64),
    pub opacity: f32,
}
