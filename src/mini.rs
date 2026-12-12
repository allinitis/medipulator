//! The little bubble: what a Nautilus script opens. It fills as the work
//! gets done, says so in a notification, pops, and goes. Click it to open
//! the same files in the studio instead.

use std::path::PathBuf;
use std::time::Instant;

use gpui::{Context, Entity, Hsla, MouseButton, Render, Window, canvas, div, hsla, prelude::*, px};

use crate::batch::{Batch, State};
use crate::job::Job;
use crate::paint::{self, Look, ease};

pub const SIZE: (f32, f32) = (230.0, 250.0);
const RADIUS: f32 = 64.0;

pub struct Mini {
    batch: Entity<Batch>,
    paths: Vec<PathBuf>,
    action: Job,
    started: Instant,
    last: Instant,
    flow: f32,
    fill: f32,
    done_at: Option<Instant>,
    cache: paint::Cache,
}

impl Mini {
    pub fn new(paths: Vec<PathBuf>, action: Job, cx: &mut Context<Self>) -> Self {
        let batch = cx.new(|_| Batch::default());
        batch.update(cx, |b, cx| {
            for p in &paths {
                b.add(p.clone(), action.clone(), cx);
            }
        });
        cx.observe(&batch, |this, batch, cx| {
            if this.done_at.is_none() && batch.read(cx).idle() {
                this.done_at = Some(Instant::now());
                this.announce(cx);
            }
            cx.notify();
        })
        .detach();
        Self {
            batch,
            paths,
            action,
            started: Instant::now(),
            last: Instant::now(),
            flow: 0.0,
            fill: 0.0,
            done_at: None,
            cache: Default::default(),
        }
    }

    fn announce(&self, cx: &mut Context<Self>) {
        let batch = self.batch.read(cx);
        let done: Vec<&PathBuf> = batch
            .tasks
            .iter()
            .filter_map(|t| match &t.state {
                State::Done(p) => Some(p),
                _ => None,
            })
            .collect();
        let failed: Vec<&String> = batch
            .tasks
            .iter()
            .filter_map(|t| match &t.state {
                State::Failed(e) => Some(e),
                _ => None,
            })
            .collect();
        let label = self.action.label();
        let body = match (done.len(), failed.len()) {
            (1, 0) => done[0].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            (n, 0) => format!("{n} files done"),
            (0, _) => failed[0].clone(),
            (n, f) => format!("{n} done, {f} didn't work: {}", failed[0]),
        };
        let title = if failed.is_empty() { format!("{label}: done") } else { format!("{label}: trouble") };
        crate::notify(&title, &body);
    }

    /// How far through the goodbye (0 = not leaving yet, 1 = gone).
    fn leaving(&self, cx: &Context<Self>) -> f32 {
        let Some(at) = self.done_at else { return 0.0 };
        let failed = self.batch.read(cx).tasks.iter().any(|t| matches!(t.state, State::Failed(_)));
        let hold = if failed { 3.0 } else { 1.0 };
        ((at.elapsed().as_secs_f32() - hold) / 0.45).clamp(0.0, 1.0)
    }
}

impl Render for Mini {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.1);
        self.last = now;
        let t = self.started.elapsed().as_secs_f32();
        let batch = self.batch.read(cx);
        let busy = !batch.idle();
        let failed = batch.tasks.iter().any(|t| matches!(t.state, State::Failed(_)));
        let progress = batch.progress();
        let uncertain = batch.uncertain();
        let total = batch.tasks.len();
        let finished = batch.tasks.iter().filter(|t| t.finished()).count();
        self.flow += dt * if busy { 2.5 } else { 1.0 };
        let target = if uncertain { 0.35 + 0.15 * (t * 1.5).sin() } else { 0.05 + 0.95 * progress };
        let rate = if target > self.fill { 4.0 } else { 1.5 };
        ease(&mut self.fill, target, rate, dt);

        let leaving = self.leaving(cx);
        if leaving >= 1.0 {
            cx.quit();
        }
        window.request_animation_frame();

        // A pop: a quick swell as it fades.
        let pop = leaving * leaving;
        let radius = RADIUS * (1.0 + 0.35 * pop);
        let hue = if failed { 0.02 } else if self.done_at.is_some() { 0.38 } else { 0.62 };
        let look = Look {
            activity: if busy { 0.55 } else { 0.3 + 0.6 * leaving },
            hue,
            tint: 0.25,
            glass: 0.1,
            fill: self.fill,
            opacity: 1.0 - pop,
            flow: self.flow,
            t,
            marks: None,
        };
        let cache = self.cache.clone();
        let (w, _) = SIZE;
        let bubble = canvas(|_, _, _| {}, move |_, _, window, _| paint::bubble(window, w / 2.0, 100.0, radius, look, &cache))
            .absolute()
            .size_full();

        let label = self.action.label();
        let line1 = if self.done_at.is_some() {
            if failed { "didn't work".to_string() } else { "done".to_string() }
        } else if total > 1 {
            format!("{label} · {} of {total}", (finished + 1).min(total))
        } else {
            label
        };
        let line2 = if busy && !uncertain { format!("{:.0}%", progress * 100.0) } else { String::new() };
        let text_alpha = 1.0 - pop;

        let paths = self.paths.clone();
        div()
            .id("mini")
            .size_full()
            .relative()
            .font_family("Inter")
            .child(bubble)
            .child(
                // The bubble itself: drag to move it, click to open the studio.
                div()
                    .id("grab")
                    .absolute()
                    .left(px(w / 2.0 - RADIUS))
                    .top(px(100.0 - RADIUS))
                    .size(px(RADIUS * 2.0))
                    .rounded_full()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Right, |_, window, _| window.start_window_move())
                    .on_click(move |_, _, cx| crate::open_studio(paths.clone(), cx)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(178.0))
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(div().text_size(px(13.0)).text_color(shadowed(text_alpha * 0.9)).child(line1))
                    .child(div().text_size(px(11.5)).text_color(shadowed(text_alpha * 0.55)).child(line2)),
            )
    }
}

fn shadowed(a: f32) -> Hsla {
    hsla(0.0, 0.0, 1.0, a)
}
