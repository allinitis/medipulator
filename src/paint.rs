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
    let key = (params.playhead.map(|p| (p * 1000.0) as i64), (params.cut.0 * 1000.0) as i64, (params.cut.1 * 1000.0) as i64);
    let size = (w as usize, h as usize);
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
    *memo.borrow_mut() = Some(WaveDrawn { at: Instant::now(), image: data, size, key });
}

/// The last waveform drawn.
pub type WaveMemo = Rc<RefCell<Option<WaveDrawn>>>;

pub struct WaveDrawn {
    at: Instant,
    image: Arc<gpui::RenderImage>,
    size: (usize, usize),
    key: (Option<i64>, i64, i64),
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
