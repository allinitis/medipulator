//! The studio. Empty, it's only the bubble, floating with no window round
//! it: click it to choose files, drag it to move it, or drop files on it.
//! Given files, it blooms into a dark panel: what it can make *for* (left)
//! and *into* (right), a filmstrip to trim on, and the jobs below. Choose
//! something, then press the bubble (or Start) to make it; Compare shows
//! the original and the result side by side before you commit.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    App, Context, Entity, ExternalPaths, FocusHandle, Hsla, ImageSource, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, DispatchPhase, PathPromptOptions, Pixels, Point, Render, RenderImage, SharedString,
    Window, canvas, div, hsla, img, prelude::*, px, size,
};

use crate::batch::{Batch, State};
use crate::frames::{self, Picture, View};
use crate::dest::{self, Destination, Details};
use crate::field::{Field, Outcome};
use crate::job::{self, Action, Sample, Sending};
use crate::media::{self, Kind, Media};
use crate::paint::{self, Look, ease};
use crate::player::{self, Player, Proxy};
use crate::wave::Envelope;
use crate::verbs::{self, Trim, Verb};

/// The window when it's only the bubble.
pub const COMPACT: (f32, f32) = (340.0, 340.0);
const FULL: (f32, f32) = (1000.0, 800.0);
const RADIUS: f32 = 112.0;
const COMPACT_RADIUS: f32 = 104.0;
const FONT: &str = "Inter";
const BG: (f32, f32, f32) = (0.0, 0.0, 0.045);

/// The filmstrip.
const STRIP_CELLS: usize = 12;
const CELL: (f32, f32) = (56.0, 34.0);
/// Compare panel.
const COMPARE: (f32, f32) = (880.0, 480.0);

pub fn full_size(cx: &App) -> (f32, f32) {
    let (mut w, mut h) = FULL;
    if let Some(display) = cx.primary_display() {
        let screen = display.bounds().size;
        w = w.min(f32::from(screen.width) * 0.92);
        h = h.min(f32::from(screen.height) * 0.86);
    }
    (w, h)
}

struct Loaded {
    path: PathBuf,
    media: Option<Result<Media, String>>,
    /// Its cut, while another file is the one being worked on (the chosen
    /// file's cut lives in `Studio::trim`).
    trim: Trim,
}

/// A sample encode for the chosen verb: its size guess, and the clip itself
/// for comparing.
/// What a column holds, top to bottom.
enum Entry {
    Act(Action, usize, Option<u64>),
    /// A small heading between groups.
    Heading(&'static str),
    /// A place to send to (index into `dests`).
    Place(usize),
    /// "+": a new place.
    AddPlace,
}

/// A card over the panel.
struct Card {
    what: CardKind,
    fields: Vec<CardField>,
    focus: usize,
    /// For a place being edited: its kind.
    kind: dest::Kind,
    /// Testing the connection: None while it runs.
    status: Option<Option<Result<(), String>>>,
}

#[derive(Clone, Copy, PartialEq)]
enum CardKind {
    /// Title, tags and caption, then send to `dests[i]`.
    Send(usize),
    /// A place's settings: `dests[i]`, or a new one.
    Edit(Option<usize>),
}

struct CardField {
    label: &'static str,
    field: Field,
    placeholder: String,
    secret: bool,
}

impl CardField {
    fn new(label: &'static str, text: &str, placeholder: impl Into<String>) -> Self {
        Self { label, field: Field::new(text), placeholder: placeholder.into(), secret: false }
    }
}

/// The result's name, being edited.
struct Naming {
    text: String,
    /// In chars.
    cursor: usize,
    /// Just opened: the first thing typed replaces it all.
    fresh: bool,
}

struct Preview {
    /// The file it was made from (the files may have changed since).
    path: PathBuf,
    trim: Trim,
    result: Option<Result<(u64, Arc<Sample>), String>>,
}

struct Compare {
    verb: Verb,
    view: View,
    before: Option<Arc<RenderImage>>,
    after: Option<Arc<RenderImage>>,
    error: Option<String>,
    /// 0..1 across the panel: left of it is the original.
    split: f32,
    /// Which sample (and view) the frames came from.
    loaded_for: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Handle {
    Start,
    End,
    /// Scrubbing: the playhead itself.
    Playhead,
}

/// What the theatre is showing.
struct Shown {
    image: Arc<RenderImage>,
    /// The moment asked for (not necessarily the frame's own time).
    at: f64,
    /// The exact frame, sharp (not the proxy's or a keyframe).
    exact: bool,
}

pub struct Studio {
    files: Vec<Loaded>,
    batch: Entity<Batch>,
    /// Places to send things.
    dests: Vec<Destination>,
    /// A card open over the panel: sending details, or a place's settings.
    card: Option<Card>,
    focus_handle: FocusHandle,

    // --- what's chosen ---
    /// The file being worked on (its timeline, its theatre).
    focus: usize,
    selected: Option<Verb>,
    trim: Trim,
    previews: HashMap<Verb, Preview>,
    compare: Option<Compare>,

    // --- the file's pictures ---
    /// Inside the bubble.
    thumb: Option<Arc<Picture>>,
    thumb_for: Option<PathBuf>,
    strip: Vec<Option<Arc<RenderImage>>>,
    strip_for: Option<PathBuf>,
    dragging: Option<Handle>,

    // --- animation ---
    started: Instant,
    last: Instant,
    flow: f32,
    activity: f32,
    swell: f32,
    fill: f32,
    hue: f32,
    /// 0: only the bubble; 1: the panel fully open.
    reveal: f32,
    thumb_alpha: f32,
    /// The window size last asked for.
    window_size: (f32, f32),
    /// The window's actual size, as of the last frame (it may be maximised).
    viewport: (f32, f32),
    /// 0..1: something is being worked out with no telling how long.
    waiting_k: f32,
    /// A name the user gave the result: (for this verb, of this file, name).
    custom_name: Option<(Verb, PathBuf, String)>,
    /// The name being typed, if the name field is open.
    naming: Option<Naming>,
    finished_at: Option<Instant>,
    hovered: Option<usize>,
    bubble_hovered: bool,
    /// Where a press on the bubble began (a drag moves the window; a click
    /// acts).
    press: Option<Point<Pixels>>,
    /// Shift held at that press: a click then chooses a folder.
    press_shift: bool,
    cache: paint::Cache,
    task_caches: Vec<paint::Cache>,
    cleared_upto: usize,

    // --- the theatre: the video filling the window, for finding the cut ---
    theatre: bool,
    theatre_k: f32,
    playhead: f64,
    player: Option<Player>,
    shown: Option<Shown>,
    video_cache: paint::Cache,
    proxy: Option<Arc<Proxy>>,
    /// The sound, analysed, for the waveform.
    envelope: Option<Arc<Envelope>>,
    wave_cache: paint::Cache,
    wave_memo: paint::WaveMemo,
    /// When the playhead last moved (the exact frame is fetched once it
    /// rests), and which moments are being fetched.
    moved_at: Instant,
    exact_for: Option<f64>,
    quick_busy: bool,
}

impl Studio {
    pub fn new(paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let batch = cx.new(|_| Batch::default());
        cx.observe(&batch, |this, batch, cx| {
            let idle = batch.read(cx).idle();
            if idle && this.finished_at.is_none() && !batch.read(cx).run().is_empty() {
                this.finished_at = Some(Instant::now());
            }
            if !idle {
                this.finished_at = None;
            }
            cx.notify();
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus);
        let size = window.viewport_size();
        let mut studio = Self {
            files: Vec::new(),
            batch,
            dests: dest::load(),
            card: None,
            focus_handle: focus,
            focus: 0,
            selected: None,
            trim: Trim::default(),
            previews: HashMap::new(),
            compare: None,
            thumb: None,
            thumb_for: None,
            strip: Vec::new(),
            strip_for: None,
            dragging: None,
            started: Instant::now(),
            last: Instant::now(),
            flow: 0.0,
            activity: 0.0,
            swell: 0.0,
            fill: 0.0,
            hue: 0.6,
            reveal: 0.0,
            thumb_alpha: 0.0,
            window_size: (f32::from(size.width), f32::from(size.height)),
            viewport: (f32::from(size.width), f32::from(size.height)),
            waiting_k: 0.0,
            custom_name: None,
            naming: None,
            finished_at: None,
            hovered: None,
            bubble_hovered: false,
            press: None,
            press_shift: false,
            cache: Default::default(),
            task_caches: Vec::new(),
            cleared_upto: 0,
            theatre: false,
            theatre_k: 0.0,
            playhead: 0.0,
            player: None,
            shown: None,
            video_cache: Default::default(),
            proxy: None,
            envelope: None,
            wave_cache: Default::default(),
            wave_memo: Default::default(),
            moved_at: Instant::now(),
            exact_for: None,
            quick_busy: false,
        };
        studio.add_files(paths, cx);
        studio
    }

    // ---------------------------------------------------------------- files

    fn add_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        for path in expand(paths) {
            if self.files.iter().any(|f| f.path == path) {
                continue;
            }
            self.files.push(Loaded { path: path.clone(), media: None, trim: Trim::default() });
            cx.spawn(async move |this, cx| {
                let probing = path.clone();
                let probed = cx
                    .background_executor()
                    .spawn(async move { media::probe(&probing).map_err(|e| format!("{e:#}")) })
                    .await;
                this.update(cx, |s, cx| {
                    // By path: files may have been removed or moved since.
                    if let Some(f) = s.files.iter_mut().find(|f| f.path == path) {
                        f.media = Some(probed);
                    }
                    s.on_files_changed(cx);
                })
                .ok();
            })
            .detach();
        }
        self.on_files_changed(cx);
    }

    /// After files arrive, are probed, or go: refreshes what depends on them.
    fn on_files_changed(&mut self, cx: &mut Context<Self>) {
        self.previews.clear();
        if let Some(v) = self.selected
            && !self.media().any(|m| v.fits(m))
        {
            self.selected = None;
        }
        // Trimming is for one video (or recording) at a time.
        let single = self.single_timed().map(|m| m.path.clone());
        if single != self.strip_for {
            self.strip_for = single;
            self.strip.clear();
            self.trim = self.files.get(self.focus).map(|f| f.trim).unwrap_or_default();
            self.leave_theatre();
            self.shown = None;
            self.playhead = 0.0;
            if let Some(p) = self.proxy.take() {
                p.stop();
            }
            if let Some(e) = self.envelope.take() {
                e.stop();
            }
            if let Some(m) = self.single_timed().filter(|m| m.has_audio).cloned() {
                self.envelope = Some(Envelope::start(m.path.clone(), m.duration));
            }
            if let Some(m) = self.single_timed().filter(|m| m.kind == Kind::Video).cloned() {
                self.proxy = Some(Proxy::start(m.path.clone(), m.width, m.height, m.duration, m.rotated));
                self.load_strip(m, cx);
            }
        }
        // The first picture goes inside the bubble.
        let first = self.media().find(|m| m.kind != Kind::Audio).cloned();
        if first.as_ref().map(|m| &m.path) != self.thumb_for.as_ref() {
            self.thumb_for = first.as_ref().map(|m| m.path.clone());
            self.thumb = None;
            if let Some(m) = first {
                cx.spawn(async move |this, cx| {
                    let at = m.duration * 0.3;
                    let pic = cx.background_executor().spawn(async move { frames::square(&m.path, at, 200) }).await;
                    this.update(cx, |s, cx| {
                        if let Ok(pic) = pic {
                            s.thumb = Some(Arc::new(pic));
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
        }
        if let Some(v) = self.selected {
            self.ensure_preview(v, cx);
        }
        cx.notify();
    }

    /// Fetches the filmstrip's frames, several at once (each is an ffmpeg
    /// run that's mostly waiting on one decode).
    fn load_strip(&mut self, m: Media, cx: &mut Context<Self>) {
        const WORKERS: usize = 6;
        self.strip = vec![None; STRIP_CELLS];
        for worker in 0..WORKERS {
            let m = m.clone();
            cx.spawn(async move |this, cx| {
                // Spread out: worker 0 takes cells 0, 6; worker 1 takes 1, 7…
                for i in (worker..STRIP_CELLS).step_by(WORKERS) {
                    let m2 = m.clone();
                    let at = m.duration * (i as f64 + 0.5) / STRIP_CELLS as f64;
                    let cell = cx
                        .background_executor()
                        .spawn(async move { frames::cell(&m2.path, at, CELL.0 as usize * 2, CELL.1 as usize * 2) })
                        .await;
                    let more = this
                        .update(cx, |s, cx| {
                            if s.strip_for.as_ref() != Some(&m.path) {
                                return false;
                            }
                            if let (Ok(cell), Some(slot)) = (cell, s.strip.get_mut(i)) {
                                *slot = Some(cell.render_image());
                            }
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if !more {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    fn media(&self) -> impl Iterator<Item = &Media> {
        self.files.iter().filter_map(|f| f.media.as_ref()?.as_ref().ok())
    }

    /// The chosen file, if it's a video or a recording (something with a
    /// timeline).
    fn single_timed(&self) -> Option<&Media> {
        let f = self.files.get(self.focus)?;
        f.media.as_ref()?.as_ref().ok().filter(|m| m.duration > 0.0)
    }

    fn trim_for(&self, m: &Media) -> Trim {
        if self.files.get(self.focus).is_some_and(|f| f.path == m.path) {
            return self.trim;
        }
        self.files.iter().find(|f| f.path == m.path).map(|f| f.trim).unwrap_or_default()
    }

    /// Works on file `i` instead (its timeline, its cut).
    fn focus_file(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.files.len() || i == self.focus {
            return;
        }
        if let Some(f) = self.files.get_mut(self.focus) {
            f.trim = self.trim;
        }
        self.focus = i;
        self.trim = self.files[i].trim;
        self.on_files_changed(cx);
    }

    /// Takes file `i` out.
    fn remove_file(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.files.len() {
            return;
        }
        if let Some(f) = self.files.get_mut(self.focus) {
            f.trim = self.trim;
        }
        self.files.remove(i);
        if i < self.focus || self.focus >= self.files.len() {
            self.focus = self.focus.saturating_sub(1);
        }
        self.trim = self.files.get(self.focus).map(|f| f.trim).unwrap_or_default();
        self.hovered = None;
        if self.files.is_empty() {
            self.clear(cx);
        } else {
            self.on_files_changed(cx);
        }
    }

    /// Moves the chosen file one place earlier (-1) or later (+1): the order
    /// things are joined in.
    fn move_focused(&mut self, by: i32, cx: &mut Context<Self>) {
        let to = self.focus as i32 + by;
        if to < 0 || to as usize >= self.files.len() {
            return;
        }
        self.files.swap(self.focus, to as usize);
        self.focus = to as usize;
        cx.notify();
    }

    /// Join: two or more videos, or two or more recordings, in order.
    fn join_entry(&self) -> Option<(Action, usize, Option<u64>)> {
        let timed: Vec<&Media> = self.media().filter(|m| m.duration > 0.0).collect();
        let kind = timed.first()?.kind;
        if timed.len() < 2 || timed.len() != self.files.len() || timed.iter().any(|m| m.kind != kind) {
            return None;
        }
        let parts = timed.iter().map(|m| (m.path.clone(), self.trim_for(m))).collect::<Vec<_>>();
        Some((Action::Join(parts), timed.len(), None))
    }

    /// Empties the bubble: forgets the files and clears the list of jobs.
    /// Jobs still going carry on, and stay listed until they're done.
    fn clear(&mut self, cx: &mut Context<Self>) {
        self.files.clear();
        self.focus = 0;
        self.hovered = None;
        self.selected = None;
        self.compare = None;
        let batch = self.batch.read(cx);
        self.cleared_upto = batch.tasks.iter().position(|t| !t.finished()).unwrap_or(batch.tasks.len());
        self.on_files_changed(cx);
    }

    /// The system's chooser: files, or (`folder`) folders. (Linux's can't
    /// offer both at once: asked for both, it shows only folders.)
    fn choose_files(&mut self, folder: bool, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: true,
            prompt: Some("Choose".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                this.update(cx, |s, cx| s.add_files(paths, cx)).ok();
            }
        })
        .detach();
    }

    // -------------------------------------------------------------- choosing

    /// The droplets: (action, how many files it applies to, size guess).
    fn presets(&self) -> Vec<(Action, usize, Option<u64>)> {
        verbs::PRESETS.into_iter().filter_map(|v| self.verb_entry(v)).collect()
    }

    fn conversions(&self) -> Vec<(Action, usize, Option<u64>)> {
        let mut out: Vec<_> = self.join_entry().into_iter().collect();
        out.extend(verbs::CONVERSIONS.into_iter().filter_map(|v| self.verb_entry(v)));
        // Words and pauses. (The ones that listen fetch the speech model
        // the first time.)
        out.extend(verbs::SPEECH.into_iter().filter_map(|v| self.verb_entry(v)));
        out
    }

    fn verb_entry(&self, verb: Verb) -> Option<(Action, usize, Option<u64>)> {
        let fitting: Vec<&Media> = self.media().filter(|m| verb.fits(m)).collect();
        if fitting.is_empty() {
            return None;
        }
        let quick = fitting.iter().map(|m| verb.quick_estimate(m, &self.trim_for(m))).sum::<Option<u64>>();
        let estimate = quick.or_else(|| match &self.previews.get(&verb)?.result {
            Some(Ok((bytes, _))) => Some(*bytes),
            _ => None,
        });
        Some((Action::Verb(verb, self.trim), fitting.len(), estimate))
    }

    fn select(&mut self, verb: Verb, cx: &mut Context<Self>) {
        if self.selected == Some(verb) {
            self.start(cx);
            return;
        }
        self.selected = Some(verb);
        self.ensure_preview(verb, cx);
        if self.compare.is_some() {
            self.open_compare(cx);
        }
        cx.notify();
    }

    /// Starts a sample encode for `verb`, if it's a video preset (for the
    /// size guess and for comparing).
    fn ensure_preview(&mut self, verb: Verb, cx: &mut Context<Self>) {
        if verb.plan().is_none() {
            return;
        }
        let Some(first) = self.media().find(|m| verb.fits(m)).cloned() else { return };
        let trim = self.trim_for(&first);
        if self.previews.get(&verb).is_some_and(|p| p.trim == trim && p.path == first.path) {
            return;
        }
        // With several files, the first one's sample stands for them all,
        // scaled by their total length.
        let total: f64 = self.media().filter(|m| verb.fits(m)).map(|m| self.trim_for(m).length(m)).sum();
        let path = first.path.clone();
        self.previews.insert(verb, Preview { path: path.clone(), trim, result: None });
        cx.spawn(async move |this, cx| {
            let m = first.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let sample = job::sample(&m, verb, &trim, None).map_err(|e| format!("{e:#}"))?;
                    let one = trim.length(&m).max(0.1);
                    let bytes = (sample.estimate(&m, &trim) as f64 * total / one) as u64;
                    Ok((bytes, Arc::new(sample)))
                })
                .await;
            this.update(cx, |s, cx| {
                // Only if it's still for this file and this cut.
                if let Some(p) = s.previews.get_mut(&verb)
                    && p.trim == trim
                    && p.path == path
                {
                    p.result = Some(result);
                }
                s.refresh_compare(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if let Some(verb) = self.selected {
            self.run(Action::Verb(verb, self.trim), cx);
            self.compare = None;
        }
    }

    fn run(&mut self, action: Action, cx: &mut Context<Self>) {
        // A name being typed counts, Enter or not.
        if let Some(n) = self.naming.take()
            && let Some((verb, input, _)) = self.naming_target()
        {
            let text = n.text.trim().to_string();
            self.custom_name = (!text.is_empty()).then_some((verb, input, text));
        }
        let jobs: Vec<(PathBuf, Action)> = match &action {
            Action::Verb(v, _) => self
                .media()
                .filter(|m| v.fits(m))
                .map(|m| (m.path.clone(), Action::Verb(*v, self.trim_for(m))))
                .collect(),
            Action::Send(_) => Vec::new(),
            Action::Join(parts) => parts.first().map(|(p, _)| (p.clone(), action.clone())).into_iter().collect(),
        };
        let single = jobs.len() == 1;
        let names: Vec<Option<String>> = jobs
            .iter()
            .map(|(input, action)| match action {
                Action::Verb(v, _) if single => self.name_for(*v, input),
                _ => None,
            })
            .collect();
        self.naming = None;
        self.batch.update(cx, |b, cx| {
            for ((input, action), name) in jobs.into_iter().zip(names) {
                b.add_named(input, action, name, cx);
            }
        });
    }

    /// The name the user gave `verb`'s result from `input`, if they did.
    fn name_for(&self, verb: Verb, input: &std::path::Path) -> Option<String> {
        self.custom_name.as_ref().filter(|(v, p, _)| *v == verb && p == input).map(|(_, _, n)| n.clone())
    }

    /// When one file is going through the chosen verb: it, and where the
    /// result will go.
    fn naming_target(&self) -> Option<(Verb, PathBuf, PathBuf)> {
        let verb = self.selected?;
        let mut fitting = self.media().filter(|m| verb.fits(m));
        let m = fitting.next()?;
        if fitting.next().is_some() {
            return None;
        }
        let name = self.name_for(verb, &m.path);
        let out = verb.output_named(&m.path, &self.trim_for(m), name.as_deref());
        Some((verb, m.path.clone(), out))
    }

    fn open_naming(&mut self, cx: &mut Context<Self>) {
        let Some((_, _, out)) = self.naming_target() else { return };
        let text = out.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let cursor = text.chars().count();
        self.naming = Some(Naming { text, cursor, fresh: true });
        cx.notify();
    }

    /// Keys while the name field is open. True if it took the key.
    fn naming_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(n) = &mut self.naming else { return false };
        let ks = &ev.keystroke;
        let byte = |text: &str, c: usize| text.char_indices().nth(c).map_or(text.len(), |(i, _)| i);
        let typed: Option<String> = if ks.modifiers.control && ks.key == "v" {
            cx.read_from_clipboard().and_then(|c| c.text()).map(|t| t.replace(['\n', '/'], " "))
        } else if ks.modifiers.control || ks.modifiers.platform {
            None
        } else {
            ks.key_char.clone().filter(|c| !c.chars().any(char::is_control))
        };
        match ks.key.as_str() {
            "escape" => self.naming = None,
            "enter" => {
                let text = n.text.trim().to_string();
                if let Some((verb, input, _)) = self.naming_target() {
                    self.custom_name = (!text.is_empty()).then_some((verb, input, text));
                }
                self.naming = None;
            }
            "backspace" if n.fresh => {
                n.text.clear();
                n.cursor = 0;
            }
            "backspace" if n.cursor > 0 => {
                let (a, b) = (byte(&n.text, n.cursor - 1), byte(&n.text, n.cursor));
                n.text.replace_range(a..b, "");
                n.cursor -= 1;
            }
            "delete" if n.cursor < n.text.chars().count() => {
                let (a, b) = (byte(&n.text, n.cursor), byte(&n.text, n.cursor + 1));
                n.text.replace_range(a..b, "");
            }
            "left" => n.cursor = n.cursor.saturating_sub(1),
            "right" => n.cursor = (n.cursor + 1).min(n.text.chars().count()),
            "home" => n.cursor = 0,
            "end" => n.cursor = n.text.chars().count(),
            "a" if ks.modifiers.control => n.fresh = true,
            _ => {
                if let Some(t) = typed {
                    if n.fresh {
                        n.text.clear();
                        n.cursor = 0;
                    }
                    let at = byte(&n.text, n.cursor);
                    n.text.insert_str(at, &t);
                    n.cursor += t.chars().count();
                }
            }
        }
        if let Some(n) = &mut self.naming
            && ks.key != "a"
        {
            n.fresh = false;
        }
        cx.notify();
        true
    }

    /// What "Upload to …" sends: the last run's results if there are any,
    /// otherwise the files themselves.
    // -------------------------------------------------------------- compare

    fn open_compare(&mut self, cx: &mut Context<Self>) {
        let Some(verb) = self.selected else { return };
        if verb.plan().is_none() {
            return;
        }
        // At 100%: in the whole frame, shrunk to fit, they look alike.
        let view = self.compare.as_ref().map_or(View::Actual, |c| c.view);
        self.compare = Some(Compare { verb, view, before: None, after: None, error: None, split: 0.5, loaded_for: None });
        self.ensure_preview(verb, cx);
        self.refresh_compare(cx);
        cx.notify();
    }

    /// Loads the compare frames once the sample is ready.
    fn refresh_compare(&mut self, cx: &mut Context<Self>) {
        let Some(verb) = self.compare.as_ref().map(|c| c.verb) else { return };
        let Some(m) = self.media().find(|m| verb.fits(m)).cloned() else { return };
        let Some(c) = &mut self.compare else { return };
        let Some(preview) = self.previews.get(&c.verb).filter(|p| p.path == m.path) else { return };
        let sample = match &preview.result {
            Some(Ok((_, sample))) => sample.clone(),
            Some(Err(e)) => {
                c.error = Some(e.clone());
                return;
            }
            None => return,
        };
        let key = (Arc::as_ptr(&sample) as usize) ^ (c.view == View::Actual) as usize;
        if c.loaded_for == Some(key) {
            return;
        }
        c.loaded_for = Some(key);
        c.before = None;
        c.after = None;
        c.error = None;
        let view = c.view;
        cx.spawn(async move |this, cx| {
            let frames = cx
                .background_executor()
                .spawn(async move {
                    let (w, h) = (COMPARE.0 as usize, COMPARE.1 as usize);
                    let mid = sample.secs / 2.0;
                    let made = media::probe(&sample.path)?;
                    frames::compare_pair(
                        &m.path,
                        sample.at + mid,
                        &sample.path,
                        mid,
                        (m.width, m.height),
                        (made.width, made.height),
                        view,
                        w,
                        h,
                    )
                })
                .await;
            this.update(cx, |s, cx| {
                if let Some(c) = &mut s.compare
                    && c.verb == verb
                    && c.view == view
                {
                    match frames {
                        Ok((b, a)) => {
                            c.before = Some(b.render_image());
                            c.after = Some(a.render_image());
                        }
                        Err(e) => c.error = Some(format!("{e:#}")),
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn toggle_compare_view(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = &mut self.compare {
            c.view = if c.view == View::Whole { View::Actual } else { View::Whole };
            c.error = None;
        }
        self.refresh_compare(cx);
        cx.notify();
    }

    // ------------------------------------------------------------- trimming

    fn strip_geometry(&self) -> (f32, f32, f32) {
        let (w, h) = self.viewport;
        let width = CELL.0 * STRIP_CELLS as f32;
        let x0 = (w - width) / 2.0;
        let y = strip_top(w, h);
        // In the theatre it's the timeline along the bottom.
        let k = ease_out(self.theatre_k);
        let (tx, ty, tw) = if self.single_timed().is_some_and(|m| m.kind == Kind::Audio) {
            let (x, y, ww, _) = audio_wave_rect(w, h);
            (x, y, ww)
        } else {
            theatre_strip(w, h)
        };
        (lerp(x0, tx, k), lerp(y, ty, k), lerp(width, tw, k))
    }

    fn strip_time(&self, x: f32) -> Option<f64> {
        let m = self.single_timed()?;
        let (x0, _, width) = self.strip_geometry();
        Some((((x - x0) / width).clamp(0.0, 1.0) as f64) * m.duration)
    }

    fn drag_trim(&mut self, x: f32, cx: &mut Context<Self>) {
        let (Some(handle), Some(t), Some(m)) = (self.dragging, self.strip_time(x), self.single_timed()) else { return };
        let duration = m.duration;
        let min_len = 0.5_f64.min(duration);
        let end = self.trim.end.unwrap_or(duration);
        match handle {
            Handle::Start => {
                self.trim.start = t.min(end - min_len).max(0.0);
                if self.trim.start < 0.05 {
                    self.trim.start = 0.0;
                }
                self.playhead = self.trim.start;
            }
            Handle::End => {
                let e = t.max(self.trim.start + min_len).min(duration);
                self.trim.end = if e >= duration - 0.05 { None } else { Some(e) };
                // Just inside the end, so the last kept frame shows.
                self.playhead = (e - 0.04).max(self.trim.start);
            }
            Handle::Playhead => self.playhead = t,
        }
        self.moved_at = Instant::now();
        cx.notify();
    }

    // ------------------------------------------------------------ animation

    /// Something's being worked out and there's no telling how long: a
    /// sample being made, compare pictures being fetched, a job that can't
    /// count (an upload, the speech model loading).
    fn waiting(&self, cx: &App) -> bool {
        let sampling = self.selected.is_some_and(|v| self.previews.get(&v).is_some_and(|p| p.result.is_none()));
        let comparing = self.compare.as_ref().is_some_and(|c| c.before.is_none() && c.error.is_none());
        let uncertain = self.batch.read(cx).tasks.iter().any(|t| matches!(t.state, State::Running(None)));
        let testing = self.card.as_ref().is_some_and(|c| matches!(c.status, Some(None)));
        sampling || comparing || uncertain || testing
    }

    fn animate(&mut self, cx: &mut Context<Self>) -> f32 {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.1);
        self.last = now;
        let t = self.started.elapsed().as_secs_f32();
        let batch = self.batch.read(cx);
        let busy = !batch.idle();
        let dragging = cx.has_active_drag();
        let open = !self.files.is_empty() || busy;

        let activity = if dragging {
            0.9
        } else if busy {
            0.55
        } else if self.bubble_hovered && !open {
            0.3
        } else if open {
            0.25
        } else {
            0.14
        };
        ease(&mut self.activity, activity, 3.0, dt);
        ease(&mut self.swell, if dragging { 1.0 } else { 0.0 }, 6.0, dt);
        self.flow += dt * (0.6 + 3.0 * self.activity);
        // The panel blooms open, and folds away a little quicker.
        let target = if open { 1.0 } else { 0.0 };
        let rate = if open { 3.2 } else { 4.5 };
        ease(&mut self.reveal, target, rate, dt);
        if (self.reveal - target).abs() < 0.002 {
            self.reveal = target;
        }
        ease(&mut self.thumb_alpha, if self.thumb.is_some() { 1.0 } else { 0.0 }, 2.0, dt);
        ease(&mut self.theatre_k, if self.theatre { 1.0 } else { 0.0 }, 5.0, dt);
        if (self.theatre_k - if self.theatre { 1.0 } else { 0.0 }).abs() < 0.002 {
            self.theatre_k = if self.theatre { 1.0 } else { 0.0 };
        }

        let fill = if busy {
            0.04 + 0.96 * batch.progress()
        } else if self.finished_at.is_some_and(|at| at.elapsed().as_secs_f32() < 1.4) {
            1.0
        } else {
            0.0
        };
        let rate = if fill > self.fill { 4.0 } else { 1.2 };
        ease(&mut self.fill, fill, rate, dt);
        let waiting = self.waiting(cx);
        ease(&mut self.waiting_k, if waiting { 1.0 } else { 0.0 }, 3.0, dt);
        if self.waiting_k > 0.01 {
            self.activity = self.activity.max(0.85 * self.waiting_k);
        }

        let kinds: Vec<Kind> = self.media().map(|m| m.kind).collect();
        let hue = match kinds.first() {
            Some(k) if kinds.iter().all(|x| x == k) => k.hue(),
            Some(_) => 0.92,
            None => 0.6,
        };
        let mut d = (hue - self.hue).rem_euclid(1.0);
        if d > 0.5 {
            d -= 1.0;
        }
        self.hue = (self.hue + d * (1.0 - (-2.0 * dt).exp())).rem_euclid(1.0);
        t
    }

    // -------------------------------------------------------------- theatre

    fn enter_theatre(&mut self) {
        if self.single_timed().is_some() {
            self.theatre = true;
            self.compare = None;
        }
    }

    fn leave_theatre(&mut self) {
        self.theatre = false;
        self.player = None;
    }

    /// The kept part, as (start, end) seconds.
    fn cut(&self) -> (f64, f64) {
        let duration = self.single_timed().map_or(0.0, |m| m.duration);
        (self.trim.start, self.trim.end.unwrap_or(duration))
    }

    fn pause(&mut self) {
        if let Some(p) = self.player.take() {
            self.playhead = p.position();
            self.moved_at = Instant::now();
        }
    }

    /// Plays from the playhead (from the cut's start if it's outside it).
    fn play(&mut self, window: &Window) {
        let Some(m) = self.single_timed().cloned() else { return };
        let (start, end) = self.cut();
        if self.playhead < start || self.playhead >= end - 0.05 {
            self.playhead = start;
        }
        let (vw, vh) = self.video_pixels(&m, window);
        match Player::start(&m, self.playhead, vw, vh) {
            Ok(p) => self.player = Some(p),
            Err(e) => eprintln!("medipulator: can't play: {e:#}"),
        }
    }

    fn toggle_play(&mut self, window: &Window) {
        if self.player.is_some() {
            self.pause();
        } else {
            self.play(window);
        }
    }

    /// Moves the playhead (pausing).
    fn seek(&mut self, t: f64) {
        self.pause();
        let duration = self.single_timed().map_or(0.0, |m| m.duration);
        self.playhead = t.clamp(0.0, (duration - 0.04).max(0.0));
        self.moved_at = Instant::now();
    }

    /// The video's size in device pixels where it's shown (at most 1080p:
    /// enough to judge, light to decode).
    fn video_pixels(&self, m: &Media, window: &Window) -> (usize, usize) {
        let (_, _, rw, rh) = video_rect(self.viewport.0, self.viewport.1);
        let scale = window.scale_factor();
        player::fit(m.width, m.height, (rw * scale).min(1920.0), (rh * scale).min(1080.0))
    }

    /// Each frame in the theatre: advances playback, or fetches the frame
    /// at the playhead (proxy at once, the exact one once it rests).
    fn update_video(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.theatre_k <= 0.0 {
            return;
        }
        let Some(m) = self.single_timed().cloned() else { return };
        let audio_only = m.kind != Kind::Video;
        let (start, end) = self.cut();
        if let Some(p) = &mut self.player {
            let pos = p.position();
            if pos >= end {
                // Loop the cut.
                self.player = None;
                self.playhead = start;
                self.play(window);
                return;
            }
            self.playhead = pos;
            if audio_only {
                return;
            }
            if let Some((at, pic)) = p.picture() {
                self.shown = Some(Shown { image: pic.render_image(), at, exact: true });
            }
            return;
        }
        if audio_only {
            return;
        }
        let t = self.playhead;
        let current = self.shown.as_ref().is_some_and(|s| (s.at - t).abs() < 1e-6);
        if !current {
            if let Some(pic) = self.proxy.as_ref().and_then(|p| p.at(t)) {
                self.shown = Some(Shown { image: pic.render_image(), at: t, exact: false });
            } else if !self.quick_busy {
                // The proxy hasn't got here yet: the nearest keyframe.
                self.quick_busy = true;
                let path = m.path.clone();
                let (w, h) = player::fit(m.width, m.height, 512.0, 288.0);
                cx.spawn(async move |this, cx| {
                    let pic = cx.background_executor().spawn(async move { frames::quick(&path, t, w, h) }).await;
                    this.update(cx, |s, cx| {
                        s.quick_busy = false;
                        if let Ok(pic) = pic
                            && s.player.is_none()
                            && !s.shown.as_ref().is_some_and(|x| x.exact && (x.at - s.playhead).abs() < 1e-6)
                        {
                            s.shown = Some(Shown { image: pic.render_image(), at: t, exact: false });
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
        }
        // Resting: the exact, sharp frame.
        let sharp = self.shown.as_ref().is_some_and(|s| s.exact && (s.at - t).abs() < 1e-6);
        if !sharp && self.moved_at.elapsed().as_secs_f32() > 0.25 && self.exact_for != Some(t) {
            self.exact_for = Some(t);
            let (w, h) = self.video_pixels(&m, window);
            let path = m.path.clone();
            cx.spawn(async move |this, cx| {
                let pic = cx.background_executor().spawn(async move { frames::exact(&path, t, w, h) }).await;
                this.update(cx, |s, cx| {
                    if let Ok(pic) = pic
                        && s.player.is_none()
                        && (s.playhead - t).abs() < 1e-6
                    {
                        s.shown = Some(Shown { image: pic.render_image(), at: t, exact: true });
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    /// Grows the window when there's something to show, and shrinks it back
    /// to the bubble once the panel has folded away.
    fn fit_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = !self.files.is_empty() || !self.batch.read(cx).idle();
        let video = self.single_timed().filter(|m| m.kind == Kind::Video).map(|m| (m.width, m.height));
        let want = match video {
            // In the theatre the window takes the video's shape, so the
            // picture runs to its edges.
            Some((vw, vh)) if self.theatre => theatre_size(vw, vh, cx),
            _ if open || self.reveal > 0.01 => full_size(cx),
            _ => COMPACT,
        };
        // Maximised (or full screen): the user chose the size.
        if window.is_maximized() || window.is_fullscreen() {
            return;
        }
        if want != self.window_size {
            window.resize(size(px(want.0), px(want.1)));
            self.window_size = want;
        }
    }
}

/// The theatre's timeline over the video's lower edge: (left, top, width).
fn theatre_strip(w: f32, h: f32) -> (f32, f32, f32) {
    (40.0, h - 30.0 - THEATRE_WAVE - 8.0 - CELL.1, w - 80.0)
}

/// The waveform's height under the filmstrip in the theatre.
const THEATRE_WAVE: f32 = 64.0;
/// The panel's corner radius (the video's corners follow it).
const PANEL_RADIUS: f32 = 26.0;

/// Where the video goes in the theatre: the whole panel.
fn video_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    (6.0, 6.0, w - 12.0, h - 12.0)
}

/// For a recording, the waveform fills the middle of the theatre.
fn audio_wave_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    (40.0, h * 0.2, w - 80.0, h * 0.5)
}

/// The window in the theatre: the video's shape, as big as fits.
fn theatre_size(vw: u32, vh: u32, cx: &App) -> (f32, f32) {
    let (mut bw, mut bh) = (1280.0_f32, 860.0_f32);
    if let Some(display) = cx.primary_display() {
        let screen = display.bounds().size;
        bw = bw.min(f32::from(screen.width) * 0.9);
        bh = bh.min(f32::from(screen.height) * 0.86);
    }
    let (w, h) = player::fit(vw, vh, bw - 12.0, bh - 12.0);
    // Never too narrow for the timeline.
    ((w as f32 + 12.0).max(720.0), h as f32 + 12.0)
}

fn clock(secs: f64) -> String {
    let s = secs.max(0.0);
    format!("{}:{:04.1}", (s / 60.0) as u64, s % 60.0)
}

/// Where the filmstrip sits (outside the theatre): below the bubble, and
/// clear of the job list at the bottom.
fn strip_top(w: f32, h: f32) -> f32 {
    let (_, by) = bubble_centre(w, h);
    (h - 200.0).min(by + RADIUS + 170.0)
}

fn bubble_centre(w: f32, h: f32) -> (f32, f32) {
    // In the middle, so the bubble stays put on screen as the window grows
    // round it (the GNOME extension keeps the window's centre still).
    (w / 2.0, h / 2.0 - 30.0 * (h / FULL.1).min(1.0))
}

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.animate(cx);
        self.fit_window(window, cx);
        window.request_animation_frame();

        let viewport = window.viewport_size();
        let (w, h) = (f32::from(viewport.width), f32::from(viewport.height));
        self.viewport = (w, h);
        // The window may not have resized yet: lay out for what it is.
        let compact = w < 500.0;
        let (bx, by) = if compact { (w / 2.0, h / 2.0) } else { bubble_centre(w, h) };
        let reveal = if compact { 0.0 } else { self.reveal };
        let shown = smoothstep(0.35, 1.0, reveal);
        // A card or the comparison: the bubble floats up above it.
        let comparing = self.compare.is_some() || self.card.is_some();

        let base_r = COMPACT_RADIUS + (RADIUS - COMPACT_RADIUS) * reveal;
        self.update_video(window, cx);
        let tk = ease_out(self.theatre_k);
        let calm = 1.0 - tk;
        // Waiting: the bubble breathes.
        let breath = 1.0 + 0.06 * self.waiting_k * (t * std::f32::consts::TAU * 0.8).sin();
        let radius = base_r * (1.0 + 0.1 * self.swell) * breath * if comparing { 0.4 } else { 1.0 };
        let by_draw = if comparing { 30.0 + radius + 20.0 } else { by };
        // In the theatre the bubble floats up to the corner: the way back.
        let radius = lerp(radius, 15.0, tk);
        let bx = lerp(bx, 36.0, tk);
        let by_draw = lerp(by_draw, 34.0, tk);
        let thumb = self.thumb.clone();
        let look = Look {
            activity: self.activity,
            hue: self.hue,
            tint: if self.files.is_empty() { 0.0 } else { 0.18 },
            glass: if self.files.is_empty() { 0.55 } else { 0.15 },
            fill: self.fill,
            opacity: 1.0,
            flow: self.flow,
            t,
        };
        let thumb_alpha = self.thumb_alpha * 0.9;
        let cache = self.cache.clone();

        // The panel: a dark rounded sheet growing out of the bubble.
        let panel = {
            let k = ease_out(reveal);
            let (pw, ph) = (lerp(radius * 2.0, w - 12.0, k), lerp(radius * 2.0, h - 12.0, k));
            let r = lerp(radius, PANEL_RADIUS, k);
            div()
                .absolute()
                .left(px(lerp(bx, w / 2.0, k) - pw / 2.0))
                .top(px(lerp(by, h / 2.0, k) - ph / 2.0))
                .w(px(pw))
                .h(px(ph))
                .rounded(px(r))
                .bg(hsla(BG.0, BG.1, BG.2, 0.97 * smoothstep(0.0, 0.25, reveal)))
                .border_1()
                .border_color(white(0.07 * reveal))
        };

        let bubble = canvas(|_, _, _| {}, move |_, _, window, _| {
            let inside = thumb.as_deref().map(|p| (p, thumb_alpha));
            paint::bubble_with(window, bx, by_draw, radius, look, inside, &cache);
        })
        .absolute()
        .size_full();

        // Pointer moves and releases anywhere in the window (not only over
        // what's under the pointer, which may block them): trim drags,
        // dragging the window by the bubble, the compare split.
        let me = cx.entity().downgrade();
        let listeners = canvas(|_, _, _| {}, move |_, _, window, _| {
            let this = me.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble {
                    this.update(cx, |s, cx| s.on_pointer_move(ev, window, cx)).ok();
                }
            });
            let this = me.clone();
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && ev.button == MouseButton::Left {
                    this.update(cx, |s, cx| {
                        if s.dragging.take().is_some() {
                            s.on_trim_done(cx);
                        }
                    })
                    .ok();
                }
            });
        })
        .absolute()
        .size_full();

        let mut root = div()
            .id("studio")
            .track_focus(&self.focus_handle)
            .size_full()
            .relative()
            .font_family(FONT)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.on_key(ev, window, cx)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.add_files(paths.paths().to_vec(), cx);
            }))
            .child(listeners)
            .child(panel);
        // The bubble goes on top of everything (in the theatre it's the way
        // back, in the corner over the video).
        let bubble_hit = div()
                    .id("bubble")
                    .absolute()
                    .left(px(bx - radius))
                    .top(px(by_draw - radius))
                    .size(px(radius * 2.0))
                    .rounded_full()
                    .cursor_pointer()
                    .on_hover(cx.listener(|this, over: &bool, _, cx| {
                        this.bubble_hovered = *over;
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, _, _| {
                            this.press = Some(ev.position);
                            this.press_shift = ev.modifiers.shift;
                        }),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.press.take().is_none() {
                            return;
                        }
                        if this.theatre {
                            this.leave_theatre();
                        } else if this.card.is_some() {
                            this.card = None;
                        } else if this.compare.is_some() {
                            this.compare = None;
                        } else if this.files.is_empty() {
                            this.choose_files(this.press_shift, cx);
                        } else if this.selected.is_some() {
                            this.start(cx);
                        }
                        cx.notify();
                    }));

        if reveal < 0.5 && !comparing {
            root = root.children(self.compact_extras(bx, by, radius, 1.0 - reveal * 2.0, cx));
        }
        if shown > 0.0 {
            let (bx, _) = bubble_centre(w, h);
            if self.card.is_some() {
                root = root.children(self.card_view(w, shown, cx));
            } else if comparing {
                root = root.child(self.compare_view(w, shown, cx));
            } else {
                if calm > 0.0 {
                    let base_radius = COMPACT_RADIUS + (RADIUS - COMPACT_RADIUS) * reveal;
                    root = root.child(self.header(w, by, base_radius, shown * calm));
                    if let Some(tray) = self.tray(w, cx) {
                        root = root.child(div().opacity(shown * calm).child(tray));
                    }
                    root = root.children(self.droplets(bx, by, reveal, shown * calm, cx));
                    root = root.children(self.action_row(bx, by, shown * calm, cx));
                }
                if tk > 0.0 {
                    root = root.children(self.theatre_view(w, h, tk, cx));
                }
                root = root.children(self.timeline(t, w, h, shown, cx));
            }
            if calm > 0.0 {
                root = root.child(self.task_list(t, w, h, shown * calm, cx));
            }
            if calm > 0.5 {
                root = root.children(self.corner_buttons(w, shown, cx));
            }
        }
        root.child(bubble).child(bubble_hit.occlude().on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
            this.add_files(paths.paths().to_vec(), cx)
        })))
    }
}

impl Studio {
    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.card_key(ev, cx) || self.naming_key(ev, cx) {
            return;
        }
        let key = ev.keystroke.key.as_str();
        if key == "tab" && self.files.len() > 1 {
            let n = self.files.len();
            let next = if ev.keystroke.modifiers.shift { (self.focus + n - 1) % n } else { (self.focus + 1) % n };
            let theatre = self.theatre;
            self.focus_file(next, cx);
            if theatre {
                self.enter_theatre();
            }
            cx.notify();
            return;
        }
        if ev.keystroke.modifiers.control && (key == "left" || key == "right") {
            self.move_focused(if key == "left" { -1 } else { 1 }, cx);
            return;
        }
        if self.theatre {
            let shift = ev.keystroke.modifiers.shift;
            let (start, end) = self.cut();
            let duration = self.single_timed().map_or(0.0, |m| m.duration);
            match ev.keystroke.key.as_str() {
                "space" => self.toggle_play(window),
                "escape" | "enter" => self.leave_theatre(),
                "left" => self.seek(self.playhead - if shift { 5.0 } else { 1.0 }),
                "right" => self.seek(self.playhead + if shift { 5.0 } else { 1.0 }),
                "home" => self.seek(start),
                "end" => self.seek(end - 0.04),
                "i" => {
                    self.pause();
                    if self.playhead < end - 0.5 {
                        self.trim.start = if self.playhead < 0.05 { 0.0 } else { self.playhead };
                        self.on_trim_done(cx);
                    }
                }
                "o" => {
                    self.pause();
                    if self.playhead > start + 0.5 {
                        let e = self.playhead;
                        self.trim.end = if e >= duration - 0.05 { None } else { Some(e) };
                        self.on_trim_done(cx);
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        match ev.keystroke.key.as_str() {
            "space" if self.compare.is_none() && self.single_timed().is_some() => {
                self.enter_theatre();
                self.play(window);
            }
            "escape" => {
                if self.compare.is_some() {
                    self.compare = None;
                } else if self.selected.is_some() {
                    self.selected = None;
                } else if !self.files.is_empty() {
                    self.clear(cx);
                } else {
                    window.remove_window();
                }
            }
            "enter" => {
                if self.selected.is_some() {
                    self.start(cx);
                }
            }
            "z" if self.compare.is_some() => self.toggle_compare_view(cx),
            "c" if self.selected.is_some() && self.compare.is_none() => self.open_compare(cx),
            "backspace" | "delete" => self.clear(cx),
            "o" if ev.keystroke.modifiers.control => self.choose_files(ev.keystroke.modifiers.shift, cx),
            _ => {}
        }
        cx.notify();
    }

    fn on_pointer_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let held = ev.pressed_button == Some(MouseButton::Left);
        if self.dragging.is_some() {
            if held {
                self.drag_trim(f32::from(ev.position.x), cx);
            } else {
                self.dragging = None;
                self.on_trim_done(cx);
            }
        }
        if let Some(start) = self.press
            && held
        {
            let d = ev.position - start;
            if f32::from(d.x).abs() + f32::from(d.y).abs() > 5.0 {
                self.press = None;
                window.start_window_move();
            }
        }
        if let Some(c) = &mut self.compare {
            let x0 = (self.viewport.0 - COMPARE.0) / 2.0;
            c.split = ((f32::from(ev.position.x) - x0) / COMPARE.0).clamp(0.0, 1.0);
        }
    }

    fn on_trim_done(&mut self, cx: &mut Context<Self>) {
        if let Some(v) = self.selected {
            self.ensure_preview(v, cx);
        }
        cx.notify();
    }

    /// While it's only the bubble: a close button and a hint, on hover.
    fn compact_extras(&self, bx: f32, by: f32, radius: f32, alpha: f32, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let dragging = cx.has_active_drag();
        let a = alpha * if self.bubble_hovered || dragging { 1.0 } else { 0.0 };
        let hint = if dragging { "let go" } else { "drop · click for files\nshift-click for a folder" };
        vec![
            div()
                .absolute()
                .left(px(bx - 110.0))
                .top(px(by + radius * 0.36))
                .w(px(220.0))
                .text_center()
                .text_size(px(11.5))
                .font_family(FONT)
                .text_color(white(0.8 * a))
                .child(hint)
                .into_any_element(),
            div()
                .id("close-compact")
                .absolute()
                .left(px(bx + radius * 0.68))
                .top(px(by - radius * 0.92))
                .size(px(22.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(hsla(0.0, 0.0, 0.05, 0.75 * a))
                .text_size(px(13.0))
                .text_color(white(0.7 * a))
                .occlude()
                // Anything that blocks what's beneath it must take dropped files too.
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
                .cursor_pointer()
                .on_click(|_, window, _| window.remove_window())
                .child("×")
                .into_any_element(),
        ]
    }

    fn header(&self, w: f32, by: f32, radius: f32, shown: f32) -> impl IntoElement {
        let (title, detail) = self.summary();
        div()
            .absolute()
            .top(px((by - radius - 108.0).max(26.0)))
            .left_0()
            .w(px(w))
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .opacity(shown)
            .child(div().max_w(px(w * 0.4)).truncate().text_size(px(17.0)).text_color(white(0.88)).child(title))
            .child(div().text_size(px(12.5)).text_color(white(0.45)).child(detail))
    }

    /// With several files: a chip for each. Click one to work on it (its
    /// timeline, its cut); × takes it out. Tab cycles; Ctrl+←/→ reorders.
    fn tray(&self, w: f32, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if self.files.len() < 2 {
            return None;
        }
        // Along the top edge, like tabs, between "clear" and ×: clear of the
        // droplets at any size. As many chips as fit; the chosen one always
        // among them.
        let room = w - 200.0;
        let shown = (((room - 60.0) / 196.0) as usize).max(2);
        let first = self.focus.saturating_sub(shown / 2).min(self.files.len().saturating_sub(shown));
        let accent = hsla(self.hue, 0.7, 0.68, 1.0);
        let mut row = div()
            .absolute()
            .top(px(14.0))
            .left(px(100.0))
            .w(px(room))
            .flex()
            .justify_center()
            .items_center()
            .gap_2();
        if first > 0 {
            row = row.child(div().text_size(px(11.5)).text_color(white(0.35)).child(format!("+{first}")));
        }
        for (i, f) in self.files.iter().enumerate().skip(first).take(shown) {
            let chosen = i == self.focus;
            let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let (dot, trimmed) = match &f.media {
                Some(Ok(m)) => (hsla(m.kind.hue(), 0.75, 0.62, 1.0), !self.trim_for(m).is_whole()),
                Some(Err(_)) => (hsla(0.0, 0.0, 0.4, 1.0), false),
                None => (white(0.2), false),
            };
            row = row.child(
                div()
                    .id(("chip", i))
                    .group("chip")
                    .h(px(26.0))
                    .pl_2()
                    .pr_1()
                    .rounded(px(13.0))
                    .flex()
                    .items_center()
                    .gap_1()
                    .bg(if chosen { accent.opacity(0.16) } else { white(0.04) })
                    .border_1()
                    .border_color(if chosen { accent.opacity(0.75) } else { white(0.08) })
                    .occlude()
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.focus_file(i, cx)))
                    .child(div().size(px(7.0)).rounded_full().bg(dot))
                    .child(
                        div()
                            .max_w(px(150.0))
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(if chosen { white(0.92) } else { white(0.6) })
                            .child(name),
                    )
                    .when(trimmed, |d| d.child(div().text_size(px(11.0)).text_color(accent).child("✂")))
                    .child(
                        div()
                            .id(("chip-x", i))
                            .size(px(18.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.0))
                            .text_color(white(0.3))
                            .hover(|s| s.text_color(white(0.9)).bg(white(0.08)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.remove_file(i, cx);
                            }))
                            .child("×"),
                    ),
            );
        }
        let hidden = self.files.len().saturating_sub(first + shown);
        if hidden > 0 {
            row = row.child(div().text_size(px(11.5)).text_color(white(0.35)).child(format!("+{hidden}")));
        }
        Some(row.into_any_element())
    }

    fn summary(&self) -> (String, String) {
        if self.files.is_empty() {
            return (String::new(), String::new());
        }
        let probing = self.files.iter().filter(|f| f.media.is_none()).count();
        let mut counts: Vec<(Kind, usize)> = Vec::new();
        for m in self.media() {
            match counts.iter_mut().find(|(k, _)| *k == m.kind) {
                Some((_, n)) => *n += 1,
                None => counts.push((m.kind, 1)),
            }
        }
        let title = if self.files.len() == 1 {
            self.files[0].path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            counts.iter().map(|(k, n)| format!("{n} {}", k.noun(*n))).collect::<Vec<_>>().join(" · ")
        };
        let size: u64 = self.media().map(|m| m.size).sum();
        let duration: f64 = self.media().map(|m| m.duration).sum();
        let mut detail = vec![media::human_size(size)];
        if duration > 0.0 {
            detail.push(media::human_duration(duration));
        }
        if self.files.len() == 1
            && let Some(m) = self.media().next()
            && m.width > 0
        {
            detail.push(format!("{}×{}", m.width, m.height));
        }
        let bad = self.files.iter().filter(|f| matches!(f.media, Some(Err(_)))).count();
        if bad > 0 {
            detail.push(format!("{bad} not media"));
        }
        if probing > 0 {
            detail.push("looking…".into());
        }
        (title, detail.join(" · "))
    }

    /// Two columns either side of the bubble: "for …" and "into …".
    fn droplets(&self, bx: f32, by: f32, reveal: f32, shown: f32, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let busy = !self.batch.read(cx).idle();
        let mut out = Vec::new();
        // Left: what it's for, then where it goes. Right: what it becomes.
        let mut left: Vec<Entry> = self.presets().into_iter().map(|(a, c, e)| Entry::Act(a, c, e)).collect();
        if !self.files.is_empty() {
            if !left.is_empty() {
                left.push(Entry::Heading("send to"));
            }
            left.extend((0..self.dests.len()).map(Entry::Place));
            left.push(Entry::AddPlace);
        }
        let right: Vec<Entry> = self.conversions().into_iter().map(|(a, c, e)| Entry::Act(a, c, e)).collect();
        let first_heading = |e: &[Entry]| if matches!(e.first(), Some(Entry::Place(_) | Entry::AddPlace)) { "send to" } else { "for" };
        let columns = [(-1.0, first_heading(&left), left), (1.0, "into", right)];
        let count_all: usize = columns.iter().map(|c| c.2.len()).sum();
        let total = self.media().count();
        let send_as = self.send_as();
        let accent = hsla(self.hue, 0.7, 0.7, 1.0);
        let mut index = 0;
        for (side, heading, entries) in columns {
            if entries.is_empty() {
                continue;
            }
            let rows = entries.len() as f32;
            let (pw, ph) = (196.0, 44.0);
            // The columns stand a little above the bubble's middle, and a long
            // one packs closer, to keep clear of the filmstrip below.
            let cy = by - 20.0;
            let room = strip_top(self.viewport.0, self.viewport.1) - 34.0 - ph / 2.0 - cy;
            let step = if rows > 1.0 { (2.0 * room / (rows - 1.0)).clamp(44.0, 52.0) } else { 52.0 };
            let half_span = (rows - 1.0) * step / 2.0;
            let top = cy - half_span;
            let column_x = |dy: f32| {
                // …and its curve flattens, so its ends don't touch the bubble.
                let (rx, ry) = (RADIUS + 190.0, (RADIUS + 230.0).max(half_span * 2.2));
                bx + side * rx * (1.0 - (dy / ry).powi(2)).max(0.0).sqrt()
            };
            let heading_at = |y: f32, text: &'static str| {
                div()
                    .absolute()
                    .left(px(column_x(y - cy) - pw / 2.0))
                    .top(px(y - 8.0))
                    .w(px(pw))
                    .text_center()
                    .text_size(px(11.0))
                    .text_color(white(0.3 * shown))
                    .child(text)
                    .into_any_element()
            };
            // The column's heading, above its first droplet.
            out.push(heading_at(top - ph / 2.0 - 16.0, heading));
            for (row, entry) in entries.into_iter().enumerate() {
                let y = top + row as f32 * step;
                if let Entry::Heading(text) = entry {
                    out.push(heading_at(y + 4.0, text));
                    continue;
                }
                let i = index;
                index += 1;
                // Each droplet flows out of the bubble, a beat after the last.
                // (The beats are spread over however many there are, so the
                // last one still arrives.)
                let beat = 0.25 * i as f32 / count_all.max(1) as f32;
                let k = ease_out(smoothstep(0.15 + beat, 0.75 + beat, reveal));
                let x = lerp(bx, column_x(y - cy), k) - pw / 2.0;
                let y = lerp(by, y, k) - ph / 2.0;
                let hovered = self.hovered == Some(i);
                let (label, hint, selected, faint): (SharedString, String, bool, bool) = match &entry {
                    Entry::Act(action, count, estimate) => {
                        let selected = matches!(action, Action::Verb(v, _) if self.selected == Some(*v));
                        let mut hint = match action {
                            Action::Verb(v, _) if v.listens() && crate::speech::model_dir().is_none() => {
                                format!("first time: fetches {}", crate::speech::MODEL_SIZE)
                            }
                            Action::Verb(v, _) => v.hint().to_string(),
                            Action::Join(parts) => format!("all {}, in this order", parts.len()),
                            Action::Send(_) => String::new(),
                        };
                        if let Some(bytes) = estimate {
                            hint = format!("≈ {}", media::human_size(*bytes));
                        } else if let Action::Verb(v, _) = action
                            && self.previews.get(v).is_some_and(|p| p.result.is_none())
                        {
                            hint = "weighing…".into();
                        }
                        if *count < total && matches!(action, Action::Verb(..)) {
                            hint = format!("{hint} · {count} of {total}");
                        }
                        (action.label().into(), hint, selected, false)
                    }
                    Entry::Place(d) => {
                        let hint = match send_as {
                            Some(v) => format!("as {}", v.label()),
                            None if total > 1 => "the originals".into(),
                            None => "the original".into(),
                        };
                        (self.dests[*d].name.clone().into(), hint, false, false)
                    }
                    Entry::AddPlace => ("+".into(), "add a place".into(), false, true),
                    Entry::Heading(_) => unreachable!(),
                };
                let dim = if busy && !hovered && !selected { 0.75 } else { 1.0 } * if faint && !hovered { 0.6 } else { 1.0 };
                let mut d = div()
                    .id(("droplet", i))
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(pw))
                    .h(px(ph))
                    .rounded(px(ph / 2.0))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .items_center()
                    .bg(if selected {
                        hsla(self.hue, 0.5, 0.5, 0.22)
                    } else if hovered {
                        white(0.08)
                    } else if faint {
                        white(0.0)
                    } else {
                        white(0.035)
                    })
                    .border_1()
                    .border_color(if selected {
                        accent.opacity(0.85)
                    } else if hovered {
                        accent.opacity(0.45)
                    } else {
                        white(0.07)
                    })
                    .opacity(dim * k * shown)
                    .occlude()
                    // Anything that blocks what's beneath it must take dropped files too.
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
                    .cursor_pointer()
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        if *over {
                            this.hovered = Some(i);
                        } else if this.hovered == Some(i) {
                            this.hovered = None;
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w_full()
                            .px_4()
                            .text_center()
                            .truncate()
                            .text_size(px(if faint { 18.0 } else { 14.0 }))
                            .text_color(white(0.92))
                            .child(label),
                    )
                    .child(
                        div()
                            .w_full()
                            .px_4()
                            .text_center()
                            .truncate()
                            .text_size(px(11.0))
                            .text_color(if selected { white(0.7) } else { white(0.42) })
                            .child(hint),
                    );
                d = match entry {
                    Entry::Act(action, ..) => d.on_click(cx.listener(move |this, _, _, cx| match &action {
                        Action::Verb(v, _) => this.select(*v, cx),
                        Action::Send(_) | Action::Join(_) => this.run(action.clone(), cx),
                    })),
                    Entry::Place(di) => d
                        .on_click(cx.listener(move |this, _, _, cx| this.send_to(di, cx)))
                        // Right-click, or the pencil: its settings.
                        .on_mouse_down(MouseButton::Right, cx.listener(move |this, _, _, cx| this.open_edit(Some(di), cx)))
                        .child(
                            div()
                                .id(("edit-place", di))
                                .absolute()
                                .right(px(12.0))
                                .top(px(13.0))
                                .size(px(18.0))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(11.0))
                                .text_color(white(if hovered { 0.55 } else { 0.0 }))
                                .hover(|s| s.text_color(white(0.95)).bg(white(0.1)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.open_edit(Some(di), cx);
                                }))
                                .child("✎"),
                        ),
                    Entry::AddPlace => d.on_click(cx.listener(|this, _, _, cx| this.open_edit(None, cx))),
                    Entry::Heading(_) => d,
                };
                out.push(d.into_any_element());
            }
        }
        out
    }

    // ---------------------------------------------------------------- send

    /// What a send makes first: the chosen verb, if it fits anything here.
    fn send_as(&self) -> Option<Verb> {
        self.selected.filter(|v| self.media().any(|m| v.fits(m)))
    }

    /// The send droplet: a card for places that want details, else go.
    fn send_to(&mut self, di: usize, cx: &mut Context<Self>) {
        let Some(d) = self.dests.get(di) else { return };
        if d.kind.has_details() {
            let one = self.media().count() == 1;
            let guess = self.media().next().map(|m| title_guess(&m.path)).unwrap_or_default();
            let mut fields = vec![
                CardField::new("Title", "", if one { guess } else { "each from its file name".into() }),
                CardField::new("Tags", "", "with spaces · the file name's are added too"),
                CardField::new("Caption", "", ""),
            ];
            fields[0].field.fresh = true;
            self.card = Some(Card { what: CardKind::Send(di), fields, focus: 0, kind: d.kind, status: None });
            cx.notify();
        } else {
            self.send_now(di, Details::default(), cx);
        }
    }

    fn send_now(&mut self, di: usize, details: Details, cx: &mut Context<Self>) {
        let Some(d) = self.dests.get(di).cloned() else { return };
        let first = self.send_as();
        let jobs: Vec<(PathBuf, Action)> = self
            .media()
            .filter(|m| first.is_none_or(|v| v.fits(m)))
            .map(|m| {
                let sending = Sending { dest: d.clone(), details: details.clone(), first: first.map(|v| (v, self.trim_for(m))) };
                (m.path.clone(), Action::Send(sending))
            })
            .collect();
        self.batch.update(cx, |b, cx| {
            for (input, action) in jobs {
                b.add(input, action, cx);
            }
        });
        self.card = None;
        cx.notify();
    }

    // ------------------------------------------------------- place settings

    fn open_edit(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let d = index.and_then(|i| self.dests.get(i)).cloned();
        let kind = d.as_ref().map_or(dest::Kind::Ftp, |d| d.kind);
        let d = d.unwrap_or(Destination {
            name: String::new(),
            kind,
            host: String::new(),
            user: String::new(),
            folder: String::new(),
            link: String::new(),
        });
        let has_pw = index.is_some() && dest::password(&d.name).is_some();
        let fields = if kind == dest::Kind::AllinGallery {
            vec![CardField::new("Name", &d.name, "AllinGallery"), CardField::new("Uploader", &d.host, "…/alg-upload.mjs")]
        } else {
            vec![
                CardField::new("Name", &d.name, "what to call it"),
                CardField::new("Server", &d.host, server_placeholder(kind)),
                CardField::new("User", &d.user, ""),
                CardField {
                    secret: true,
                    ..CardField::new("Password", "", if has_pw { "kept in the keyring" } else { "" })
                },
                CardField::new("Folder", &d.folder, "/ (the top)"),
                CardField::new("Web link", &d.link, "optional · where the files show up, https://…"),
            ]
        };
        self.card = Some(Card { what: CardKind::Edit(index), fields, focus: 0, kind, status: None });
        cx.notify();
    }

    /// The place as the card has it.
    fn card_place(card: &Card) -> Destination {
        let f = |label: &str| {
            card.fields.iter().find(|f| f.label == label).map(|f| f.field.text.trim().to_string()).unwrap_or_default()
        };
        Destination { name: f("Name"), kind: card.kind, host: f(if card.kind == dest::Kind::AllinGallery { "Uploader" } else { "Server" }), user: f("User"), folder: f("Folder"), link: f("Web link") }
    }

    fn card_password(card: &Card) -> Option<String> {
        card.fields.iter().find(|f| f.secret).map(|f| f.field.text.clone()).filter(|p| !p.is_empty())
    }

    fn test_place(&mut self, cx: &mut Context<Self>) {
        let Some(card) = &mut self.card else { return };
        let mut place = Self::card_place(card);
        let typed = Self::card_password(card);
        // An unchanged password: the one kept under its old name.
        if typed.is_none()
            && let CardKind::Edit(Some(i)) = card.what
            && let Some(old) = self.dests.get(i)
        {
            place.name = old.name.clone();
        }
        card.status = Some(None);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { place.test(typed.as_deref()).map_err(|e| format!("{e:#}")) })
                .await;
            this.update(cx, |s, cx| {
                if let Some(card) = &mut s.card {
                    card.status = Some(Some(result));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn save_place(&mut self, cx: &mut Context<Self>) {
        let Some(card) = &self.card else { return };
        let CardKind::Edit(index) = card.what else { return };
        let place = Self::card_place(card);
        let typed = Self::card_password(card);
        let fail = |s: &mut Self, msg: &str| {
            if let Some(c) = &mut s.card {
                c.status = Some(Some(Err(msg.into())));
            }
        };
        if place.name.is_empty() {
            return fail(self, "it needs a name");
        }
        if self.dests.iter().enumerate().any(|(i, d)| Some(i) != index && d.name.eq_ignore_ascii_case(&place.name)) {
            return fail(self, "there's already a place called that");
        }
        let old = index.and_then(|i| self.dests.get(i)).cloned();
        let password = typed.or_else(|| old.as_ref().and_then(|o| dest::password(&o.name)));
        if let Some(pw) = &password
            && let Err(e) = dest::set_password(&place.name, pw)
        {
            return fail(self, &format!("{e:#}"));
        }
        if let Some(o) = &old
            && o.name != place.name
        {
            dest::forget_password(&o.name);
        }
        match index {
            Some(i) => self.dests[i] = place,
            None => self.dests.push(place),
        }
        if let Err(e) = dest::save(&self.dests) {
            return fail(self, &format!("couldn't save: {e:#}"));
        }
        // Its "Send to …" in Nautilus.
        crate::desktop::refresh();
        self.card = None;
        cx.notify();
    }

    fn delete_place(&mut self, cx: &mut Context<Self>) {
        let Some(Card { what: CardKind::Edit(Some(i)), .. }) = self.card else { return };
        if i < self.dests.len() {
            let gone = self.dests.remove(i);
            dest::forget_password(&gone.name);
            dest::save(&self.dests).ok();
            crate::desktop::refresh();
        }
        self.card = None;
        cx.notify();
    }

    fn submit_card(&mut self, cx: &mut Context<Self>) {
        let Some(card) = &self.card else { return };
        match card.what {
            CardKind::Send(di) => {
                let t = |i: usize| card.fields.get(i).map(|f| f.field.text.clone()).unwrap_or_default();
                let details = Details { title: t(0), tags: t(1), caption: t(2) };
                self.send_now(di, details, cx);
            }
            CardKind::Edit(_) => self.save_place(cx),
        }
    }

    /// Keys while a card is open. True if it took the key.
    fn card_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(card) = &mut self.card else { return false };
        let n = card.fields.len();
        let Some(f) = card.fields.get_mut(card.focus) else { return false };
        match f.field.key(&ev.keystroke, || cx.read_from_clipboard().and_then(|c| c.text())) {
            Outcome::Escape => self.card = None,
            Outcome::Enter => self.submit_card(cx),
            Outcome::Tab(back) => {
                card.focus = if back { (card.focus + n - 1) % n } else { (card.focus + 1) % n };
                card.fields[card.focus].field.fresh = true;
            }
            Outcome::Edited | Outcome::Ignored => {}
        }
        cx.notify();
        true
    }

    /// The open card: in the middle, the bubble above it.
    fn card_view(&self, w: f32, shown: f32, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let card = self.card.as_ref()?;
        let accent = hsla(self.hue, 0.65, 0.65, 1.0);
        let blink = (self.started.elapsed().as_secs_f32() * 1.6).fract() < 0.6;
        let (title, subtitle) = match card.what {
            CardKind::Send(di) => {
                let name = self.dests.get(di).map(|d| d.name.clone()).unwrap_or_default();
                let what = match (self.media().count(), self.send_as()) {
                    (1, v) => {
                        let f = self.media().next().map(|m| m.name()).unwrap_or_default();
                        v.map_or(f.clone(), |v| format!("{f} · as {}", v.label()))
                    }
                    (n, v) => v.map_or(format!("{n} files"), |v| format!("{n} files · as {}", v.label())),
                };
                (format!("Send to {name}"), what)
            }
            CardKind::Edit(None) => ("A new place".into(), "somewhere to send things".into()),
            CardKind::Edit(Some(_)) => ("Edit place".into(), card.kind.label().into()),
        };
        let mut body = div().flex().flex_col().gap_2();
        // A new place: what kind.
        if card.kind != dest::Kind::AllinGallery && matches!(card.what, CardKind::Edit(_)) {
            let mut row = div().flex().gap_2().mb_1().child(
                div().w(px(92.0)).text_size(px(12.0)).text_color(white(0.4)).child("Kind"),
            );
            for k in dest::Kind::CHOOSABLE {
                let on = card.kind == k;
                row = row.child(
                    div()
                        .id(SharedString::from(format!("kind-{}", k.label())))
                        .h(px(24.0))
                        .px_3()
                        .rounded(px(12.0))
                        .flex()
                        .items_center()
                        .text_size(px(12.0))
                        .text_color(if on { white(0.95) } else { white(0.5) })
                        .bg(if on { accent.opacity(0.25) } else { white(0.03) })
                        .border_1()
                        .border_color(if on { accent.opacity(0.8) } else { white(0.08) })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(c) = &mut this.card {
                                c.kind = k;
                                if let Some(f) = c.fields.iter_mut().find(|f| f.label == "Server") {
                                    f.placeholder = server_placeholder(k).into();
                                }
                                c.status = None;
                            }
                            cx.notify();
                        }))
                        .child(k.label()),
                );
            }
            body = body.child(row);
        }
        for (fi, f) in card.fields.iter().enumerate() {
            let focused = fi == card.focus;
            let shown_text = if f.secret { "•".repeat(f.field.text.chars().count()) } else { f.field.text.clone() };
            let mut boxed = div()
                .id(("card-field", fi))
                .flex_1()
                .h(px(30.0))
                .px_3()
                .rounded(px(15.0))
                .flex()
                .items_center()
                .overflow_hidden()
                .text_size(px(13.0))
                .bg(if focused && f.field.fresh && !f.field.text.is_empty() { accent.opacity(0.18) } else { white(0.04) })
                .border_1()
                .border_color(if focused { accent.opacity(0.75) } else { white(0.08) })
                .cursor_text()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(c) = &mut this.card {
                        c.focus = fi;
                        c.fields[fi].field.fresh = false;
                    }
                    cx.notify();
                }));
            if focused {
                let (a, b) = if f.secret {
                    let n = f.field.cursor;
                    ("•".repeat(n), "•".repeat(f.field.text.chars().count() - n))
                } else {
                    f.field.split()
                };
                let caret = div().w(px(1.5)).h(px(16.0)).bg(if blink { white(0.9) } else { white(0.0) });
                boxed = boxed.text_color(white(0.95)).child(a).child(caret).child(b);
                if f.field.text.is_empty() {
                    boxed = boxed.child(div().ml_1().text_color(white(0.25)).truncate().child(f.placeholder.clone()));
                }
            } else if f.field.text.is_empty() {
                boxed = boxed.text_color(white(0.25)).child(div().truncate().child(f.placeholder.clone()));
            } else {
                boxed = boxed.text_color(white(0.75)).child(div().truncate().child(shown_text));
            }
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(92.0)).text_size(px(12.0)).text_color(white(0.4)).child(f.label))
                    .child(boxed),
            );
        }
        let status = card.status.as_ref().map(|st| match st {
            None => div().text_color(white(0.5)).child("trying…"),
            Some(Ok(())) => div().text_color(hsla(0.38, 0.6, 0.65, 1.0)).child("✓ it answers"),
            Some(Err(e)) => div().text_color(hsla(0.0, 0.7, 0.68, 1.0)).child(format!("✗ {e}")),
        });
        let button = |id: &'static str, text: &'static str, strong: bool| {
            div()
                .id(id)
                .h(px(32.0))
                .px_5()
                .rounded(px(16.0))
                .flex()
                .items_center()
                .text_size(px(13.0))
                .text_color(if strong { white(0.95) } else { white(0.65) })
                .bg(if strong { accent.opacity(0.3) } else { white(0.04) })
                .border_1()
                .border_color(if strong { accent.opacity(0.8) } else { white(0.1) })
                .hover(|s| s.bg(white(0.1)))
                .cursor_pointer()
                .child(text)
        };
        let mut buttons = div().flex().items_center().gap_2().mt_2();
        match card.what {
            CardKind::Send(_) => {
                buttons = buttons
                    .child(button("card-go", "Send ↵", true).on_click(cx.listener(|this, _, _, cx| this.submit_card(cx))));
                if let CardKind::Send(di) = card.what {
                    buttons = buttons.child(
                        button("card-edit", "Settings", false)
                            .on_click(cx.listener(move |this, _, _, cx| this.open_edit(Some(di), cx))),
                    );
                }
            }
            CardKind::Edit(index) => {
                buttons = buttons
                    .child(button("card-go", "Save ↵", true).on_click(cx.listener(|this, _, _, cx| this.save_place(cx))))
                    .child(button("card-test", "Test", false).on_click(cx.listener(|this, _, _, cx| this.test_place(cx))));
                if index.is_some() {
                    buttons = buttons.child(
                        button("card-delete", "Remove", false)
                            .hover(|s| s.text_color(hsla(0.0, 0.7, 0.7, 1.0)))
                            .on_click(cx.listener(|this, _, _, cx| this.delete_place(cx))),
                    );
                }
            }
        }
        buttons = buttons.child(div().flex_1()).child(
            div()
                .id("card-close")
                .text_size(px(12.0))
                .text_color(white(0.35))
                .hover(|s| s.text_color(white(0.8)))
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.card = None;
                    cx.notify();
                }))
                .child("back · Esc"),
        );
        let width = 520.0;
        Some(
            div()
                .absolute()
                .left(px((w - width) / 2.0))
                .top(px(150.0))
                .w(px(width))
                .p_5()
                .rounded(px(22.0))
                .bg(hsla(BG.0, BG.1, BG.2 + 0.03, 0.96))
                .border_1()
                .border_color(accent.opacity(0.25))
                .flex()
                .flex_col()
                .gap_3()
                .opacity(shown)
                .occlude()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_size(px(17.0)).text_color(white(0.92)).child(title))
                        .child(div().text_size(px(12.0)).text_color(white(0.45)).truncate().child(subtitle)),
                )
                .child(body)
                .children(status.map(|d| d.text_size(px(12.0))))
                .child(buttons)
                .into_any_element(),
        )
    }

    /// Under the bubble, once something's chosen: Start, and Compare.
    fn action_row(&self, bx: f32, by: f32, shown: f32, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let verb = self.selected?;
        let estimate = self.verb_entry(verb).and_then(|(_, _, e)| e);
        let start_label = match estimate {
            Some(b) => format!("Start · ≈ {}", media::human_size(b)),
            None => "Start".into(),
        };
        let accent = hsla(self.hue, 0.65, 0.62, 1.0);
        let pill = |id: &'static str, text: String, strong: bool| {
            div()
                .id(id)
                .h(px(34.0))
                .px_5()
                .rounded(px(17.0))
                .flex()
                .items_center()
                .text_size(px(13.0))
                .text_color(if strong { white(0.95) } else { white(0.7) })
                .bg(if strong { accent.opacity(0.32) } else { white(0.04) })
                .border_1()
                .border_color(if strong { accent.opacity(0.8) } else { white(0.1) })
                .hover(|s| s.bg(white(0.1)))
                .occlude()
                .cursor_pointer()
                .child(text)
        };
        let mut row = div()
            .flex()
            .justify_center()
            .gap_3()
            .opacity(shown)
            .child(pill("start", start_label, true).on_click(cx.listener(|this, _, _, cx| this.start(cx))));
        if verb.plan().is_some() {
            row = row.child(
                pill("compare", "Compare quality".into(), false)
                    .on_click(cx.listener(|this, _, _, cx| this.open_compare(cx))),
            );
        }
        let name = self.name_line(accent, cx);
        Some(
            div()
                .absolute()
                .left(px(bx - 300.0))
                .top(px(by + RADIUS + 28.0))
                .w(px(600.0))
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(row.relative().left_0().top_0())
                .children(name)
                .into_any_element(),
        )
    }

    /// "saves as …": click to name the result yourself.
    fn name_line(&self, accent: Hsla, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (_, _, out) = self.naming_target()?;
        let ext = out.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let small = |t: String, a: f32| div().text_size(px(12.0)).text_color(white(a)).child(t);
        let line = div().id("name").flex().items_center().gap_1().occlude();
        Some(match &self.naming {
            None => {
                let stem = out.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                line.cursor_text()
                    .child(small("saves as".into(), 0.3))
                    .child(
                        div()
                            .max_w(px(420.0))
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(white(0.6))
                            .hover(|s| s.text_color(white(0.95)))
                            .child(format!("{stem}{ext}")),
                    )
                    .child(small("✎".into(), 0.35))
                    .on_click(cx.listener(|this, _, _, cx| this.open_naming(cx)))
                    .into_any_element()
            }
            Some(n) => {
                let at = n.text.char_indices().nth(n.cursor).map_or(n.text.len(), |(i, _)| i);
                let (before, after) = n.text.split_at(at);
                let blink = (self.started.elapsed().as_secs_f32() * 1.6).fract() < 0.6;
                let field = div()
                    .h(px(26.0))
                    .px_3()
                    .rounded(px(13.0))
                    .flex()
                    .items_center()
                    .bg(if n.fresh { accent.opacity(0.22) } else { white(0.05) })
                    .border_1()
                    .border_color(accent.opacity(0.7))
                    .text_size(px(12.5))
                    .text_color(white(0.95))
                    .child(before.to_string())
                    .child(div().w(px(1.5)).h(px(15.0)).bg(if blink { white(0.9) } else { white(0.0) }))
                    .child(after.to_string())
                    .child(div().text_color(white(0.4)).child(ext));
                line.child(field)
                    .child(small("Enter keeps · Esc".into(), 0.3))
                    .into_any_element()
            }
        })
    }

    /// The timeline: the filmstrip (video) and the waveform (if there's
    /// sound), with handles at each end of what's kept and, in the theatre,
    /// the playhead. Press near a handle to move it; anywhere else to scrub.
    fn timeline(&self, t: f32, w: f32, h: f32, shown: f32, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let m = self.single_timed()?;
        let video = m.kind == Kind::Video;
        if video && self.strip.is_empty() {
            return None;
        }
        let tk = ease_out(self.theatre_k);
        let (x0, y, width) = self.strip_geometry();
        let strip_h = if video { CELL.1 } else { 0.0 };
        let wave_h = match (&self.envelope, video) {
            (None, _) => 0.0,
            (Some(_), true) => THEATRE_WAVE * tk,
            (Some(_), false) => lerp(44.0, audio_wave_rect(w, h).3, tk),
        };
        let gap = if strip_h > 0.0 && wave_h > 1.0 { 8.0 * tk } else { 0.0 };
        let total_h = strip_h + gap + wave_h;
        let duration = m.duration.max(0.001);
        let (start, end) = self.cut();
        let a = (start / duration) as f32 * width;
        let b = (end / duration) as f32 * width;
        let accent = hsla(self.hue, 0.75, 0.68, 1.0);
        let head = (self.playhead / duration) as f32 * width;

        let mut body = div().relative().w(px(width)).h(px(total_h)).flex().flex_col().gap(px(gap));
        if video {
            let cell_w = width / STRIP_CELLS as f32;
            let cells = self.strip.iter().map(|cell| {
                let d = div().w(px(cell_w)).h(px(CELL.1)).overflow_hidden().bg(white(0.04));
                match cell {
                    Some(image) => d.child(
                        img(ImageSource::Render(image.clone()))
                            .w(px(cell_w))
                            .h(px(CELL.1))
                            .object_fit(gpui::ObjectFit::Cover),
                    ),
                    None => d,
                }
            });
            let veil = |left: f32, vw: f32| {
                div().absolute().top_0().left(px(left)).w(px(vw.max(0.0))).h(px(CELL.1)).bg(hsla(0.0, 0.0, 0.0, 0.66))
            };
            body = body.child(
                div()
                    .relative()
                    .w(px(width))
                    .h(px(CELL.1))
                    .rounded(px(3.0))
                    .overflow_hidden()
                    .flex()
                    .children(cells)
                    .child(veil(0.0, a))
                    .child(veil(b, width - b)),
            );
        }
        if let Some(env) = self.envelope.clone()
            && wave_h > 1.0
        {
            let playing = self.player.is_some();
            let playhead = (tk > 0.01).then_some(self.playhead);
            let cut = (start, end);
            let cache = self.wave_cache.clone();
            let memo = self.wave_memo.clone();
            let opacity = shown;
            body = body.child(
                canvas(|_, _, _| {}, move |bounds, _, window, _| {
                    let look = paint::WaveLook {
                        env: &env,
                        duration,
                        t,
                        energy: if playing { 1.0 } else { 0.25 },
                        playhead,
                        cut,
                        opacity,
                    };
                    paint::wave(window, bounds, look, &cache, &memo);
                })
                .w(px(width))
                .h(px(wave_h)),
            );
        }
        let handle = |x: f32| {
            div()
                .absolute()
                .top(px(-5.0))
                .left(px(x - 2.0))
                .w(px(4.0))
                .h(px(total_h + 10.0))
                .rounded(px(2.0))
                .bg(accent)
        };
        let body = body
            // The kept part's outline.
            .child(
                div()
                    .absolute()
                    .top(px(-1.0))
                    .left(px(a))
                    .w(px((b - a).max(0.0)))
                    .h(px(total_h + 2.0))
                    .border_t_1()
                    .border_b_1()
                    .border_color(accent.opacity(0.7)),
            )
            .when(tk > 0.01 && video, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(-8.0))
                        .left(px(head - 1.0))
                        .w(px(2.0))
                        .h(px(CELL.1 + 16.0))
                        .rounded(px(1.0))
                        .bg(white(0.95))
                        .opacity(tk),
                )
            })
            .child(handle(a))
            .child(handle(b))
            .id("timeline")
            .occlude()
            // Anything that blocks what's beneath it must take dropped files too.
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
            .cursor_ew_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    let x = f32::from(ev.position.x) - x0;
                    let (da, db) = ((x - a).abs(), (x - b).abs());
                    this.dragging = Some(if da.min(db) <= 10.0 {
                        if da <= db { Handle::Start } else { Handle::End }
                    } else {
                        Handle::Playhead
                    });
                    this.pause();
                    this.enter_theatre();
                    this.drag_trim(f32::from(ev.position.x), cx);
                }),
            );

        let kept = end - start;
        let words = if tk > 0.5 {
            format!(
                "cut {} – {} · {}      Space play · I / O set the cut · ← → a second · Esc done",
                clock(start),
                clock(end),
                clock(kept)
            )
        } else if self.trim.is_whole() {
            format!("{} · drag the ends to trim · Space to watch", media::human_duration(duration))
        } else {
            format!(
                "{} – {} · {}",
                media::human_duration(start),
                media::human_duration(end),
                media::human_duration(kept)
            )
        };
        let reset = (!self.trim.is_whole()).then(|| {
            div()
                .id("reset-trim")
                .text_color(white(0.45))
                .hover(|s| s.text_color(white(0.9)))
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.trim = Trim::default();
                    this.on_trim_done(cx);
                }))
                .child("whole")
        });
        // Over the video: a dark wash behind the timeline, so it reads.
        let scrim = (tk > 0.0 && video).then(|| {
            div()
                .absolute()
                .left(px(6.0))
                .top(px(y - 60.0))
                .w(px(w - 12.0))
                .h(px(h - 6.0 - (y - 60.0)))
                .rounded_b(px(PANEL_RADIUS))
                .bg(gpui::linear_gradient(
                    180.0,
                    gpui::linear_color_stop(hsla(0.0, 0.0, 0.0, 0.0), 0.0),
                    gpui::linear_color_stop(hsla(0.0, 0.0, 0.0, 0.78 * tk), 0.55),
                ))
        });
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .children(scrim)
                .child(
                    div()
                        .absolute()
                        .left(px(x0))
                        .top(px(y))
                        .w(px(width))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .opacity(shown)
                        .child(body)
                        .child(
                            div()
                                .flex()
                                .justify_center()
                                .gap_3()
                                .text_size(px(11.5))
                                .child(div().text_color(white(if tk > 0.5 { 0.42 } else { 0.5 })).child(words))
                                .children(reset),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The video, filling the window (click it to play or pause), and the
    /// time in the top right corner.
    fn theatre_view(&self, w: f32, h: f32, tk: f32, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let m = self.single_timed()?;
        let mut layer = div().absolute().top_0().left_0().size_full().opacity(tk);
        if m.kind == Kind::Video {
            let (rx, ry, rw, rh) = video_rect(w, h);
            let (fw, fh) = player::fit(m.width, m.height, rw * 4.0, rh * 4.0);
            let (mut fw, mut fh) = (fw as f32 / 4.0, fh as f32 / 4.0);
            // When the window's shape is close to the video's (maximised, say),
            // fill it edge to edge and lose a sliver rather than show bars.
            let cover = (rw / fw).max(rh / fh);
            if cover > 1.0 && 1.0 - 1.0 / (cover * cover) < 0.15 {
                fw *= cover;
                fh *= cover;
            }
            let clip = gpui::Bounds::new(gpui::point(px(rx), px(ry)), gpui::size(px(rw), px(rh)));
            // Grows a little as it comes in.
            let grow = 0.94 + 0.06 * tk;
            let (gw, gh) = (fw * grow, fh * grow);
            let (gx, gy) = (rx + (rw - gw) / 2.0, ry + (rh - gh) / 2.0);
            let image = self.shown.as_ref().map(|s| s.image.clone());
            let cache = self.video_cache.clone();
            layer = layer
                .child(
                    canvas(|_, _, _| {}, move |_, _, window, _| {
                        if let Some(image) = &image {
                            let bounds = gpui::Bounds::new(gpui::point(px(gx), px(gy)), gpui::size(px(gw), px(gh)));
                            window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
                                paint::picture(window, bounds, PANEL_RADIUS, image, &cache);
                            });
                        }
                    })
                    .absolute()
                    .size_full(),
                )
                .child(
                    div()
                        .id("video")
                        .absolute()
                        .left(px(gx))
                        .top(px(gy))
                        .w(px(gw))
                        .h(px(gh))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_play(window);
                            cx.notify();
                        })),
                );
        } else {
            // A recording: its name above the big waveform.
            let (_, wy, _, _) = audio_wave_rect(w, h);
            let name = m.name();
            layer = layer.child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(wy - 70.0))
                    .w(px(w))
                    .flex()
                    .justify_center()
                    .text_size(px(16.0))
                    .text_color(white(0.75))
                    .child(name),
            );
        }
        let playing = self.player.is_some();
        let readout = format!("{}  {} / {}", if playing { "❚❚" } else { "▶" }, clock(self.playhead), clock(m.duration));
        Some(layer.child(halo_text(readout, w - 250.0, 22.0, 220.0, cx)).into_any_element())
    }

    /// Before and after, split where the pointer is.
    fn compare_view(&self, w: f32, shown: f32, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(c) = &self.compare else { return div().into_any_element() };
        let (cw, ch) = COMPARE;
        let x0 = (w - cw) / 2.0;
        let y0 = 150.0;
        let split = c.split * cw;
        let accent = hsla(self.hue, 0.75, 0.7, 1.0);
        let original = self.media().find(|m| c.verb.fits(m));
        let before_label = original.map(|m| format!("original · {}", media::human_size(m.size))).unwrap_or_default();
        let estimate = self.verb_entry(c.verb).and_then(|(_, _, e)| e);
        let after_label = match estimate {
            Some(b) => format!("{} · ≈ {}", c.verb.label(), media::human_size(b)),
            None => c.verb.label().to_string(),
        };
        let body: gpui::AnyElement = match (&c.before, &c.after, &c.error) {
            (_, _, Some(e)) => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(hsla(0.0, 0.7, 0.7, 1.0))
                .child(format!("Couldn't make a preview: {e}"))
                .into_any_element(),
            (Some(before), Some(after), _) => div()
                .relative()
                .size_full()
                .child(img(ImageSource::Render(after.clone())).absolute().top_0().left_0().w(px(cw)).h(px(ch)))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w(px(split))
                        .h(px(ch))
                        .overflow_hidden()
                        .child(img(ImageSource::Render(before.clone())).w(px(cw)).h(px(ch))),
                )
                .child(div().absolute().top_0().left(px(split - 1.0)).w(px(2.0)).h(px(ch)).bg(accent))
                .into_any_element(),
            _ => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(white(0.45))
                .text_size(px(13.0))
                .child("making a sample…")
                .into_any_element(),
        };
        let view_label = match c.view {
            View::Whole => "whole frame · Z for 100%",
            View::Actual => "close up, 1:1 as it will be watched · Z for whole frame",
        };
        div()
            .absolute()
            .left(px(x0))
            .top(px(y0 - 30.0))
            .w(px(cw))
            .flex()
            .flex_col()
            .gap_2()
            .opacity(shown)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(12.0))
                    .child(div().text_color(white(0.6)).child(before_label))
                    .child(div().text_color(accent).child(after_label)),
            )
            .child(div().w(px(cw)).h(px(ch)).rounded(px(6.0)).overflow_hidden().bg(white(0.02)).child(body))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(11.5))
                    .text_color(white(0.4))
                    .child(
                        div()
                            .id("view")
                            .cursor_pointer()
                            .hover(|s| s.text_color(white(0.85)))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_compare_view(cx)))
                            .child(view_label),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_4()
                            .child(
                                div()
                                    .id("compare-start")
                                    .cursor_pointer()
                                    .text_color(accent)
                                    .hover(|s| s.text_color(white(0.95)))
                                    .on_click(cx.listener(|this, _, _, cx| this.start(cx)))
                                    .child("Start ⏎"),
                            )
                            .child(
                                div()
                                    .id("compare-back")
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(white(0.85)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.compare = None;
                                        cx.notify();
                                    }))
                                    .child("back · Esc"),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn corner_buttons(&self, w: f32, shown: f32, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let mut out = vec![
            // Drag the window by its top edge.
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(px(w))
                .h(px(40.0))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
                .into_any_element(),
            div()
                .id("close")
                .absolute()
                .top(px(14.0))
                .right(px(18.0))
                .px_2()
                .text_size(px(16.0))
                .text_color(white(0.35 * shown))
                .hover(|s| s.text_color(white(0.8)))
                .occlude()
                // Anything that blocks what's beneath it must take dropped files too.
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
                .cursor_pointer()
                .on_click(|_, window, _| window.remove_window())
                .child("×")
                .into_any_element(),
        ];
        let has_list = self.batch.read(cx).tasks.len() > self.cleared_upto;
        if (!self.files.is_empty() || has_list) && !self.theatre {
            out.push(
                div()
                    .id("clear")
                    .absolute()
                    .top(px(16.0))
                    .left(px(20.0))
                    .text_size(px(12.0))
                    .text_color(white(0.3 * shown))
                    .hover(|s| s.text_color(white(0.75)))
                    .occlude()
                    // Anything that blocks what's beneath it must take dropped files too.
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.clear(cx)))
                    .child("clear")
                    .into_any_element(),
            );
        }
        out
    }

    /// The jobs, newest at the bottom, each with its own little bubble.
    fn task_list(&mut self, t: f32, w: f32, h: f32, shown: f32, cx: &mut Context<Self>) -> gpui::AnyElement {
        let batch = self.batch.read(cx);
        let shown_rows = 3;
        let start = batch.tasks.len().saturating_sub(shown_rows).max(self.cleared_upto);
        while self.task_caches.len() < batch.tasks.len() {
            self.task_caches.push(Default::default());
        }
        let mut rows = Vec::new();
        for (i, task) in batch.tasks.iter().enumerate().skip(start) {
            let name = task.input.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let green = hsla(0.38, 0.6, 0.65, 1.0);
            let (status, color): (String, Hsla) = match &task.state {
                State::Waiting => ("waiting".into(), white(0.3)),
                State::Running(Some(p)) => (format!("{} · {:.0}%", task.action.label(), p * 100.0), white(0.7)),
                State::Running(None) => (format!("{}…", task.action.label()), white(0.7)),
                State::Done(out) => {
                    if matches!(task.action, Action::Send(_)) {
                        let to = match &task.action {
                            Action::Send(s) => s.dest.name.clone(),
                            _ => String::new(),
                        };
                        let more = if task.link.is_some() { " · link copied · click to open" } else { "" };
                        (format!("sent to {to} ✓{more}"), green)
                    } else {
                        let size = std::fs::metadata(out).map(|m| media::human_size(m.len())).unwrap_or_default();
                        let out_name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        (format!("→ {out_name} · {size}"), green)
                    }
                }
                State::Failed(e) if e == crate::job::STOPPED => ("stopped".into(), white(0.35)),
                State::Failed(e) => (format!("✗ {e}"), hsla(0.0, 0.7, 0.65, 1.0)),
            };
            let progress = task.progress();
            let running = matches!(task.state, State::Running(_));
            let done = matches!(task.state, State::Done(_));
            let hue = self.hue;
            let cache = self.task_caches[i].clone();
            let mini = canvas(|_, _, _| {}, move |b, _, window, _| {
                let (cx_, cy_) = (f32::from(b.origin.x) + 11.0, f32::from(b.origin.y) + 11.0);
                let look = Look {
                    activity: if running { 0.6 } else { 0.15 },
                    hue: if done { 0.38 } else { hue },
                    tint: 0.3,
                    glass: 0.2,
                    fill: if running || done { progress.max(0.08) } else { 0.0 },
                    opacity: 1.0,
                    flow: t * (1.0 + 2.0 * running as u8 as f32) + i as f32,
                    t: t + i as f32,
                };
                paint::bubble(window, cx_, cy_, 8.5, look, &cache);
            })
            .w(px(22.0))
            .h(px(22.0));
            let link = task.link.clone();
            let reveal = match &task.state {
                State::Done(out) => Some(out.clone()),
                _ => None,
            };
            rows.push(
                div()
                    .id(("task", i))
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py(px(3.0))
                    .rounded(px(8.0))
                    .when(reveal.is_some(), |d| d.cursor_pointer().hover(|s| s.bg(white(0.04))))
                    .on_click(move |_, _, _| {
                        if let Some(link) = &link {
                            crate::platform::open(link);
                        } else if let Some(out) = &reveal {
                            show_in_files(out);
                        }
                    })
                    .child(mini)
                    .child(div().w(px(230.0)).truncate().text_size(px(12.5)).text_color(white(0.55)).child(name))
                    .child(div().w(px(380.0)).truncate().text_size(px(12.5)).text_color(color).child(status))
                    // Stop it (or, waiting, never start it).
                    .child(
                        div()
                            .id(("stop", i))
                            .w(px(46.0))
                            .h(px(20.0))
                            .rounded(px(10.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.0))
                            .when(!task.finished(), |d| {
                                d.text_color(white(0.4))
                                    .border_1()
                                    .border_color(white(0.1))
                                    .hover(|s| s.text_color(hsla(0.0, 0.7, 0.7, 1.0)).border_color(hsla(0.0, 0.6, 0.6, 0.6)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.batch.update(cx, |b, cx| b.stop(i, cx));
                                    }))
                                    .child("stop")
                            }),
                    ),
            );
        }
        div()
            .absolute()
            .top(px(h - 26.0 - 29.0 * rows.len() as f32))
            .left_0()
            .w(px(w))
            .flex()
            .flex_col()
            .items_center()
            .opacity(shown)
            .children(rows)
            .into_any_element()
    }
}

/// Text that reads over any picture: a dark halo (copies nudged round it)
/// under bright text. (gpui has no blend modes or text shadows.)
fn halo_text(text: String, left: f32, top: f32, width: f32, _cx: &mut Context<Studio>) -> gpui::AnyElement {
    let line = |dx: f32, dy: f32, color: Hsla| {
        div()
            .absolute()
            .left(px(dx))
            .top(px(dy))
            .w(px(width))
            .flex()
            .justify_end()
            .text_size(px(15.0))
            .text_color(color)
            .child(text.clone())
    };
    let mut d = div().absolute().left(px(left)).top(px(top)).w(px(width)).h(px(24.0));
    for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-1.0, -1.0), (1.0, 1.0), (1.5, 1.5), (-1.0, 1.0), (1.0, -1.0)] {
        d = d.child(line(dx, dy, hsla(0.0, 0.0, 0.0, 0.55)));
    }
    d.child(line(0.0, 0.0, white(0.95))).into_any_element()
}

/// A title from a file name: "pony_madness-2" → "Pony Madness 2".
fn title_guess(path: &std::path::Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    stem.split(['_', '-', ' ', '.'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn server_placeholder(kind: dest::Kind) -> &'static str {
    match kind {
        dest::Kind::WebDav => "https://cloud.example.com/remote.php/dav/files/me",
        _ => "ftp.example.com",
    }
}

fn white(a: f32) -> Hsla {
    hsla(0.0, 0.0, 1.0, a)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// Folders dropped in stand for the files in them (not deeper).
fn expand(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    // Nautilus gives scripts names relative to the folder it's showing.
    for p in paths.into_iter().map(|p| std::path::absolute(&p).unwrap_or(p)) {
        if p.is_dir() {
            let mut inside: Vec<PathBuf> = std::fs::read_dir(&p)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))
                // From a folder, only what looks like media (one by one,
                // anything is tried).
                .filter(|p| looks_like_media(p))
                .collect();
            inside.sort();
            out.extend(inside);
        } else {
            out.push(p);
        }
    }
    out
}

fn looks_like_media(p: &std::path::Path) -> bool {
    const EXT: &[&str] = &[
        "mp4", "m4v", "mov", "mkv", "webm", "avi", "mts", "m2ts", "mpg", "mpeg", "wmv", "flv", "3gp", "ts", "mxf",
        "mp3", "m4a", "aac", "wav", "flac", "ogg", "oga", "opus", "wma", "aif", "aiff", "amr",
        "jpg", "jpeg", "png", "webp", "heic", "heif", "avif", "gif", "tif", "tiff", "bmp",
    ];
    p.extension().is_some_and(|e| EXT.contains(&e.to_string_lossy().to_lowercase().as_str()))
}

/// Opens the file's folder in Files with the file selected.
pub fn show_in_files(path: &std::path::Path) {
    crate::platform::reveal(path);
}
