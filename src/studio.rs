//! The studio. Empty, it's only the bubble, floating with no window round
//! it: click it to choose files, drag it to move it, or drop files on it.
//! Given files, it blooms into a dark panel: a recipe to put together, *as*
//! (left: what it becomes, and side files "also") and *with* (right: changes
//! to the content, as toggles), a sentence under the bubble saying what will
//! happen, a filmstrip to trim on, and the jobs below. Press the bubble (or
//! Start) to make it; Compare shows the original and the result side by side.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, Context, Entity, ExternalPaths, FocusHandle, Hsla, ImageSource, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, DispatchPhase, PathPromptOptions, Pixels, Point, Render, RenderImage, SharedString,
    Bounds, Window, canvas, div, hsla, img, point, prelude::*, px, size,
};

use crate::update;
use crate::batch::{Batch, State};
use crate::frames::{self, Picture, View};
use crate::dest::{self, Destination, Details};
use crate::field::{Field, Outcome};
use crate::job::{self, Job, Sample, Sending};
use crate::media::{self, Kind, Media};
use crate::paint::{self, Look, ease};
use crate::player::{self, Player, Proxy};
use crate::wave::Envelope;
use crate::recipe::{self, Action, Extra, Output, Recipe, SoundFormat, Split};
use crate::spring::{self, FOLD, GENTLE, SNAPPY, Spring, Spring2, WOBBLY};
use crate::sound::{self, EQ_FREQS, EQ_RANGE};
use crate::verbs::Trim;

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

/// What the pointer is over, for its hint under the sentence.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hover {
    Output(Output),
    Action(Action),
    Extra(Extra),
    Place(usize),
    AddPlace,
    /// The "more" droplet of column 0 (as) or 1 (with).
    More(usize),
}

/// The droplets' rhythm: each one line, 36 px tall, 8 px apart.
const SLOT_H: f32 = 36.0;
const SLOT_STEP: f32 = 44.0;
const SLOT_W: f32 = 228.0;
/// A column shows about this many; the rest wait behind "more".
const SHOWN: usize = 6;

/// A droplet's own motion: where it is, how visible, how big.
struct DropAnim {
    pos: Spring2,
    alpha: Spring,
    scale: Spring,
    /// Whether it has been sent out to its slot (false: back in the bubble).
    out: bool,
    /// The frame it was last drawn in (gone ones are forgotten).
    seen: u64,
}

/// How far apart the droplets set off (and come back), in order.
/// A newer version, and getting it.
enum Update {
    None,
    Available(String),
    Getting(String, f32),
    Restarting,
    Failed(String, String),
}

const STAGGER: Duration = Duration::from_millis(35);

/// A size guess for a droplet.
#[derive(Clone, Copy, PartialEq)]
enum Guess {
    Bytes(u64),
    Weighing,
    Unknown,
}

/// What was used lately, so it stays in view (newest first).
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Recent {
    outputs: Vec<String>,
    actions: Vec<String>,
}

impl Recent {
    fn path() -> PathBuf {
        crate::platform::config_dir().join("recent.json")
    }

    fn load() -> Self {
        std::fs::read(Self::path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn used(&mut self, r: &Recipe) {
        let bump = |list: &mut Vec<String>, id: &str| {
            list.retain(|x| x != id);
            list.insert(0, id.to_string());
            list.truncate(8);
        };
        if let Some(o) = r.output {
            // The slot, not the format: "mp3" and "wav" are the same droplet.
            bump(&mut self.outputs, slot_id(o));
        }
        for a in &r.actions {
            bump(&mut self.actions, a.id());
        }
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            std::fs::create_dir_all(crate::platform::config_dir()).ok();
            std::fs::write(Self::path(), json).ok();
        }
    }

    fn rank(list: &[String], id: &str) -> Option<usize> {
        list.iter().position(|x| x == id)
    }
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

/// A recipe weighed on the first file it fits: its size guess, and the
/// sample (for comparing) if it took one.
struct Preview {
    /// The file it was made from (the files may have changed since).
    path: PathBuf,
    trim: Trim,
    result: Option<Result<(u64, Option<Arc<Sample>>), String>>,
}

struct Compare {
    key: recipe::Key,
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
    /// The frame as decoded, and the look it was drawn with (redrawn when
    /// the picture actions change).
    raw: Arc<Picture>,
    style: Style,
    /// The moment asked for (not necessarily the frame's own time).
    at: f64,
    /// The exact frame, sharp (not the proxy's or a keyframe).
    exact: bool,
}

/// How the theatre shows the picture: as the picture actions will make it.
type Style = frames::Styling;

/// Reframe's frame being dragged.
#[derive(Clone, Copy)]
enum FrameDrag {
    /// Moved: where the press was, where the frame was, how far 1 px moves
    /// it (0..1 per px, in the picture), and screen → picture for the turn.
    Move(gpui::Point<Pixels>, (f32, f32), (f32, f32), [[f32; 2]; 2]),
    /// Resized by a corner: the opposite corner (on screen) stays put.
    Resize(Resize),
}

#[derive(Clone, Copy)]
struct Resize {
    /// The corner that stays, on screen.
    anchor: (f32, f32),
    /// The frame at full size, on screen.
    full: (f32, f32),
    /// The video on screen, and pixels of picture per screen pixel.
    video: (f32, f32, f32, f32),
    per_px: f32,
    turn: Option<recipe::Turn>,
    /// The picture's own size, before turning.
    source: (u32, u32),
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
    /// What to make (its own cut is unused: each file has its own).
    recipe: Recipe,
    trim: Trim,
    previews: HashMap<recipe::Key, Preview>,
    compare: Option<Compare>,

    // --- the file's pictures ---
    /// Inside the bubble.
    thumb: Option<Arc<Picture>>,
    thumb_for: Option<PathBuf>,
    strip: Vec<Option<Arc<RenderImage>>>,
    strip_for: Option<PathBuf>,
    dragging: Option<Handle>,
    /// What the player does to the sound right now (the sound actions).
    live: Arc<sound::Live>,
    /// The EQ point being dragged, and the one under the pointer.
    eq_drag: Option<usize>,
    /// Reframe's frame being dragged over the video: where the press was,
    /// where the frame was, and how far 1 px moves it (0..1 per px).
    frame_drag: Option<FrameDrag>,
    /// The video makes room for Reframe's frame (above the timeline): 0..1.
    room: Spring,
    /// The theatre's controls: shown on a move, faded out while watching.
    chrome: Spring,
    chrome_at: Instant,
    /// It was playing when the playhead was taken: carry on from the new
    /// place once it's let go.
    was_playing: bool,
    /// Start playing again at the next frame (`update_video` has the window).
    resume: bool,
    /// A Colour dial being turned: which, where the press was, its value then.
    dial_drag: Option<(usize, f32, f32)>,
    dial_hover: Option<usize>,
    /// Over a video in the theatre: Colour's dials are showing (G).
    colour_open: bool,
    /// Which of the theatre's icon buttons the pointer is over.
    button_hover: Option<&'static str>,
    /// A newer version from GitHub, and how getting it is going.
    update: Update,
    /// The last press on the frame moved it (so letting go doesn't play).
    frame_moved: bool,
    /// A/B: playing the original sound (C switches), not as it'll be made.
    ab_original: bool,
    /// Brighten's look being worked out for this file and cut.
    look_busy: bool,
    eq_hover: Option<usize>,
    /// Over a video in the theatre: the sound panel is open (S).
    sound_open: bool,
    /// Level voices' plan being worked out, for this file and cut.
    level_busy: Option<(PathBuf, Trim)>,
    /// The meter, left and right (0..1 on its −48..0 dB scale): the level
    /// now, and the held peak with when it was set.
    vu: [f32; 2],
    vu_hold: [(f32, Instant); 2],
    /// When what's heard last went over −1.5 dB (the bubble's rim flashes),
    /// and where in the file each over was (marked on the waveform), for
    /// the sound actions as they were then.
    over_at: Option<Instant>,
    overs: Vec<f64>,
    overs_for: sound::Fx,
    /// Where the recording itself clips (from its analysis), per analysis.
    clips: Option<(usize, Arc<Vec<f64>>)>,
    /// Whether a recording really clipped (flat tops), by path: None while
    /// it's being found out.
    clipped: HashMap<PathBuf, Option<bool>>,

    // --- animation ---
    started: Instant,
    last: Instant,
    flow: f32,
    activity: f32,
    /// Files dragged over: the bubble swells (WOBBLY).
    swell: Spring,
    fill: f32,
    hue: f32,
    /// 0: only the bubble; 1: the panel fully open.
    reveal: Spring,
    thumb_alpha: f32,
    /// The window size last asked for.
    window_size: (f32, f32),
    /// The window's actual size, as of the last frame (it may be maximised).
    viewport: (f32, f32),
    /// 0..1: something is being worked out with no telling how long.
    waiting_k: f32,
    /// A name the user gave the result: (for this recipe, of this file, name).
    custom_name: Option<(recipe::Key, PathBuf, String)>,
    /// The name being typed, if the name field is open.
    naming: Option<Naming>,
    finished_at: Option<Instant>,
    hovered: Option<Hover>,
    /// When the pointer came to rest on `hovered` (an output is weighed once
    /// it has rested a moment).
    hovered_at: Instant,
    /// A column's "more" opened: [as, with].
    more: [bool; 2],
    recent: Recent,
    /// The bubble's size: follows the result's, and shrinks for compare.
    bubble_scale: Spring,
    /// How far the bubble has floated up (px) for compare or a card.
    bubble_lift: Spring,
    /// Each droplet's motion, by id.
    drops: RefCell<HashMap<String, DropAnim>>,
    /// Where droplets come out of (and go back into): the bubble's middle.
    drop_origin: Cell<(f32, f32)>,
    /// Whether the droplets are meant to be out, and since when (the
    /// stagger counts from then).
    drops_open: bool,
    drops_changed: Instant,
    /// Some droplet was still moving last frame.
    drops_moving: Cell<bool>,
    frame: u64,
    /// This frame's step, in seconds.
    dt: f32,
    /// The timeline's ends and playhead as drawn (seconds): exact while
    /// dragged, then carried on by the release's speed and settled.
    drawn: [Spring; 3],
    /// The dragged thing's speed (seconds of timeline per second), and when
    /// it last moved.
    drag_v: f32,
    drag_moved_at: Instant,
    /// Time for the ambient motion (stands still with reduced motion when
    /// nothing's happening).
    clock: f32,
    /// A throttled (~30 fps) redraw is on its way.
    tick_pending: bool,
    /// The throttled redraw's wait (ms), tuned so frame to frame is ~33 ms
    /// whatever drawing a frame costs; and when the last one began.
    tick_ms: f32,
    tick_at: Instant,
    /// Slow eased values still on their way somewhere.
    ambient_moving: bool,
    /// Each side file's satellite, budding off the rim (0..1).
    sat_k: [f32; 3],
    sat_caches: Vec<paint::Cache>,
    /// The last wheel step on "Just the sound" (one step per notch).
    wheel_at: Instant,
    /// How Stems last split, kept while another output is chosen.
    split: Split,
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
    theatre_k: Spring,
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
            recipe: Recipe::default(),
            trim: Trim::default(),
            previews: HashMap::new(),
            compare: None,
            thumb: None,
            thumb_for: None,
            strip: Vec::new(),
            strip_for: None,
            dragging: None,
            live: Default::default(),
            eq_drag: None,
            eq_hover: None,
            sound_open: false,
            level_busy: None,
            frame_drag: None,
            room: Spring::new(0.0),
            chrome: Spring::new(1.0),
            chrome_at: Instant::now(),
            was_playing: false,
            resume: false,
            dial_drag: None,
            dial_hover: None,
            colour_open: true,
            button_hover: None,
            update: Update::None,
            frame_moved: false,
            ab_original: false,
            look_busy: false,
            vu: [0.0; 2],
            vu_hold: [(0.0, Instant::now()); 2],
            over_at: None,
            overs: Vec::new(),
            overs_for: Default::default(),
            clips: None,
            clipped: HashMap::new(),
            started: Instant::now(),
            last: Instant::now(),
            flow: 0.0,
            activity: 0.0,
            swell: Spring::new(0.0),
            fill: 0.0,
            hue: 0.6,
            reveal: Spring::new(0.0),
            thumb_alpha: 0.0,
            window_size: (f32::from(size.width), f32::from(size.height)),
            viewport: (f32::from(size.width), f32::from(size.height)),
            waiting_k: 0.0,
            custom_name: None,
            naming: None,
            finished_at: None,
            hovered: None,
            hovered_at: Instant::now(),
            more: [false; 2],
            recent: Recent::load(),
            bubble_scale: Spring::new(1.0),
            bubble_lift: Spring::px(0.0),
            drops: Default::default(),
            drop_origin: Cell::new((0.0, 0.0)),
            drops_open: false,
            drops_changed: Instant::now(),
            drops_moving: Cell::new(false),
            frame: 0,
            dt: 0.0,
            drawn: [Spring::secs(0.0); 3],
            drag_v: 0.0,
            drag_moved_at: Instant::now(),
            clock: 0.0,
            tick_pending: false,
            tick_ms: 25.0,
            tick_at: Instant::now(),
            ambient_moving: false,
            sat_k: [0.0; 3],
            sat_caches: vec![Default::default(), Default::default(), Default::default()],
            wheel_at: Instant::now(),
            split: Split::Four,
            bubble_hovered: false,
            press: None,
            press_shift: false,
            cache: Default::default(),
            task_caches: Vec::new(),
            cleared_upto: 0,
            theatre: false,
            theatre_k: Spring::new(0.0),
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
        studio.watch_for_updates(cx);
        studio
    }

    // -------------------------------------------------------------- updates

    /// Looks for a newer version now and then (`update::check` keeps it to
    /// once a day, and never in a build of the source).
    fn watch_for_updates(&mut self, cx: &mut Context<Self>) {
        if !update::possible() {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                let found = cx.background_executor().spawn(async { update::check() }).await;
                let go_on = this
                    .update(cx, |s, cx| {
                        if let (Some(v), Update::None) = (found, &s.update) {
                            s.update = Update::Available(v);
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !go_on {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(3600)).await;
            }
        })
        .detach();
    }

    /// The update chip's click: download, check, swap, restart.
    fn start_update(&mut self, cx: &mut Context<Self>) {
        let v = match &self.update {
            Update::Available(v) | Update::Failed(v, _) => v.clone(),
            _ => return,
        };
        if !self.batch.read(cx).idle() {
            return;
        }
        self.update = Update::Getting(v.clone(), 0.0);
        cx.notify();
        let (tx, rx) = async_channel::unbounded::<f32>();
        cx.spawn(async move |this, cx| {
            let version = v.clone();
            let job = cx.background_executor().spawn(async move {
                update::install(&version, move |p| {
                    tx.try_send(p).ok();
                })
            });
            while let Ok(p) = rx.recv().await {
                this.update(cx, |s, cx| {
                    if let Update::Getting(_, f) = &mut s.update {
                        *f = p;
                        cx.notify();
                    }
                })
                .ok();
            }
            let done = job.await;
            this.update(cx, |s, cx| {
                match done.and_then(|at| update::restart(&at)) {
                    Ok(()) => {
                        s.update = Update::Restarting;
                        cx.quit();
                    }
                    Err(e) => s.update = Update::Failed(v, format!("{e:#}")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Top right, beside ×: a quiet glowing chip while there's a newer
    /// version. Nothing at all when there isn't.
    fn update_chip(&self, shown: f32, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let busy = !self.batch.read(cx).idle();
        let (words, lit): (String, bool) = match &self.update {
            Update::None => return None,
            Update::Available(v) if busy => (format!("{v} when the jobs finish"), false),
            Update::Available(v) => (format!("Update to {v}"), true),
            Update::Getting(v, p) => (format!("Getting {v} · {:.0}%", p * 100.0), false),
            Update::Restarting => ("Restarting…".into(), false),
            Update::Failed(_, e) => (format!("Update failed: {e} · try again"), true),
        };
        let accent = hsla(self.hue, 0.75, 0.68, 1.0);
        let failed = matches!(self.update, Update::Failed(..));
        Some(
            div()
                .id("update")
                .absolute()
                .top(px(11.0))
                .right(px(48.0))
                .max_w(px(420.0))
                .h(px(24.0))
                .px_3()
                .rounded(px(12.0))
                .flex()
                .items_center()
                .gap_2()
                .bg(hsla(0.0, 0.0, 0.03, 0.6))
                .border_1()
                .border_color(if lit { accent.opacity(0.6) } else { white(0.12) })
                .text_size(px(11.5))
                .text_color(white(if failed { 0.6 } else { 0.8 }))
                .opacity(shown.max(0.5))
                .occlude()
                // Anything that blocks what's beneath it must take dropped files too.
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
                .when(lit && !busy, |d| d.cursor_pointer().hover(|s| s.border_color(accent)))
                .on_click(cx.listener(|this, _, _, cx| this.start_update(cx)))
                .child(div().flex_none().size(px(6.0)).rounded_full().bg(if failed { hsla(0.0, 0.7, 0.6, 1.0) } else { accent }))
                .child(div().truncate().child(words))
                .into_any_element(),
        )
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
        if let Some(o) = self.recipe.output
            && !self.output_applies(o)
        {
            self.recipe.output = None;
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
            // Another file's timeline: its handles are simply there.
            let (start, end) = self.cut();
            for (s, v) in self.drawn.iter_mut().zip([start, end, 0.0]) {
                s.snap(v as f32);
            }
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
        self.ensure_preview(self.recipe.key(), cx);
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

    /// With several files, the one chosen in the tray: the columns offer
    /// what fits it (and keep what's already chosen). None with one file.
    fn in_view(&self) -> Option<&Media> {
        if self.files.len() < 2 {
            return None;
        }
        self.files.get(self.focus)?.media.as_ref()?.as_ref().ok()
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
    fn join_parts(&self) -> Option<Vec<(PathBuf, Trim)>> {
        let timed: Vec<&Media> = self.media().filter(|m| m.duration > 0.0).collect();
        let kind = timed.first()?.kind;
        if timed.len() < 2 || timed.len() != self.files.len() || timed.iter().any(|m| m.kind != kind) {
            return None;
        }
        Some(timed.iter().map(|m| (m.path.clone(), self.trim_for(m))).collect())
    }

    /// Empties the bubble: forgets the files and clears the list of jobs.
    /// Jobs still going carry on, and stay listed until they're done.
    fn clear(&mut self, cx: &mut Context<Self>) {
        self.files.clear();
        self.focus = 0;
        self.hovered = None;
        self.recipe = Recipe::default();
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

    /// The recipe for one file: what's chosen, with that file's cut.
    fn recipe_for(&self, m: &Media) -> Recipe {
        self.recipe.clone().with_trim(self.trim_for(m))
    }

    /// The chosen recipe, but making `o`.
    fn with_output(&self, o: Output) -> Recipe {
        Recipe { output: Some(o), ..self.recipe.clone() }
    }

    /// Whether `o` can be made from what's here (Join: from all of it).
    fn output_applies(&self, o: Output) -> bool {
        if o == Output::Join {
            return self.join_parts().is_some();
        }
        self.media().any(|m| o.fits(m))
    }

    /// How many of the files `o` would be made from.
    fn fitting(&self, o: Output) -> usize {
        if o == Output::Join {
            return self.join_parts().map_or(0, |p| p.len());
        }
        self.media().filter(|m| o.fits(m)).count()
    }

    /// Something can be started: an output, or side files on their own.
    fn runnable(&self) -> bool {
        match self.recipe.output {
            Some(o) => self.output_applies(o),
            None => self.media().any(|m| self.recipe.fits(m)),
        }
    }

    /// The size `recipe` would make, summed over the files it fits: worked
    /// out at once where that's cheap, else from its weighed sample.
    fn guess(&self, recipe: &Recipe) -> Guess {
        let Some(o) = recipe.output else { return Guess::Unknown };
        if o == Output::Join {
            return Guess::Unknown;
        }
        let quick: Option<u64> = self
            .media()
            .filter(|m| o.fits(m))
            .map(|m| {
                let r = recipe.clone().with_trim(self.trim_for(m));
                let active = r.active(m);
                let trim = r.trim;
                // Cutting pauses: the result's length, if they're known.
                let secs = if active.contains(&Action::Tighten) {
                    let spans = job::known_spans(m, &trim)?;
                    recipe::Timeline { spans: Some(spans.to_vec()), speed: 1.0 }.length(trim.length(m))
                } else {
                    trim.length(m)
                };
                o.quick_estimate(m, secs, active.is_empty())
            })
            .sum();
        if let Some(bytes) = quick {
            return Guess::Bytes(bytes);
        }
        match self.previews.get(&recipe.key()).map(|p| &p.result) {
            Some(Some(Ok((bytes, _)))) => Guess::Bytes(*bytes),
            Some(None) => Guess::Weighing,
            _ => Guess::Unknown,
        }
    }

    /// Chooses what it becomes (again: start).
    fn select(&mut self, o: Output, cx: &mut Context<Self>) {
        let same = match (self.recipe.output, o) {
            (Some(Output::Sound(_)), Output::Sound(_)) | (Some(Output::Stems(_)), Output::Stems(_)) => true,
            (a, b) => a == Some(b),
        };
        if same {
            self.start(cx);
            return;
        }
        // The sound keeps the format last chosen for it; stems their split.
        let o = match (o, self.recipe.output) {
            (Output::Sound(_), _) => Output::Sound(self.sound_format()),
            (Output::Stems(_), _) => Output::Stems(self.split),
            _ => o,
        };
        self.recipe.output = Some(o);
        self.naming = None;
        self.ensure_preview(self.recipe.key(), cx);
        if self.compare.is_some() {
            self.open_compare(cx);
        }
        cx.notify();
    }

    /// The sound format shown in "Just the sound".
    fn sound_format(&self) -> SoundFormat {
        match self.recipe.output {
            Some(Output::Sound(f)) => f,
            _ => self.media().find_map(|m| SoundFormat::of(&m.path)).unwrap_or(SoundFormat::Mp3),
        }
    }

    /// Steps "Just the sound"'s format (and chooses it).
    fn cycle_sound(&mut self, forward: bool, cx: &mut Context<Self>) {
        let f = self.sound_format();
        let f = if matches!(self.recipe.output, Some(Output::Sound(_))) {
            if forward { f.next() } else { f.prev() }
        } else {
            f
        };
        self.recipe.output = Some(Output::Sound(f));
        self.ensure_preview(self.recipe.key(), cx);
        cx.notify();
    }

    /// Steps Stems' split (and chooses it).
    fn cycle_split(&mut self, forward: bool, cx: &mut Context<Self>) {
        if matches!(self.recipe.output, Some(Output::Stems(_))) {
            self.split = if forward { self.split.next() } else { self.split.prev() };
        }
        self.recipe.output = Some(Output::Stems(self.split));
        self.naming = None;
        self.ensure_preview(self.recipe.key(), cx);
        cx.notify();
    }

    /// Steps an action's inline choice (Turn's way, Reframe's shape,
    /// Speed's pace), and turns it on.
    fn cycle_choice(&mut self, a: Action, forward: bool, cx: &mut Context<Self>) {
        fn step<T: Copy + PartialEq>(all: &[T], now: T, forward: bool) -> T {
            let i = all.iter().position(|x| *x == now).unwrap_or(0);
            let n = all.len();
            all[if forward { (i + 1) % n } else { (i + n - 1) % n }]
        }
        let on = self.recipe.actions.contains(&a);
        let shape = self.media().find(|m| m.kind == Kind::Video).map(|m| self.recipe.aspect(m));
        let p = &mut self.recipe.picture;
        // The first click turns it on with the choice shown; later ones step.
        if on {
            match a {
                Action::Turn => p.turn = step(&recipe::Turn::ALL, p.turn, forward),
                Action::Speed => p.speed = step(&recipe::Speed::ALL, p.speed, forward),
                Action::Reframe => {
                    p.aspect = Some(step(&recipe::Aspect::ALL, shape.unwrap_or(recipe::Aspect::Tall), forward));
                    p.frame_at = (0.5, 0.5);
                }
                _ => {}
            }
        }
        if on {
            self.naming = None;
            self.ensure_preview(self.recipe.key(), cx);
            cx.notify();
        } else {
            self.toggle_action(a, cx);
        }
    }

    /// Turns an action on or off. One that can't be done with the chosen
    /// output can only be turned off.
    fn toggle_action(&mut self, a: Action, cx: &mut Context<Self>) {
        if !self.recipe.actions.remove(&a) {
            if a.conflict(self.recipe.output).is_some() {
                return;
            }
            self.recipe.actions.insert(a);
            // Nothing chosen to make yet: the file's own kind, shown.
            if self.recipe.output.is_none() {
                let outs: Vec<Option<Output>> = self.media().map(|m| self.recipe.output_for(m)).collect();
                if let Some(first) = outs.first()
                    && outs.iter().all(|o| o == first)
                {
                    self.recipe.output = *first;
                }
            }
        }
        self.naming = None;
        self.ensure_preview(self.recipe.key(), cx);
        if self.compare.is_some() {
            self.open_compare(cx);
        }
        cx.notify();
    }

    fn toggle_extra(&mut self, e: Extra, cx: &mut Context<Self>) {
        if !self.recipe.extras.remove(&e) {
            if e.conflict(self.recipe.output).is_some() {
                return;
            }
            self.recipe.extras.insert(e);
        }
        cx.notify();
    }

    /// Weighs a recipe on the first file it fits (its size guess, and a
    /// sample for comparing). The analyses it needs run too.
    fn ensure_preview(&mut self, key: recipe::Key, cx: &mut Context<Self>) {
        let Some(o) = key.output else { return };
        if o == Output::Join {
            return;
        }
        let recipe = Recipe { output: key.output, actions: key.actions.clone(), ..self.recipe.clone() };
        let Some(first) = self.media().find(|m| o.fits(m)).cloned() else { return };
        let trim = self.trim_for(&first);
        if self.previews.get(&key).is_some_and(|p| p.trim == trim && p.path == first.path) {
            return;
        }
        // With several files, the first one's guess stands for them all,
        // scaled by their total length.
        let total: f64 = self.media().filter(|m| o.fits(m)).map(|m| self.trim_for(m).length(m)).sum();
        let path = first.path.clone();
        self.previews.insert(key.clone(), Preview { path: path.clone(), trim, result: None });
        let recipe = recipe.with_trim(trim);
        cx.spawn(async move |this, cx| {
            let m = first.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let w = job::weigh(&m, &recipe).map_err(|e| format!("{e:#}"))?;
                    let one = trim.length(&m).max(0.1);
                    let bytes = (w.bytes as f64 * total / one) as u64;
                    Ok((bytes, w.sample.map(Arc::new)))
                })
                .await;
            this.update(cx, |s, cx| {
                // Only if it's still for this file and this cut.
                if let Some(p) = s.previews.get_mut(&key)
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
        if !self.runnable() {
            return;
        }
        let job = match self.recipe.output {
            Some(Output::Join) => match self.join_parts() {
                Some(parts) => Job::Join(parts),
                None => return,
            },
            _ => Job::Make(self.recipe.clone()),
        };
        self.recent.used(&self.recipe);
        self.run(job, cx);
        self.compare = None;
    }

    fn run(&mut self, job: Job, cx: &mut Context<Self>) {
        // A name being typed counts, Enter or not.
        if let Some(n) = self.naming.take()
            && let Some((key, input, _)) = self.naming_target()
        {
            let text = n.text.trim().to_string();
            self.custom_name = (!text.is_empty()).then_some((key, input, text));
        }
        let jobs: Vec<(PathBuf, Job)> = match &job {
            Job::Make(r) => self
                .media()
                .filter(|m| r.fits(m))
                .map(|m| (m.path.clone(), Job::Make(r.clone().with_trim(self.trim_for(m)))))
                .collect(),
            Job::Send(_) => Vec::new(),
            Job::Join(parts) => parts.first().map(|(p, _)| (p.clone(), job.clone())).into_iter().collect(),
        };
        let single = jobs.len() == 1;
        let names: Vec<Option<String>> = jobs
            .iter()
            .map(|(input, job)| match job {
                Job::Make(r) if single => self.name_for(&r.key(), input),
                _ => None,
            })
            .collect();
        self.naming = None;
        self.batch.update(cx, |b, cx| {
            for ((input, job), name) in jobs.into_iter().zip(names) {
                b.add_named(input, job, name, cx);
            }
        });
    }

    /// The name the user gave this recipe's result from `input`, if they did.
    fn name_for(&self, key: &recipe::Key, input: &std::path::Path) -> Option<String> {
        self.custom_name.as_ref().filter(|(k, p, _)| k == key && p == input).map(|(_, _, n)| n.clone())
    }

    /// When one file is being made into something: the recipe, the file,
    /// and where the result will go.
    fn naming_target(&self) -> Option<(recipe::Key, PathBuf, PathBuf)> {
        if self.recipe.output.is_none() || self.recipe.output == Some(Output::Join) {
            return None;
        }
        let mut fitting = self.media().filter(|m| self.recipe.fits(m));
        let m = fitting.next()?;
        if fitting.next().is_some() {
            return None;
        }
        let key = self.recipe.key();
        let name = self.name_for(&key, &m.path);
        let out = self.recipe_for(m).output_path(m, name.as_deref())?;
        Some((key, m.path.clone(), out))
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
                if let Some((key, input, _)) = self.naming_target() {
                    self.custom_name = (!text.is_empty()).then_some((key, input, text));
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

    // -------------------------------------------------------------- compare

    /// The chosen recipe makes a picture worth comparing by eye.
    fn comparable(&self) -> bool {
        let Some(o) = self.recipe.output else { return false };
        let changes = !self.recipe.actions.is_empty();
        o.is_video() && o != Output::Loop && (o.plan().is_some() || changes)
    }

    fn open_compare(&mut self, cx: &mut Context<Self>) {
        if !self.comparable() {
            self.compare = None;
            return;
        }
        let key = self.recipe.key();
        // At 100%: in the whole frame, shrunk to fit, they look alike.
        let view = self.compare.as_ref().map_or(View::Actual, |c| c.view);
        self.compare = Some(Compare { key: key.clone(), view, before: None, after: None, error: None, split: 0.5, loaded_for: None });
        self.ensure_preview(key, cx);
        self.refresh_compare(cx);
        cx.notify();
    }

    /// Loads the compare frames once the sample is ready.
    fn refresh_compare(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.compare.as_ref().map(|c| c.key.clone()) else { return };
        let Some(o) = key.output else { return };
        let Some(m) = self.media().find(|m| o.fits(m)).cloned() else { return };
        let Some(c) = &mut self.compare else { return };
        let Some(preview) = self.previews.get(&key).filter(|p| p.path == m.path) else { return };
        let sample = match &preview.result {
            Some(Ok((_, Some(sample)))) => sample.clone(),
            Some(Ok((_, None))) => {
                c.error = Some("nothing to see: the picture isn't changed".into());
                return;
            }
            Some(Err(e)) => {
                c.error = Some(e.clone());
                return;
            }
            None => return,
        };
        let id = (Arc::as_ptr(&sample) as usize) ^ (c.view == View::Actual) as usize;
        if c.loaded_for == Some(id) {
            return;
        }
        c.loaded_for = Some(id);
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
                        sample.source_time(mid),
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
                    && c.key == key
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
        let k = self.theatre_k.value;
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
        let value = |s: &Self| match handle {
            Handle::Start => s.trim.start,
            Handle::End => s.trim.end.unwrap_or(duration),
            Handle::Playhead => s.playhead,
        };
        let before = value(self);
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
        // The pointer's speed, smoothed, for when it lets go.
        let since = self.drag_moved_at.elapsed().as_secs_f32();
        if since > 0.001 {
            let v = ((value(self) - before) as f32 / since).clamp(-60.0, 60.0);
            self.drag_v = if since > 0.1 { v } else { 0.6 * self.drag_v + 0.4 * v };
            self.drag_moved_at = Instant::now();
        }
        self.moved_at = Instant::now();
        cx.notify();
    }

    // ------------------------------------------------------------ animation

    /// Something's being worked out and there's no telling how long: a
    /// sample being made, compare pictures being fetched, a job that can't
    /// count (an upload, the speech model loading).
    fn waiting(&self, cx: &App) -> bool {
        let sampling = self.previews.get(&self.recipe.key()).is_some_and(|p| p.result.is_none())
            || matches!(self.hovered, Some(Hover::Output(o)) if self.guess(&self.with_output(o)) == Guess::Weighing);
        let comparing = self.compare.as_ref().is_some_and(|c| c.before.is_none() && c.error.is_none());
        let uncertain = self.batch.read(cx).tasks.iter().any(|t| matches!(t.state, State::Running(None)));
        let testing = self.card.as_ref().is_some_and(|c| matches!(c.status, Some(None)));
        sampling || comparing || uncertain || testing
    }

    fn animate(&mut self, cx: &mut Context<Self>) -> f32 {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.1);
        self.last = now;
        self.dt = dt;
        self.frame += 1;
        let batch = self.batch.read(cx);
        let busy = !batch.idle();
        let dragging = cx.has_active_drag();
        let open = !self.files.is_empty() || busy;
        // With reduced motion, the idle drift stands still.
        let lively = busy || dragging || self.player.is_some() || self.waiting_k > 0.01;
        if !spring::reduced() || lively {
            self.clock += dt;
        }
        let t = self.clock;

        let activity = if dragging {
            0.9
        } else if self.player.is_some() {
            // The bubble lives with the sound.
            0.2 + 0.7 * self.vu[0].max(self.vu[1]).powi(2)
        } else if busy {
            0.55
        } else if self.bubble_hovered && !open {
            0.3
        } else if open {
            0.25
        } else {
            0.14
        };
        let mut ambient = (self.activity - activity).abs() > 0.002;
        ease(&mut self.activity, activity, 3.0, dt);
        self.swell.set_target(if dragging { 1.0 } else { 0.0 });
        self.swell.step(dt, WOBBLY);
        if !spring::reduced() || lively {
            self.flow += dt * (0.6 + 3.0 * self.activity);
        }
        // The panel blooms open, and folds away a little quicker.
        self.reveal.set_target(if open { 1.0 } else { 0.0 });
        self.reveal.step(dt, if open { GENTLE } else { FOLD });
        if open != self.drops_open {
            self.drops_open = open;
            self.drops_changed = now;
        }
        let thumb = if self.thumb.is_some() { 1.0 } else { 0.0 };
        ambient |= (self.thumb_alpha - thumb).abs() > 0.002;
        ease(&mut self.thumb_alpha, thumb, 2.0, dt);
        self.theatre_k.set_target(if self.theatre { 1.0 } else { 0.0 });
        self.theatre_k.step(dt, SNAPPY);
        // Room for Reframe's frame, clear of the timeline.
        let framing = self.single_timed().is_some_and(|m| m.kind == Kind::Video && self.recipe.active(m).contains(&Action::Reframe));
        self.room.set_target(if framing { 1.0 } else { 0.0 });
        self.room.step(dt, GENTLE);
        // The controls: there while paused, or for a while after the pointer
        // moves, or while anything's held.
        let held = self.frame_drag.is_some() || self.dial_drag.is_some() || self.dragging.is_some() || self.eq_drag.is_some();
        // Over a video only: a recording's waveform is what's being watched.
        let video = self.single_timed().is_some_and(|m| m.kind == Kind::Video);
        let watching = video && self.player.is_some() && !held && self.chrome_at.elapsed().as_secs_f32() > 2.5;
        self.chrome.set_target(if watching { 0.0 } else { 1.0 });
        self.chrome.step(dt, if watching { FOLD } else { SNAPPY });
        self.step_drawn(dt);

        let fill = if busy {
            0.04 + 0.96 * batch.progress()
        } else if self.finished_at.is_some_and(|at| at.elapsed().as_secs_f32() < 1.4) {
            1.0
        } else {
            0.0
        };
        let rate = if fill > self.fill { 4.0 } else { 1.2 };
        ambient |= (self.fill - fill).abs() > 0.002;
        ease(&mut self.fill, fill, rate, dt);
        let waiting = self.waiting(cx);
        let w = if waiting { 1.0 } else { 0.0 };
        ambient |= (self.waiting_k - w).abs() > 0.002;
        ease(&mut self.waiting_k, w, 3.0, dt);
        if self.waiting_k > 0.01 {
            self.activity = self.activity.max(0.85 * self.waiting_k);
        }

        // The bubble takes the result's size (as the square root, gently),
        // for what's hovered or else what's chosen.
        let target = (|| {
            let o = match self.hovered {
                Some(Hover::Output(o)) => o,
                _ => self.recipe.output?,
            };
            let Guess::Bytes(bytes) = self.guess(&self.with_output(o)) else { return None };
            let input: u64 = self.media().filter(|m| o.fits(m)).map(|m| m.size).sum();
            (input > 0).then(|| (bytes as f32 / input as f32).sqrt().clamp(0.72, 1.3))
        })()
        .unwrap_or(1.0);
        // A card or the comparison: the bubble shrinks and floats up.
        let comparing = self.compare.is_some() || self.card.is_some();
        let size = if self.files.is_empty() || comparing { 1.0 } else { target };
        self.bubble_scale.set_target(size * if comparing { 0.4 } else { 1.0 });
        self.bubble_scale.step(dt, GENTLE);
        for (i, e) in recipe::EXTRAS.into_iter().enumerate() {
            let k = if self.recipe.extras.contains(&e) { 1.0 } else { 0.0 };
            ambient |= (self.sat_k[i] - k).abs() > 0.002;
            ease(&mut self.sat_k[i], k, 5.0, dt);
        }
        // An output rested on a moment gets weighed.
        if let Some(Hover::Output(o)) = self.hovered
            && self.hovered_at.elapsed().as_secs_f32() > 0.35
            && self.guess(&self.with_output(o)) == Guess::Unknown
            && !self.previews.contains_key(&self.with_output(o).key())
        {
            self.ensure_preview(self.with_output(o).key(), cx);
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
        ambient |= d.abs() > 0.002;
        self.ambient_moving = ambient;
        t
    }

    /// The timeline's ends and playhead as drawn: exactly where they are
    /// while anything's dragged or playing; otherwise springing there (so a
    /// released handle carries on a little and settles).
    fn step_drawn(&mut self, dt: f32) {
        let (start, end) = self.cut();
        let real = [start as f32, end as f32, self.playhead as f32];
        let exact = self.dragging.is_some() || self.player.is_some();
        for (s, r) in self.drawn.iter_mut().zip(real) {
            if exact {
                s.snap(r);
            } else {
                s.set_target(r);
                s.step(dt, GENTLE);
            }
        }
    }

    /// Lets go of what was dragged: its drawn self keeps the pointer's
    /// speed, and settles where it was let go.
    fn release_drag(&mut self, handle: Handle) {
        let i = match handle {
            Handle::Start => 0,
            Handle::End => 1,
            Handle::Playhead => 2,
        };
        // A pointer that had stopped before letting go has no speed left.
        let v = if self.drag_moved_at.elapsed() < Duration::from_millis(60) { self.drag_v } else { 0.0 };
        self.drawn[i].velocity = v;
        self.drag_v = 0.0;
    }

    /// Anything still moving that wants every frame.
    fn moving(&self, cx: &App) -> bool {
        let springs = [&self.reveal, &self.theatre_k, &self.swell, &self.bubble_scale, &self.bubble_lift, &self.room, &self.chrome];
        springs.iter().any(|s| !s.settled())
            || self.drawn.iter().any(|s| !s.settled())
            || self.drops_moving.get()
            || self.player.is_some()
            || self.resume
            || self.dragging.is_some()
            || self.frame_drag.is_some()
            || self.dial_drag.is_some()
            || self.eq_drag.is_some()
            || cx.has_active_drag()
            || !self.batch.read(cx).idle()
            || self.waiting(cx)
    }

    /// Asks for the next frame only when something needs it: every frame
    /// while anything moves; ~30 fps for the idle drift and slow things
    /// (a caret, a waveform filling in); none at all when still.
    fn schedule_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.moving(cx) {
            window.request_animation_frame();
            return;
        }
        let weigh_soon = matches!(self.hovered, Some(Hover::Output(o)) if self.guess(&self.with_output(o)) == Guess::Unknown
            && !self.previews.contains_key(&self.with_output(o).key()));
        let slow = !spring::reduced()
            || self.ambient_moving
            || self.theatre
            || self.naming.is_some()
            || self.card.is_some()
            || weigh_soon
            || self.envelope.as_ref().is_some_and(|e| !e.done.load(std::sync::atomic::Ordering::Relaxed));
        if slow && !self.tick_pending {
            self.tick_pending = true;
            // Aim for 33 ms frame to frame: wait less when frames are slow.
            let interval = self.tick_at.elapsed().as_secs_f32() * 1000.0;
            self.tick_at = Instant::now();
            if interval < 200.0 {
                self.tick_ms = (self.tick_ms + 0.3 * (33.0 - interval)).clamp(2.0, 33.0);
            }
            let wait = Duration::from_micros((self.tick_ms * 1000.0) as u64);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                this.update(cx, |s, cx| {
                    s.tick_pending = false;
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    // ---------------------------------------------------------------- sound

    /// What the sound actions found about the file in view, once read.
    fn found(&self) -> Option<crate::wave::Found> {
        let e = self.envelope.as_ref()?;
        e.done.load(std::sync::atomic::Ordering::Relaxed).then(|| *e.found.lock().unwrap())
    }

    /// Whether a sound action belongs in the columns now: Both ears only
    /// for a one-sided file, EQ once there's a curve (both once chosen).
    fn offered(&self, a: Action) -> bool {
        self.recipe.actions.contains(&a)
            || match a {
                Action::BothEars => self.found().is_some_and(|f| f.one_sided().is_some()),
                Action::Eq => !self.recipe.sound.eq.is_flat(),
                Action::Declip => self.single_timed().is_some_and(|m| self.clipped.get(&m.path) == Some(&Some(true))),
                _ => true,
            }
    }

    /// Level voices' plan for the file in view, once worked out.
    fn level_plan(&self) -> Option<Arc<crate::level::Plan>> {
        let m = self.single_timed()?;
        job::known_plan(m, &self.trim)
    }

    /// What Level voices brings along without being chosen: Normalise
    /// always; Clean up when it lifts a voice a lot.
    fn implied(&self) -> Vec<Action> {
        let level = self.media().any(|m| self.recipe.active(m).contains(&Action::LevelVoices));
        let declip = self.media().any(|m| self.recipe.active(m).contains(&Action::Declip));
        let mut v = Vec::new();
        if (level || declip) && !self.recipe.actions.contains(&Action::Normalise) {
            v.push(Action::Normalise);
        }
        if level
            && !self.recipe.actions.contains(&Action::CleanUp)
            && self.level_plan().is_some_and(|p| p.useful() && p.max_boost > crate::level::CLEAN_ABOVE)
        {
            v.push(Action::CleanUp);
        }
        v
    }

    /// Starts working out Level voices' plan for the file in view, if it's
    /// wanted and the speakers model is here (it's fetched only when making).
    fn want_level_plan(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.single_timed().cloned() else { return };
        if !self.recipe.active(&m).contains(&Action::LevelVoices)
            || self.level_busy.is_some()
            || job::known_plan(&m, &self.trim).is_some()
            || crate::level::model().is_none()
        {
            return;
        }
        let trim = self.trim;
        self.level_busy = Some((m.path.clone(), trim));
        cx.spawn(async move |this, cx| {
            let r = cx.background_executor().spawn(async move { job::level_plan(&m, &trim, false, |_| {}) }).await;
            if let Err(e) = r {
                eprintln!("medipulator: levelling voices: {e:#}");
            }
            this.update(cx, |s, cx| {
                s.level_busy = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// What playback should do to the sound: the live effects, and the
    /// filter to decode through (Clean up).
    fn sound_fx(&self) -> (sound::Fx, Option<String>) {
        let Some(m) = self.single_timed() else { return Default::default() };
        if self.ab_original {
            return Default::default();
        }
        let mut active = self.recipe.active(m);
        active.extend(self.implied());
        let found = self.found().unwrap_or_default();
        let settings = &self.recipe.sound;
        let mut fx = sound::Fx::default();
        if active.contains(&Action::Eq) {
            fx.eq = Some(settings.eq);
        }
        if active.contains(&Action::RemoveHum) {
            fx.hum = Some(settings.mains.unwrap_or(found.mains()));
        }
        if active.contains(&Action::BothEars) {
            fx.ear = Some(settings.ear.or(found.one_sided()).unwrap_or(0));
        }
        if active.contains(&Action::Normalise) {
            let (a, b) = self.cut();
            let target = sound::target_lufs(self.recipe.output_for(m));
            let lift = self.envelope.as_ref().and_then(|e| e.loudness(a, b)).map_or(0.0, |l| (target - l).clamp(-20.0, 24.0));
            fx.normalise = Some(lift);
        }
        if active.contains(&Action::LevelVoices)
            && let Some(p) = self.level_plan().filter(|p| p.useful())
        {
            fx.level = Some(sound::LevelCurve { start: self.trim.start, gains: p.gains.clone() });
            // After levelling, everyone is about as loud as the loudest was.
            let target = sound::target_lufs(self.recipe.output_for(m));
            fx.normalise = Some((target - (p.target - 0.691)).clamp(-20.0, 24.0));
        }
        // What can't run live: decoded through ffmpeg's own filters.
        let mut decode = Vec::new();
        if active.contains(&Action::Declip) {
            decode.push(sound::DECLIP.to_string());
        }
        if active.contains(&Action::CleanUp) {
            decode.push(sound::clean_filter());
        }
        if active.contains(&Action::DeEss) {
            decode.push(sound::DEESS.to_string());
        }
        (fx, (!decode.is_empty()).then(|| decode.join(",")))
    }

    /// Keeps playback's sound in step with the recipe: live effects change
    /// at once; Clean up starts the sound again from where it is.
    /// The picture actions the theatre shows as it plays (Turn, Brighten).
    fn style(&self) -> Style {
        let Some(m) = self.single_timed().filter(|m| m.kind == Kind::Video) else { return Style::default() };
        let active = self.recipe.active(m);
        let turn = active.contains(&Action::Turn).then_some(self.recipe.picture.turn);
        let look = if active.contains(&Action::Brighten) { job::known_look(m, &self.trim).filter(|l| !l.is_none()) } else { None };
        let grade = Some(self.recipe.picture.grade).filter(|g| active.contains(&Action::Colour) && !g.is_neutral());
        // The vignette is round the reframed picture (it comes after the crop).
        let (sw, sh) = (m.width.max(1) as f32, m.height.max(1) as f32);
        let (x, y, fw, fh) = if active.contains(&Action::Reframe) {
            let (x, y, w, h) = self.recipe.frame(m);
            (x as f32, y as f32, w as f32, h as f32)
        } else {
            (0.0, 0.0, sw, sh)
        };
        let vignette_box = ((x + fw / 2.0) / sw, (y + fh / 2.0) / sh, (fw * fw + fh * fh).sqrt() / 2.0 / sw, sw / sh);
        Style { turn, look, grade, vignette_box }
    }

    /// Where the video goes in the theatre: the whole panel, or (Reframe
    /// on) the clear space above the timeline, so every edge of the frame
    /// can be reached.
    fn video_area(&self, w: f32, h: f32) -> (f32, f32, f32, f32) {
        let (x, y, vw, vh) = video_rect(w, h);
        let k = self.room.value.clamp(0.0, 1.0);
        let top = 64.0;
        let bottom = theatre_strip(w, h).1 - 18.0;
        (x + 40.0 * k, lerp(y, top, k), vw - 80.0 * k, lerp(vh, bottom - top, k))
    }

    /// The video's size as the theatre shows it (turned, if it will be).
    fn shown_dims(&self, m: &Media) -> (u32, u32) {
        if self.style().turn.is_some_and(recipe::Turn::sideways) { (m.height, m.width) } else { (m.width, m.height) }
    }

    /// A frame for the theatre, in the current style.
    fn shown(&self, pic: Arc<Picture>, at: f64, exact: bool) -> Shown {
        let style = self.style();
        Shown { image: pic.render_styled(&style), raw: pic, style, at, exact }
    }

    /// How fast playback runs (Speed, as it will be made).
    fn live_speed(&self) -> f64 {
        match self.single_timed() {
            Some(m) if self.recipe.active(m).contains(&Action::Speed) => self.recipe.picture.speed.factor(),
            _ => 1.0,
        }
    }

    /// Starts working out Brighten's look for the file in view, if it's on.
    fn want_look(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.single_timed().filter(|m| m.kind == Kind::Video).cloned() else { return };
        if self.look_busy || !self.recipe.active(&m).contains(&Action::Brighten) || job::known_look(&m, &self.trim).is_some() {
            return;
        }
        self.look_busy = true;
        let trim = self.trim;
        cx.spawn(async move |this, cx| {
            let r = cx.background_executor().spawn(async move { job::look(&m, &trim) }).await;
            if let Err(e) = r {
                eprintln!("medipulator: looking at the light: {e:#}");
            }
            this.update(cx, |s, cx| {
                s.look_busy = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Once a recording's waveform shows peaks at full scale: whether it
    /// really clipped (only then is Repair clipping offered).
    fn want_clip_check(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.single_timed().filter(|m| m.has_audio) else { return };
        if self.clipped.contains_key(&m.path) || self.clips.as_ref().is_none_or(|(_, c)| c.is_empty()) {
            return;
        }
        let path = m.path.clone();
        self.clipped.insert(path.clone(), None);
        cx.spawn(async move |this, cx| {
            let p = path.clone();
            let found = cx.background_executor().spawn(async move { sound::clipped(&p) }).await;
            this.update(cx, |s, cx| {
                s.clipped.insert(path, Some(found));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Peaks are caught: something on brings them under full scale.
    fn peaks_caught(&self) -> bool {
        self.single_timed().is_some_and(|m| {
            let mut active = self.recipe.active(m);
            active.extend(self.implied());
            !self.ab_original && (active.contains(&Action::Normalise) || active.contains(&Action::LevelVoices))
        })
    }

    /// Something in the recipe changes the sound (so A/B means something).
    fn changes_sound(&self) -> bool {
        self.single_timed().is_some_and(|m| m.has_audio && self.recipe.active(m).iter().any(|a| a.is_sound()))
    }

    /// The A/B pill: which sound is playing; click (or C) to switch.
    fn ab_pill(&self, x: f32, y: f32, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if !self.changes_sound() || (self.player.is_none() && !self.ab_original) {
            return None;
        }
        let accent = hsla(self.hue, 0.75, 0.68, 1.0);
        let side = |letter: &'static str, words: &'static str, lit: bool| {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(9.0))
                .h(px(22.0))
                .rounded(px(11.0))
                .bg(if lit { accent.opacity(0.32) } else { white(0.0) })
                .text_color(if lit { white(0.95) } else { white(0.45) })
                .child(div().text_size(px(11.0)).font_weight(gpui::FontWeight::BOLD).child(letter))
                .child(div().text_size(px(11.5)).child(words))
        };
        Some(
            div()
                .id("ab")
                .absolute()
                .left(px(x))
                .top(px(y))
                .flex()
                .items_center()
                .gap(px(2.0))
                .p(px(2.0))
                .rounded(px(13.0))
                .bg(hsla(0.0, 0.0, 0.03, 0.75))
                .border_1()
                .border_color(white(0.1))
                .cursor_pointer()
                .occlude()
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.ab_original = !this.ab_original;
                    cx.notify();
                }))
                .child(side("A", "original", self.ab_original))
                .child(side("B", "as made", !self.ab_original))
                .child(div().px(px(7.0)).text_size(px(11.0)).text_color(white(0.4)).child("C"))
                .into_any_element(),
        )
    }

    fn sync_sound(&mut self, window: &Window, cx: &mut Context<Self>) {
        // A/B belongs to the theatre and the comparison.
        if !self.theatre && self.compare.is_none() {
            self.ab_original = false;
        }
        self.want_level_plan(cx);
        self.step_meter();
        let (fx, decode) = self.sound_fx();
        // Overs belong to the sound as it was: a change starts afresh.
        if fx != self.overs_for {
            self.overs.clear();
            self.overs_for = fx.clone();
        }
        self.live.set(fx);
        self.want_look(cx);
        self.want_clip_check(cx);
        // The picture in the theatre follows Turn and Brighten.
        let style = self.style();
        // Playing: the player draws them so (a few frames on); paused: this
        // one is redrawn here, at once.
        if let Some(p) = &self.player {
            *p.style.lock().unwrap() = style;
        } else if let Some(sh) = &mut self.shown
            && sh.style != style
        {
            sh.image = sh.raw.render_styled(&style);
            sh.style = style;
        }
        let speed = self.live_speed();
        if self.player.as_ref().is_some_and(|p| p.decode_filter != decode || p.speed != speed) {
            self.pause();
            self.play(window);
        }
    }

    /// Reads the meter from what's playing: the level falls back at
    /// ~24 dB a second; a peak is held 1.5 s; going over −1.5 dB flashes the
    /// bubble and marks the waveform. Also finds, once, where the recording
    /// itself clips.
    fn step_meter(&mut self) {
        let dt = self.dt;
        let scale = |x: f32| ((20.0 * x.max(1e-6).log10() + 48.0) / 48.0).clamp(0.0, 1.0);
        let reading = self.player.as_ref().and_then(|p| p.meter());
        let at = self.player.as_ref().map(|p| p.position());
        for c in 0..2 {
            let (peak, _) = reading.map_or((0.0, 0.0), |r| r[c]);
            let p = scale(peak);
            self.vu[c] = if p > self.vu[c] { p } else { (self.vu[c] - dt * 0.5).max(p) };
            if p >= self.vu_hold[c].0 || self.vu_hold[c].1.elapsed() > Duration::from_millis(1500) {
                self.vu_hold[c] = (p, Instant::now());
            }
            if peak >= OVER {
                self.over_at = Some(Instant::now());
                if let Some(t) = at
                    && self.overs.last().is_none_or(|l| (t - l).abs() > 0.1)
                {
                    self.overs.push(t);
                }
            }
        }
        if let Some(e) = &self.envelope
            && e.done.load(std::sync::atomic::Ordering::Relaxed)
            && self.clips.as_ref().is_none_or(|(k, _)| *k != Arc::as_ptr(e) as usize)
        {
            let bins = e.bins.lock().unwrap();
            let marks: Vec<f64> = bins
                .iter()
                .enumerate()
                .filter(|(_, b)| b.peak >= 0.985)
                .map(|(i, _)| i as f64 * e.secs_per_bin)
                .collect();
            self.clips = Some((Arc::as_ptr(e) as usize, Arc::new(marks)));
        }
    }

    /// Remove hum's mains: what was found, or the user's choice.
    fn mains(&self) -> u32 {
        self.recipe.sound.mains.unwrap_or_else(|| self.found().unwrap_or_default().mains())
    }

    /// Where the sound desk goes: (the pills' top, the EQ's rect). Under a
    /// recording's waveform; over a video, a panel above its timeline.
    fn desk_geometry(&self) -> (f32, (f32, f32, f32, f32)) {
        let (w, h) = self.viewport;
        if self.single_timed().is_some_and(|m| m.kind == Kind::Video) {
            let (_, strip_y, _) = theatre_strip(w, h);
            let ew = (w - 120.0).min(820.0);
            let eh = 150.0;
            let ey = strip_y - 44.0 - eh;
            (ey - 48.0, ((w - ew) / 2.0, ey, ew, eh))
        } else {
            (desk_top(w, h), eq_rect(w, h))
        }
    }

    /// An EQ point moved to (x, y) in the window.
    fn drag_eq(&mut self, i: usize, x: f32, y: f32) {
        let (_, (ex, ey, ew, eh)) = self.desk_geometry();
        let b = &mut self.recipe.sound.eq.bands[i];
        b.freq = eq_freq((x - ex) / ew);
        b.gain = (((ey + eh / 2.0 - y) / (eh / 2.0 - EQ_PAD)) * EQ_RANGE).clamp(-EQ_RANGE, EQ_RANGE);
        // Near the middle line: exactly flat.
        if b.gain.abs() < 0.4 {
            b.gain = 0.0;
        }
        self.recipe.actions.insert(Action::Eq);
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
        let (_, decode) = self.sound_fx();
        match Player::start(&m, self.playhead, vw, vh, self.live.clone(), decode, self.live_speed(), self.style()) {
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

    /// Moves the playhead; playing carries on from there.
    fn seek(&mut self, t: f64) {
        self.resume = self.player.is_some() || self.resume;
        self.pause();
        let duration = self.single_timed().map_or(0.0, |m| m.duration);
        self.playhead = t.clamp(0.0, (duration - 0.04).max(0.0));
        self.moved_at = Instant::now();
    }

    /// The video's size in device pixels where it's shown (at most 1080p:
    /// enough to judge, light to decode).
    fn video_pixels(&self, m: &Media, window: &Window) -> (usize, usize) {
        let (_, _, rw, rh) = self.video_area(self.viewport.0, self.viewport.1);
        let scale = window.scale_factor();
        player::fit(m.width, m.height, (rw * scale).min(1920.0), (rh * scale).min(1080.0))
    }

    /// Each frame in the theatre: advances playback, or fetches the frame
    /// at the playhead (proxy at once, the exact one once it rests).
    fn update_video(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.theatre_k.value <= 0.0 {
            return;
        }
        if std::mem::take(&mut self.resume) && self.player.is_none() && self.dragging.is_none() {
            self.play(window);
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
            if let Some((at, r)) = p.picture() {
                self.shown = Some(Shown { image: r.image, raw: r.raw, style: r.style, at, exact: true });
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
                self.shown = Some(self.shown(pic, t, false));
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
                            s.shown = Some(s.shown(Arc::new(pic), t, false));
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
                        s.shown = Some(s.shown(Arc::new(pic), t, true));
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
        let video = self.single_timed().filter(|m| m.kind == Kind::Video).map(|m| self.shown_dims(m));
        let want = match video {
            // In the theatre the window takes the video's shape, so the
            // picture runs to its edges.
            Some((vw, vh)) if self.theatre => theatre_size(vw, vh, cx),
            _ if open || self.reveal.value > 0.01 => full_size(cx),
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
    (40.0, h * 0.12, w - 80.0, h * 0.36)
}

/// Under a recording's waveform in the theatre: the sound actions' row.
fn desk_top(w: f32, h: f32) -> f32 {
    let (_, y, _, wh) = audio_wave_rect(w, h);
    y + wh + 46.0
}

/// And under that, the EQ: (left, top, width, height).
fn eq_rect(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let ew = (w - 80.0).min(880.0);
    let top = desk_top(w, h) + 48.0;
    ((w - ew) / 2.0, top, ew, (h - top - 44.0).clamp(90.0, 210.0))
}

/// What counts as too loud (linear; −1.5 dB, Normalise's ceiling).
const OVER: f32 = 0.841;

/// The EQ's room above and below its ±range.
const EQ_PAD: f32 = 12.0;

/// Across the EQ (0..1) → Hz, on a log scale; and back.
fn eq_freq(u: f32) -> f32 {
    let (lo, hi) = EQ_FREQS;
    lo * (hi / lo).powf(u.clamp(0.0, 1.0))
}

fn eq_u(f: f32) -> f32 {
    let (lo, hi) = EQ_FREQS;
    (f / lo).ln() / (hi / lo).ln()
}

/// Each EQ point's own colour (the neon sweep, low to high).
const EQ_HUES: [(f32, f32, f32); 5] = [(0.08, 0.95, 0.58), (0.97, 0.9, 0.62), (0.88, 0.85, 0.62), (0.76, 0.85, 0.66), (0.53, 0.85, 0.6)];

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
    (h - 180.0).min(by + RADIUS + 190.0)
}

/// Where the heading ("1 recording · 1 video") starts; with several files
/// it leaves room above for their chips.
fn header_top(by: f32, radius: f32, files: usize) -> f32 {
    let floor = if files > 1 { 64.0 } else { 26.0 };
    (by - radius - 108.0).max(floor)
}

fn bubble_centre(w: f32, h: f32) -> (f32, f32) {
    // In the middle, so the bubble stays put on screen as the window grows
    // round it (the GNOME extension keeps the window's centre still).
    (w / 2.0, h / 2.0 - 30.0 * (h / FULL.1).min(1.0))
}

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.animate(cx);
        self.sync_sound(window, cx);
        self.fit_window(window, cx);
        self.schedule_frame(window, cx);
        if std::env::var_os("MEDIPULATOR_FPS").is_some() {
            // Hidden: frames drawn each second, and why.
            thread_local!(static COUNT: Cell<(Instant, u32)> = Cell::new((Instant::now(), 0)));
            COUNT.with(|c| {
                let (since, n) = c.get();
                if since.elapsed() >= Duration::from_secs(1) {
                    eprintln!("{n} fps · moving {} · ambient {} · reduced {} · act {:.4} fill {:.4} wait {:.4} thumb {:.4} hue {:.4} sat {:?}", self.moving(cx), self.ambient_moving, spring::reduced(), self.activity, self.fill, self.waiting_k, self.thumb_alpha, self.hue, self.sat_k);
                    c.set((Instant::now(), 0));
                } else {
                    c.set((since, n + 1));
                }
            });
        }

        let viewport = window.viewport_size();
        let (w, h) = (f32::from(viewport.width), f32::from(viewport.height));
        self.viewport = (w, h);
        // The window may not have resized yet: lay out for what it is.
        let compact = w < 500.0;
        let (bx, by) = if compact { (w / 2.0, h / 2.0) } else { bubble_centre(w, h) };
        let reveal = if compact { 0.0 } else { self.reveal.value.clamp(0.0, 1.0) };
        let shown = smoothstep(0.35, 1.0, reveal);
        // A card or the comparison: the bubble floats up above it.
        let comparing = self.compare.is_some() || self.card.is_some();

        let base_r = COMPACT_RADIUS + (RADIUS - COMPACT_RADIUS) * reveal;
        self.update_video(window, cx);
        // The theatre's spring overshoots a touch: the corner bubble may dip
        // past its spot, but nothing fades below nothing.
        let tk = self.theatre_k.value.max(0.0);
        let calm = (1.0 - tk).clamp(0.0, 1.0);
        // Waiting: the bubble breathes.
        let breath = 1.0 + 0.06 * self.waiting_k * (t * std::f32::consts::TAU * 0.8).sin();
        let scale = lerp(1.0, self.bubble_scale.value, if comparing { 1.0 } else { reveal });
        let radius = base_r * (1.0 + 0.1 * self.swell.value) * breath * scale;
        // Floating up above a card or the comparison, by a spring.
        let lift = if comparing { 30.0 + base_r * 0.4 + 20.0 - by } else { 0.0 };
        self.bubble_lift.set_target(lift);
        self.bubble_lift.step(self.dt, GENTLE);
        let by_draw = by + self.bubble_lift.value;
        // In the theatre the bubble floats up to the corner: the way back.
        let level = if self.player.is_some() { self.vu[0].max(self.vu[1]) } else { 0.0 };
        let radius = lerp(radius, 15.0 + 9.0 * level * level, tk);
        let bx = lerp(bx, 36.0, tk);
        let by_draw = lerp(by_draw, 34.0, tk);
        let thumb = self.thumb.clone();
        // What's being done, as little bubbles inside.
        let marks: Vec<Action> = self
            .recipe
            .actions
            .iter()
            .copied()
            .filter(|a| a.conflict(self.recipe.output).is_none() && self.media().any(|m| a.fits(m)))
            .collect();
        let look = Look {
            activity: self.activity,
            hue: self.hue,
            tint: if self.files.is_empty() { 0.0 } else { 0.18 },
            glass: if self.files.is_empty() { 0.55 } else { 0.15 },
            fill: self.fill,
            opacity: 1.0,
            flow: self.flow,
            t,
            marks: (!self.files.is_empty()).then_some(marks.len()),
        };
        let thumb_alpha = self.thumb_alpha * 0.9;
        let cache = self.cache.clone();

        // The panel: a dark rounded sheet growing out of the bubble.
        let panel = {
            let k = reveal;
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
                        s.eq_drag = None;
                        s.frame_drag = None;
                        s.dial_drag = None;
                        if let Some(handle) = s.dragging.take() {
                            s.resume = std::mem::take(&mut s.was_playing);
                            s.release_drag(handle);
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
            // Drag the window by its top edge. Underneath everything, so
            // whatever sits up there (the file chips) is still pressable.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(w))
                    .h(px(40.0))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move()),
            )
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
                        } else if this.runnable() {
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
                    let top = header_top(by, base_radius, self.files.len()) - 42.0;
                    if let Some(tray) = self.tray(w, top.max(14.0), cx) {
                        root = root.child(div().opacity(shown * calm).child(tray));
                    }
                    root = root.children(self.droplets(t, bx, by, shown * calm, cx));
                    let frame = self.frame;
                    self.drops.borrow_mut().retain(|_, a| a.seen == frame);
                    root = root.children(self.sentence(bx, by, shown * calm, cx));
                }
                // In the theatre the controls fade while just watching.
                let chrome = lerp(1.0, self.chrome.value.clamp(0.0, 1.0), tk.min(1.0));
                if tk > 0.0 {
                    root = root.children(self.theatre_view(w, h, tk.min(1.0), cx));
                }
                root = root.children(self.timeline(t, w, h, shown * chrome, cx));
                if tk > 0.01 {
                    root = root.children(self.sound_desk(w, h, tk.min(1.0) * chrome, cx));
                    root = root.children(self.colour_dials(w, h, tk.min(1.0) * chrome, cx));
                    root = root.children(self.theatre_buttons(w, h, tk.min(1.0) * chrome, cx));
                }
            }
            if calm > 0.0 {
                root = root.child(self.task_list(t, w, h, shown * calm, cx));
            }
            if calm > 0.5 {
                root = root.children(self.corner_buttons(shown, cx));
            }
        }
        root = root.child(bubble);
        // Too loud: red arcs flash round the bubble's rim, and fade.
        if let Some(at) = self.over_at {
            let k = 1.0 - at.elapsed().as_secs_f32() / 0.7;
            if k > 0.0 {
                let seed = (at.duration_since(self.started).as_millis() % 997) as f32;
                let (cx0, cy0, r) = (bx, by_draw, radius * 1.12 + 2.0);
                root = root.child(
                    canvas(|_, _, _| {}, move |_, _, window, _| {
                        for i in 0..4 {
                            let start = (seed * 0.37 + i as f32 * 1.7).rem_euclid(std::f32::consts::TAU);
                            let span = 0.35 + 0.25 * ((seed + i as f32 * 3.1).sin() * 0.5 + 0.5);
                            for (width, alpha) in [(7.0, 0.18), (2.2, 0.95)] {
                                let mut arc = gpui::PathBuilder::stroke(px(width));
                                let steps = 12;
                                for j in 0..=steps {
                                    let a = start + span * j as f32 / steps as f32;
                                    let p = point(px(cx0 + r * a.cos()), px(cy0 + r * a.sin()));
                                    if j == 0 { arc.move_to(p) } else { arc.line_to(p) }
                                }
                                if let Ok(path) = arc.build() {
                                    window.paint_path(path, hsla(0.0, 0.95, 0.58, alpha * k));
                                }
                            }
                        }
                    })
                    .absolute()
                    .size_full(),
                );
            }
        }
        if !comparing && calm > 0.0 && !self.files.is_empty() {
            // Each action's glyph rides its little bubble.
            for (i, a) in marks.iter().enumerate() {
                let (mx, my, mr) = crate::bubble::mark(i, marks.len(), self.flow);
                let size = 2.0 * mr * radius;
                root = root.child(
                    div()
                        .absolute()
                        .left(px(bx + mx * radius - size / 2.0))
                        .top(px(by_draw + my * radius - size / 2.0))
                        .size(px(size))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px((size * 0.42).max(9.0)))
                        .text_color(white(0.92 * calm * shown))
                        .child(a.glyph()),
                );
            }
            // Each side file buds off the rim, lower left, as a satellite.
            let sats: Vec<(usize, f32, f32, f32, &'static str)> = recipe::EXTRAS
                .into_iter()
                .enumerate()
                .filter(|(i, _)| self.sat_k[*i] > 0.01)
                .map(|(i, e)| {
                    let k = ease_out(self.sat_k[i]);
                    let angle = (128.0 + 24.0 * i as f32).to_radians();
                    let dist = radius * (0.9 + 0.22 * k);
                    (i, bx + dist * angle.cos(), by_draw + dist * angle.sin(), 11.0 * k, e.label())
                })
                .collect();
            for &(_, sx, sy, _, label) in &sats {
                root = root.child(
                    div()
                        .absolute()
                        .left(px(sx - 60.0 - 14.0))
                        .top(px(sy - 8.0))
                        .w(px(60.0))
                        .flex()
                        .justify_end()
                        .text_size(px(11.0))
                        .text_color(white(0.6 * calm * shown))
                        .child(label),
                );
            }
            let hue = self.hue;
            let caches = self.sat_caches.clone();
            let flow = self.flow;
            let activity = self.activity;
            root = root.child(
                canvas(|_, _, _| {}, move |_, _, window, _| {
                    for &(i, sx, sy, r, _) in &sats {
                        let look = Look {
                            activity: activity * 0.6,
                            hue: hue + 0.08 * i as f32,
                            tint: 0.3,
                            glass: 0.2,
                            fill: 0.0,
                            opacity: 1.0,
                            flow: flow + i as f32 * 2.0,
                            t: t + i as f32,
                            marks: None,
                        };
                        paint::bubble(window, sx, sy, r, look, &caches[i]);
                    }
                })
                .absolute()
                .size_full(),
            );
        }
        root.child(bubble_hit.occlude().on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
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
                "escape" if self.sound_open => self.sound_open = false,
                "escape" if self.colour_open && self.colour_showing() => self.colour_open = false,
                "escape" | "enter" => self.leave_theatre(),
                "s" if self.single_timed().is_some_and(|m| m.kind == Kind::Video && m.has_audio) => {
                    self.sound_open = !self.sound_open
                }
                "g" if self.single_timed().is_some_and(|m| m.kind == Kind::Video) => self.toggle_colour(cx),
                "c" if self.changes_sound() => self.ab_original = !self.ab_original,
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
                } else if !self.recipe.is_empty() {
                    self.recipe = Recipe::default();
                    self.naming = None;
                } else if !self.files.is_empty() {
                    self.clear(cx);
                } else {
                    window.remove_window();
                }
            }
            "enter" => self.start(cx),
            "z" if self.compare.is_some() => self.toggle_compare_view(cx),
            // In the comparison, the sound both ways: Space plays the cut,
            // C switches.
            "space" if self.compare.is_some() && self.changes_sound() => self.toggle_play(window),
            "c" if self.compare.is_some() && self.changes_sound() => self.ab_original = !self.ab_original,
            "c" if self.comparable() && self.compare.is_none() => self.open_compare(cx),
            "backspace" | "delete" => self.clear(cx),
            "o" if ev.keystroke.modifiers.control => self.choose_files(ev.keystroke.modifiers.shift, cx),
            _ => {}
        }
        cx.notify();
    }

    fn on_pointer_move(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let held = ev.pressed_button == Some(MouseButton::Left);
        self.chrome_at = Instant::now();
        if let Some((i, from_y, from_v)) = self.dial_drag {
            if held {
                // Up turns it up: the whole range in about 220 px.
                let d = &recipe::DIALS[i];
                let v = from_v + (from_y - f32::from(ev.position.y)) * (d.max - d.min) / 220.0;
                // Rests on its middle when it passes near.
                let v = if (v - d.neutral).abs() < (d.max - d.min) * 0.015 { d.neutral } else { v };
                self.recipe.picture.grade.set(i, v);
                cx.notify();
            } else {
                self.dial_drag = None;
            }
        }
        if let Some(FrameDrag::Resize(r)) = self.frame_drag {
            if held {
                self.resize_frame(&r, (f32::from(ev.position.x), f32::from(ev.position.y)));
                self.frame_moved = true;
                cx.notify();
            } else {
                self.frame_drag = None;
            }
        }
        if let Some(FrameDrag::Move(from, at, (kx, ky), turn)) = self.frame_drag {
            if held {
                let d = ev.position - from;
                let (sx, sy) = (f32::from(d.x), f32::from(d.y));
                // On screen → in the picture before it's turned.
                let (dx, dy) = (turn[0][0] * sx + turn[0][1] * sy, turn[1][0] * sx + turn[1][1] * sy);
                if dx.abs() + dy.abs() > 3.0 {
                    self.frame_moved = true;
                }
                self.recipe.picture.frame_at = ((at.0 + dx * kx).clamp(0.0, 1.0), (at.1 + dy * ky).clamp(0.0, 1.0));
                cx.notify();
            } else {
                self.frame_drag = None;
            }
        }
        if let Some(i) = self.eq_drag {
            if held {
                self.drag_eq(i, f32::from(ev.position.x), f32::from(ev.position.y));
                cx.notify();
            } else {
                self.eq_drag = None;
            }
        }
        if self.dragging.is_some() {
            if held {
                self.drag_trim(f32::from(ev.position.x), cx);
            } else if let Some(handle) = self.dragging.take() {
                self.release_drag(handle);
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
        self.ensure_preview(self.recipe.key(), cx);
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
            .top(px(header_top(by, radius, self.files.len())))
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
    fn tray(&self, w: f32, top: f32, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if self.files.len() < 2 {
            return None;
        }
        // Just above the heading, between "clear" and ×: clear of the
        // droplets at any size. As many chips as fit; the chosen one always
        // among them.
        let room = w - 200.0;
        let shown = (((room - 60.0) / 196.0) as usize).max(2);
        let first = self.focus.saturating_sub(shown / 2).min(self.files.len().saturating_sub(shown));
        let accent = hsla(self.hue, 0.7, 0.68, 1.0);
        let mut row = div()
            .absolute()
            .top(px(top))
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

    /// Where the columns stand: (left column's centre x, right column's
    /// centre x, the headings' top). Fixed: they don't move with the file.
    fn column_geometry(bx: f32, by: f32) -> (f32, f32, f32) {
        let off = RADIUS + 70.0 + SLOT_W / 2.0;
        (bx - off, bx + off, by - RADIUS - 46.0)
    }

    /// How many droplets a column has room for above the filmstrip (with
    /// a row kept for "also" / "send to" and one for "more").
    fn column_room(&self) -> usize {
        let (w, h) = self.viewport;
        let (_, by) = bubble_centre(w, h);
        let (_, _, head_y) = Self::column_geometry(0.0, by);
        let rows = ((strip_top(w, h) - 16.0 - (head_y + 24.0)) / SLOT_STEP).floor() as usize;
        rows.saturating_sub(2).clamp(3, SHOWN)
    }

    /// Which of `all` (in slot order) a column shows, at most `cap`: those
    /// that are on, then the recently used, then the usual favourites;
    /// always in slot order. "more" (`open`) shows the others in their
    /// place, so a column never grows past its room. Also whether there's
    /// a "more" droplet.
    fn pick<T: Copy + PartialEq>(all: &[T], open: bool, cap: usize, rank: impl Fn(T) -> (bool, usize, usize)) -> (Vec<T>, bool) {
        if all.len() <= cap + 1 {
            return (all.to_vec(), false);
        }
        let mut order: Vec<usize> = (0..all.len()).collect();
        order.sort_by_key(|&i| {
            let (on, recent, usual) = rank(all[i]);
            (!on, recent, usual)
        });
        let first: Vec<usize> = order.iter().copied().take(cap).collect();
        let mut keep: Vec<usize> = if open {
            order.into_iter().filter(|i| !first.contains(i)).take(cap).collect()
        } else {
            first
        };
        keep.sort();
        (keep.into_iter().map(|i| all[i]).collect(), true)
    }

    /// The outputs this column offers, and which are showing.
    fn shown_outputs(&self) -> (Vec<Output>, bool, usize) {
        let all: Vec<Output> = recipe::OUTPUTS
            .into_iter()
            .map(|o| match o {
                Output::Sound(_) => Output::Sound(self.sound_format()),
                Output::Stems(_) => Output::Stems(self.split),
                o => o,
            })
            .filter(|&o| self.output_applies(o))
            .filter(|&o| {
                o == Output::Join
                    || self.recipe.output.map(Output::slot) == Some(o.slot())
                    || self.in_view().is_none_or(|m| o.fits(m))
            })
            .collect();
        // The usual favourites, when nothing's been used lately.
        const USUAL: [&str; 13] =
            ["join", "good", "whatsapp", "sound", "mp4", "email", "stems", "youtube", "discord", "instagram", "archive", "loop", "webp"];
        let chosen = self.recipe.output.map(Output::slot);
        let (shown, more) = Self::pick(&all, self.more[0], self.column_room(), |o| {
            let id = slot_id(o);
            (
                Some(o.slot()) == chosen,
                Recent::rank(&self.recent.outputs, id).unwrap_or(99),
                USUAL.iter().position(|u| *u == id).unwrap_or(99),
            )
        });
        (shown, more, all.len())
    }

    fn shown_actions(&self) -> (Vec<Action>, bool, usize) {
        let all: Vec<Action> =
            recipe::ACTIONS
                .into_iter()
                .filter(|a| self.media().any(|m| a.fits(m)) && self.offered(*a))
                .filter(|a| self.recipe.actions.contains(a) || self.in_view().is_none_or(|m| a.fits(m)))
                .collect();
        let (shown, more) = Self::pick(&all, self.more[1], self.column_room(), |a| {
            (
                self.recipe.actions.contains(&a),
                Recent::rank(&self.recent.actions, a.id()).unwrap_or(99),
                recipe::ACTIONS.iter().position(|x| *x == a).unwrap_or(99),
            )
        });
        (shown, more, all.len())
    }

    /// The bits of a droplet's look that are its own: a seed from its id
    /// (not its row), so each keeps its shape whatever else is shown.
    fn seed(id: &str, k: u32) -> f32 {
        let mut h: u32 = 2_166_136_261 ^ k.wrapping_mul(0x9e37_79b9);
        for b in id.bytes() {
            h = (h ^ b as u32).wrapping_mul(16_777_619);
        }
        (h % 10_000) as f32 / 10_000.0
    }

    /// A droplet's motion this frame: (where, how visible, how big). It is
    /// sent out to its slot (or back into the bubble) `order` beats after
    /// the panel opens (or folds), and springs from wherever it is; hover and
    /// selection grow it a little, with a soft overshoot.
    fn motion(&self, id: &str, order: usize, slot: (f32, f32), on: bool, hovered: bool) -> ((f32, f32), f32, f32) {
        let origin = self.drop_origin.get();
        let mut drops = self.drops.borrow_mut();
        let a = drops.entry(id.to_string()).or_insert_with(|| {
            // One that appears with the panel already open (another file,
            // "more") grows in where it stands; otherwise from the bubble.
            let settled = self.drops_open && self.reveal.value > 0.9;
            let from = if settled { slot } else { origin };
            DropAnim {
                pos: Spring2::px(from.0, from.1),
                alpha: Spring::new(0.0),
                scale: Spring::new(if settled { 0.92 } else { 0.6 }),
                out: false,
                seen: 0,
            }
        });
        a.seen = self.frame;
        // Out in order; back in, the last out goes first.
        let beat = if self.drops_open { order } else { 14usize.saturating_sub(order) };
        if a.out != self.drops_open && self.drops_changed.elapsed() >= STAGGER * beat as u32 {
            a.out = self.drops_open;
        }
        let dt = self.dt;
        if a.out {
            a.pos.set_target(slot.0, slot.1);
            a.alpha.set_target(1.0);
            a.scale.set_target(if hovered { 1.045 } else if on { 1.02 } else { 1.0 });
        } else {
            a.pos.set_target(origin.0, origin.1);
            a.alpha.set_target(0.0);
            a.scale.set_target(0.6);
        }
        a.pos.step(dt, if a.out { GENTLE } else { FOLD });
        a.alpha.step(dt, GENTLE);
        a.scale.step(dt, WOBBLY);
        if !(a.pos.settled() && a.alpha.settled() && a.scale.settled()) {
            self.drops_moving.set(true);
        }
        (a.pos.get(), a.alpha.value.clamp(0.0, 1.0), a.scale.value)
    }

    /// A droplet: one line, its own slightly uneven corners, drifting a
    /// little. `slot` is where it belongs; `motion` brings it there.
    #[allow(clippy::too_many_arguments)]
    fn droplet(
        &self,
        id: &str,
        order: usize,
        slot: (f32, f32),
        t: f32,
        on: bool,
        hovered: bool,
        faint: bool,
        alpha: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let ((x, y), shown, scale) = self.motion(id, order, slot, on, hovered);
        let alpha = alpha * shown;
        let accent = hsla(self.hue, 0.7, 0.7, 1.0);
        let corner = |k: u32| px(SLOT_H / 2.0 * scale * (0.58 + 0.42 * Self::seed(id, k)));
        // The idle drift (still, with reduced motion: `t` stands still).
        let dx = 2.0 * (t * (0.35 + 0.2 * Self::seed(id, 5)) + std::f32::consts::TAU * Self::seed(id, 6)).sin();
        let dy = 2.0 * (t * (0.27 + 0.2 * Self::seed(id, 7)) + std::f32::consts::TAU * Self::seed(id, 8)).sin();
        // Grown about its middle; the text simply rides along.
        let (w, h) = (SLOT_W * scale, SLOT_H * scale);
        div()
            .id(SharedString::from(format!("drop-{id}")))
            .absolute()
            .left(px(x + dx - (w - SLOT_W) / 2.0))
            .top(px(y + dy - (h - SLOT_H) / 2.0))
            .w(px(w))
            .h(px(h))
            .rounded_tl(corner(1))
            .rounded_tr(corner(2))
            .rounded_br(corner(3))
            .rounded_bl(corner(4))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .pl(px(16.0))
            .pr(px(12.0))
            .bg(if on {
                hsla(self.hue, 0.5, 0.5, 0.24)
            } else if hovered {
                white(0.08)
            } else if faint {
                white(0.012)
            } else {
                white(0.035)
            })
            .border_1()
            .border_color(if on {
                accent.opacity(0.85)
            } else if hovered {
                accent.opacity(0.45)
            } else {
                white(0.07)
            })
            .opacity(alpha)
            .occlude()
            // Anything that blocks what's beneath it must take dropped files too.
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
            .cursor_pointer()
    }

    fn hover_listener(&self, what: Hover, cx: &mut Context<Self>) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        cx.listener(move |this, over: &bool, _, cx| {
            if *over {
                if this.hovered != Some(what) {
                    this.hovered = Some(what);
                    this.hovered_at = Instant::now();
                }
            } else if this.hovered == Some(what) {
                this.hovered = None;
            }
            cx.notify();
        })
    }

    /// The figures on the right of a droplet: tabular, so sizes line up.
    fn figures(text: String, a: f32) -> gpui::Div {
        let mut font = gpui::font(FONT);
        font.features = gpui::FontFeatures(Arc::new(vec![("tnum".into(), 1)]));
        div().flex_none().font(font).text_size(px(12.0)).text_color(white(a)).child(text)
    }

    /// The two columns: *as* (outputs, then the side files "also") and
    /// *with* (actions, then the places to send to).
    fn droplets(&self, t: f32, bx: f32, by: f32, shown: f32, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let busy = !self.batch.read(cx).idle();
        let mut out = Vec::new();
        let (lx, rx, head_y) = Self::column_geometry(bx, by);
        let top = head_y + 24.0;
        let total = self.media().count();
        let accent = hsla(self.hue, 0.7, 0.7, 1.0);
        // Droplets flow out of (and back into) the bubble's middle.
        self.drop_origin.set((bx - SLOT_W / 2.0, by - SLOT_H / 2.0));
        self.drops_moving.set(false);
        let heading = |x: f32, y: f32, text: &'static str| {
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .text_size(px(12.0))
                .text_color(white(0.5 * shown))
                .child(text)
                .into_any_element()
        };

        // ------------------------------------------------ as (outputs)
        let (outputs, more_out, all_out) = self.shown_outputs();
        let left = lx - SLOT_W / 2.0;
        if !outputs.is_empty() {
            out.push(heading(left + 16.0, head_y, "as"));
        }
        let mut row = 0;
        for o in &outputs {
            let o = *o;
            let slot = (left, top + row as f32 * SLOT_STEP);
            let order = row;
            row += 1;
            let what = Hover::Output(o);
            let hovered = self.hovered == Some(what);
            let on = self.recipe.output.map(Output::slot) == Some(o.slot());
            let candidate = self.with_output(o);
            let pointless = self.recipe.actions.is_empty() && self.trim.is_whole() && self.media().all(|m| o.already(m).is_some());
            let dim = if busy && !hovered && !on { 0.75 } else { 1.0 } * if pointless { 0.45 } else { 1.0 };
            let count = self.fitting(o);
            let mut right = div().flex().items_center().gap_2();
            let chip = match o {
                Output::Sound(f) => Some(("sound-format", f.label())),
                Output::Stems(sp) => Some(("stems-split", sp.label())),
                _ => None,
            };
            if let Some((chip_id, chip_label)) = chip {
                right = right.child(
                    div()
                        .id(chip_id)
                        .px(px(6.0))
                        .h(px(18.0))
                        .rounded(px(9.0))
                        .flex()
                        .items_center()
                        .text_size(px(10.5))
                        .text_color(if on { white(0.95) } else { white(0.6) })
                        .bg(if on { accent.opacity(0.28) } else { white(0.06) })
                        .hover(|s| s.bg(white(0.16)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if matches!(o, Output::Stems(_)) {
                                this.cycle_split(true, cx);
                            } else {
                                this.cycle_sound(true, cx);
                            }
                        }))
                        .child(chip_label),
                );
            }
            let figure = match self.guess(&candidate) {
                Guess::Bytes(b) => format!("≈ {}", media::human_size(b)),
                Guess::Weighing => "weighing…".into(),
                Guess::Unknown => String::new(),
            };
            let figure = if count < total && o != Output::Join && !figure.is_empty() {
                format!("{figure} · {count}/{total}")
            } else if count < total && o != Output::Join {
                format!("{count}/{total}")
            } else {
                figure
            };
            right = right.child(Self::figures(figure, if on { 0.8 } else { 0.45 }));
            let mut d = self
                .droplet(o.id(), order, slot, t, on, hovered, false, dim * shown, cx)
                .on_hover(self.hover_listener(what, cx))
                .on_click(cx.listener(move |this, _, _, cx| this.select(o, cx)))
                .child(div().truncate().text_size(px(13.5)).text_color(white(0.92)).child(o.label()))
                .child(right);
            if matches!(o, Output::Sound(_) | Output::Stems(_)) {
                // The wheel steps the format (or the split).
                d = d.on_scroll_wheel(cx.listener(move |this, ev: &gpui::ScrollWheelEvent, _, cx| {
                    let dy = f32::from(ev.delta.pixel_delta(px(20.0)).y);
                    if dy.abs() > 0.5 && this.wheel_at.elapsed().as_millis() > 180 {
                        this.wheel_at = Instant::now();
                        if matches!(o, Output::Stems(_)) {
                            this.cycle_split(dy < 0.0, cx);
                        } else {
                            this.cycle_sound(dy < 0.0, cx);
                        }
                    }
                }));
            }
            out.push(d.into_any_element());
        }
        if more_out {
            let slot = (left, top + row as f32 * SLOT_STEP);
            let order = row;
            row += 1;
            let open = self.more[0];
            let hidden = all_out - outputs.len();
            out.push(self.more_droplet(0, open, hidden, order, slot, t, shown, cx));
        }
        // also: side files, quieter, as chips.
        let extras: Vec<Extra> = recipe::EXTRAS
            .into_iter()
            .filter(|e| self.media().any(|m| e.fits(m)))
            .filter(|e| self.recipe.extras.contains(e) || self.in_view().is_none_or(|m| e.fits(m)))
            .collect();
        if !extras.is_empty() && !outputs.is_empty() {
            let y = top + row as f32 * SLOT_STEP + 4.0;
            let mut chips = div()
                .absolute()
                .left(px(left + 16.0))
                .top(px(y))
                .flex()
                .items_center()
                .gap_2()
                .opacity(shown)
                .child(div().w(px(36.0)).text_size(px(12.0)).text_color(white(0.5)).child("also"));
            for e in extras {
                let on = self.recipe.extras.contains(&e);
                let conflict = e.conflict(self.recipe.output).is_some();
                let what = Hover::Extra(e);
                let hovered = self.hovered == Some(what);
                chips = chips.child(
                    div()
                        .id(SharedString::from(format!("extra-{}", e.id())))
                        .h(px(24.0))
                        .px(px(10.0))
                        .rounded(px(12.0))
                        .flex()
                        .items_center()
                        .text_size(px(12.0))
                        .text_color(if on { white(0.95) } else { white(0.6) })
                        .bg(if on { accent.opacity(0.24) } else if hovered { white(0.08) } else { white(0.03) })
                        .border_1()
                        .border_color(if on { accent.opacity(0.8) } else { white(0.08) })
                        .opacity(if conflict { 0.4 } else { 1.0 })
                        .occlude()
                        .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
                        .cursor_pointer()
                        .on_hover(self.hover_listener(what, cx))
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_extra(e, cx)))
                        .child(e.label()),
                );
            }
            out.push(chips.into_any_element());
        }

        // ------------------------------------------------ with (actions)
        let (actions, more_act, all_act) = self.shown_actions();
        let left = rx - SLOT_W / 2.0;
        if !actions.is_empty() {
            out.push(heading(left + 16.0, head_y, "with"));
        }
        let mut row = 0;
        for a in &actions {
            let a = *a;
            let slot = (left, top + row as f32 * SLOT_STEP);
            let order = row + 1;
            row += 1;
            let what = Hover::Action(a);
            let hovered = self.hovered == Some(what);
            let on = self.recipe.actions.contains(&a);
            let conflict = a.conflict(self.recipe.output).is_some();
            let dim = if busy && !hovered && !on { 0.75 } else { 1.0 } * if conflict { 0.4 } else { 1.0 };
            // The on state: a little switch.
            let switch = div()
                .flex_none()
                .relative()
                .w(px(26.0))
                .h(px(14.0))
                .rounded(px(7.0))
                .bg(if on { accent.opacity(0.55) } else { white(0.08) })
                .child(
                    div()
                        .absolute()
                        .top(px(2.0))
                        .left(px(if on { 14.0 } else { 2.0 }))
                        .size(px(10.0))
                        .rounded_full()
                        .bg(if on { white(0.95) } else { white(0.35) }),
                );
            // Its one inline choice, as a chip: click or scroll to step it.
            let choice: Option<&'static str> = match a {
                Action::Turn => Some(self.recipe.picture.turn.label()),
                Action::Speed => Some(self.recipe.picture.speed.label()),
                Action::Reframe => self.media().find(|m| m.kind == Kind::Video).map(|m| self.recipe.aspect(m).label()),
                _ => None,
            };
            let chip = choice.map(|label| {
                div()
                    .id(SharedString::from(format!("choice-{}", a.id())))
                    .px(px(6.0))
                    .h(px(18.0))
                    .rounded(px(9.0))
                    .flex()
                    .items_center()
                    .text_size(px(10.5))
                    .text_color(if on { white(0.95) } else { white(0.55) })
                    .bg(if on { accent.opacity(0.28) } else { white(0.06) })
                    .hover(|s| s.bg(white(0.16)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.cycle_choice(a, true, cx);
                    }))
                    .child(label)
            });
            let mut d = self
                .droplet(a.id(), order, slot, t, on && !conflict, hovered, false, dim * shown, cx)
                .on_hover(self.hover_listener(what, cx))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_action(a, cx)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(18.0)).text_size(px(11.0)).text_color(white(0.45)).child(a.glyph()))
                        .child(div().truncate().text_size(px(13.5)).text_color(white(0.92)).child(a.label())),
                )
                .child(div().flex().items_center().gap_2().children(chip).child(switch));
            if a.has_choice() {
                d = d.on_scroll_wheel(cx.listener(move |this, ev: &gpui::ScrollWheelEvent, _, cx| {
                    let dy = f32::from(ev.delta.pixel_delta(px(20.0)).y);
                    if dy.abs() > 0.5 && this.wheel_at.elapsed().as_millis() > 180 {
                        this.wheel_at = Instant::now();
                        this.cycle_choice(a, dy < 0.0, cx);
                    }
                }));
            }
            out.push(d.into_any_element());
        }
        if more_act {
            let slot = (left, top + row as f32 * SLOT_STEP);
            let order = row + 1;
            row += 1;
            out.push(self.more_droplet(1, self.more[1], all_act - actions.len(), order, slot, t, shown, cx));
        }
        // then send to: the places, as chips.
        if !self.files.is_empty() {
            let y = if actions.is_empty() { top } else { top + row as f32 * SLOT_STEP + 4.0 };
            let mut chips = div()
                .absolute()
                .left(px(left + 16.0))
                .top(px(y))
                .w(px(SLOT_W + 60.0))
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .opacity(shown)
                .child(div().text_size(px(12.0)).text_color(white(0.5)).child("send to"));
            let chip = |id: SharedString, hovered: bool| {
                div()
                    .id(id)
                    .h(px(24.0))
                    .px(px(10.0))
                    .rounded(px(12.0))
                    .flex()
                    .items_center()
                    .text_size(px(12.0))
                    .text_color(white(0.7))
                    .bg(if hovered { white(0.08) } else { white(0.03) })
                    .border_1()
                    .border_color(if hovered { accent.opacity(0.45) } else { white(0.08) })
                    .occlude()
                    .cursor_pointer()
            };
            for (di, d) in self.dests.iter().enumerate() {
                let what = Hover::Place(di);
                chips = chips.child(
                    chip(SharedString::from(format!("place-{di}")), self.hovered == Some(what))
                        .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
                        .on_hover(self.hover_listener(what, cx))
                        .on_click(cx.listener(move |this, _, _, cx| this.send_to(di, cx)))
                        // Right-click: its settings.
                        .on_mouse_down(MouseButton::Right, cx.listener(move |this, _, _, cx| this.open_edit(Some(di), cx)))
                        .child(div().max_w(px(120.0)).truncate().child(d.name.clone())),
                );
            }
            let what = Hover::AddPlace;
            chips = chips.child(
                chip("place-add".into(), self.hovered == Some(what))
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
                    .on_hover(self.hover_listener(what, cx))
                    .on_click(cx.listener(|this, _, _, cx| this.open_edit(None, cx)))
                    .text_color(white(0.45))
                    .child("+"),
            );
            out.push(chips.into_any_element());
        }
        out
    }

    /// "more": the rest of a column, opened in place (and closed again).
    #[allow(clippy::too_many_arguments)]
    fn more_droplet(
        &self,
        column: usize,
        open: bool,
        hidden: usize,
        order: usize,
        slot: (f32, f32),
        t: f32,
        alpha: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let what = Hover::More(column);
        let hovered = self.hovered == Some(what);
        let id = if column == 0 { "more-as" } else { "more-with" };
        self.droplet(id, order, slot, t, false, hovered, true, alpha, cx)
            .on_hover(self.hover_listener(what, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.more[column] = !this.more[column];
                cx.notify();
            }))
            .child(div().text_size(px(13.0)).text_color(white(0.55)).child(if open { "back" } else { "more" }))
            .child(Self::figures(format!("+{hidden}"), 0.4))
            .into_any_element()
    }

    // ---------------------------------------------------------------- send

    /// What a send makes first: the chosen recipe, if it makes something
    /// of anything here.
    fn send_as(&self) -> Option<Recipe> {
        let r = &self.recipe;
        let makes = r.output.is_some_and(|o| o != Output::Join) || !r.actions.is_empty();
        (makes && self.media().any(|m| r.fits(m))).then(|| r.clone())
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
        let jobs: Vec<(PathBuf, Job)> = self
            .media()
            .filter(|m| first.as_ref().is_none_or(|r| r.fits(m)))
            .map(|m| {
                let made = first.as_ref().map(|r| r.clone().with_trim(self.trim_for(m)));
                // Made just like this already, and still there: send that.
                if let Some(done) = made.as_ref().and_then(|r| self.already_made(&m.path, r, cx)) {
                    let sending = Sending { dest: d.clone(), details: details.clone(), first: None };
                    return (done, Job::Send(sending));
                }
                let sending = Sending { dest: d.clone(), details: details.clone(), first: made };
                (m.path.clone(), Job::Send(sending))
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

    /// The newest result made from `input` by exactly `recipe` (cut and
    /// all) that's still on disk: the job list's, so this session's.
    fn already_made(&self, input: &std::path::Path, recipe: &Recipe, cx: &App) -> Option<PathBuf> {
        self.batch.read(cx).tasks.iter().rev().find_map(|t| {
            let State::Done(out) = &t.state else { return None };
            let made_by = match &t.action {
                Job::Make(r) => Some(r),
                Job::Send(s) => s.first.as_ref(),
                Job::Join(_) => None,
            }?;
            (t.input == input && made_by == recipe && out.exists()).then(|| out.clone())
        })
    }

    /// For the place hint: whether every file's result is made already.
    fn all_made(&self, r: &Recipe, cx: &App) -> bool {
        let mut fits = self.media().filter(|m| r.fits(m)).peekable();
        fits.peek().is_some()
            && fits.all(|m| self.already_made(&m.path, &r.clone().with_trim(self.trim_for(m)), cx).is_some())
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
                    (1, r) => {
                        let f = self.media().next().map(|m| m.name()).unwrap_or_default();
                        r.map_or(f.clone(), |r| format!("{f} · {}", r.label()))
                    }
                    (n, r) => r.map_or(format!("{n} files"), |r| format!("{n} files · {}", r.label())),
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
                // Anything that blocks what's beneath it must take dropped files too.
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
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

    /// What the pointer's over, said in words: (text, is it a warning).
    fn hover_hint(&self, cx: &App) -> Option<(String, bool)> {
        let fetch = || crate::speech::model_dir().is_none();
        Some(match self.hovered? {
            Hover::Output(o) => {
                let pointless = self.recipe.actions.is_empty()
                    && self.trim.is_whole()
                    && self.media().all(|m| o.already(m).is_some());
                match self.media().find_map(|m| o.already(m)).filter(|_| pointless) {
                    Some(why) => (why.into(), true),
                    None if o == Output::Join => (format!("all {}, {}", self.fitting(o), o.hint()), false),
                    None if matches!(o, Output::Stems(_)) && !crate::stems::ready() => {
                        (format!("{} · the first time sets up Demucs ({})", o.hint(), crate::stems::setup_size()), false)
                    }
                    None => (o.hint().into(), false),
                }
            }
            Hover::Action(a) => match a.conflict(self.recipe.output) {
                Some(why) => (format!("{}: {why}", a.label()), true),
                None if a.listens() && fetch() => {
                    (format!("{} · the first time fetches {}", a.hint(), crate::speech::MODEL_SIZE), false)
                }
                None if a == Action::Reframe && self.recipe.output == Some(Output::Instagram) => {
                    (format!("Instagram suggests 4:5 or 9:16 · {}", a.hint()), false)
                }
                None => (a.hint().into(), false),
            },
            Hover::Extra(e) => match e.conflict(self.recipe.output) {
                Some(why) => (format!("{}: {why}", e.label()), true),
                None if e.listens() && fetch() => {
                    (format!("{} · the first time fetches {}", e.hint(), crate::speech::MODEL_SIZE), false)
                }
                None => (e.hint().into(), false),
            },
            Hover::Place(di) => {
                let name = self.dests.get(di).map(|d| d.name.clone()).unwrap_or_default();
                let what = match self.send_as() {
                    Some(r) if self.all_made(&r, cx) => format!("the {} already made", r.label()),
                    Some(r) => format!("made {} first", r.label()),
                    None if self.media().count() > 1 => "the originals".into(),
                    None => "the original".into(),
                };
                (format!("to {name}: {what} · right-click for its settings"), false)
            }
            Hover::AddPlace => ("a new place to send things".into(), false),
            Hover::More(_) => ("the rest of the choices".into(), false),
        })
    }

    /// Under the bubble: the recipe as a sentence ("As WhatsApp, with pauses
    /// cut → ≈ 1.4 MB · + .srt"), each phrase clickable to take it out; the
    /// hint for what's hovered; Start and Compare; the result's name.
    fn sentence(&self, bx: f32, by: f32, shown: f32, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if self.files.is_empty() {
            return None;
        }
        let accent = hsla(self.hue, 0.65, 0.62, 1.0);
        let warn = hsla(0.09, 0.85, 0.66, 1.0);
        let r = &self.recipe;
        // A phrase: plain words, or one that's taken out when clicked.
        let word = |t: String, a: f32| div().text_color(white(a)).child(t);
        let phrase = |id: String, t: String, color: Hsla| {
            div()
                .id(SharedString::from(id))
                .text_color(color)
                .cursor_pointer()
                .hover(|s| s.line_through().text_color(white(0.6)))
                .child(t)
        };
        let mut line = div().flex().flex_wrap().justify_center().items_baseline().gap_x(px(5.0)).text_size(px(14.5));
        if r.is_empty() {
            line = line.child(word("choose what it becomes, and what to do to it".into(), 0.35));
        } else {
            let output = r.output.or_else(|| self.media().find_map(|m| r.output_for(m)));
            match output {
                Some(o) => {
                    line = line.child(phrase("ph-out".into(), o.phrase(), white(0.92)).on_click(cx.listener(|this, _, _, cx| {
                        this.recipe.output = None;
                        cx.notify();
                    })));
                }
                None => line = line.child(word("Just".into(), 0.6)),
            }
            let (doing, not): (Vec<Action>, Vec<Action>) = r
                .actions
                .iter()
                .partition(|a| a.conflict(r.output).is_none() && self.media().any(|m| a.fits(m)));
            // A comma sits against the word before it.
            let comma = || div().ml(px(-5.0)).text_color(white(0.5)).child(",");
            for (i, a) in doing.iter().enumerate() {
                let a = *a;
                if i > 0 || output.is_some() {
                    line = line.child(comma());
                }
                line = line.child(
                    phrase(format!("ph-{}", a.id()), self.recipe.phrase(a), white(0.92))
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_action(a, cx))),
                );
            }
            // What Level voices brings along, said too.
            for a in self.implied() {
                line = line.child(comma()).child(word(a.phrase().into(), 0.6));
            }
            // Asked for, but not with this output: said, in amber, never
            // dropped quietly.
            for a in not {
                let why = a.conflict(r.output).unwrap_or("not for these files");
                line = line.child(
                    phrase(format!("ph-no-{}", a.id()), format!("(no {}: {why})", a.label().to_lowercase()), warn)
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_action(a, cx))),
                );
            }
            if output.is_some() {
                let figure = match self.guess(r) {
                    Guess::Bytes(b) => Some(format!("→ ≈ {}", media::human_size(b))),
                    Guess::Weighing => Some("→ weighing…".into()),
                    Guess::Unknown => None,
                };
                if let Some(f) = figure {
                    let mut font = gpui::font(FONT);
                    font.features = gpui::FontFeatures(Arc::new(vec![("tnum".into(), 1)]));
                    line = line.child(div().font(font).text_color(accent).child(f));
                }
            }
            for (i, e) in r.extras.iter().enumerate() {
                let e = *e;
                let bad = e.conflict(r.output).is_some();
                let lead = if i == 0 && output.is_some() { "· +" } else if i == 0 { "" } else { "+" };
                if !lead.is_empty() {
                    line = line.child(word(lead.into(), 0.5));
                }
                line = line.child(
                    phrase(format!("ph-{}", e.id()), e.label().into(), if bad { warn } else { white(0.85) })
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_extra(e, cx))),
                );
            }
            let total = self.media().count();
            let fit = self.media().filter(|m| r.fits(m)).count();
            if r.output != Some(Output::Join) && fit < total {
                line = line.child(word(format!("· {fit} of {total} files"), 0.45));
            }
        }
        let hint = match self.hover_hint(cx) {
            Some((text, bad)) => div().text_color(if bad { warn } else { white(0.5) }).child(text),
            None => div(),
        };
        let pill = |id: &'static str, text: String, strong: bool| {
            div()
                .id(id)
                .h(px(32.0))
                .px_5()
                .rounded(px(16.0))
                .flex()
                .items_center()
                .text_size(px(13.0))
                .text_color(if strong { white(0.95) } else { white(0.7) })
                .bg(if strong { accent.opacity(0.32) } else { white(0.04) })
                .border_1()
                .border_color(if strong { accent.opacity(0.8) } else { white(0.1) })
                .hover(|s| s.bg(white(0.1)))
                .cursor_pointer()
                .child(text)
        };
        let mut pills = div().h(px(32.0)).flex().justify_center().gap_3();
        if self.runnable() {
            pills = pills.child(pill("start", "Start".into(), true).on_click(cx.listener(|this, _, _, cx| this.start(cx))));
            if self.comparable() {
                pills = pills.child(
                    pill("compare", "Compare quality".into(), false)
                        .on_click(cx.listener(|this, _, _, cx| this.open_compare(cx))),
                );
            }
        }
        let name = self.name_line(accent, cx);
        // Between the columns, and growing up from just above the filmstrip,
        // so however long it gets it never lands on the strip.
        let gap = 2.0 * (RADIUS + 70.0) - 28.0;
        let (w, h) = self.viewport;
        let _ = by;
        Some(
            div()
                .absolute()
                .left(px(bx - gap / 2.0))
                .bottom(px(h - (strip_top(w, h) - 14.0)))
                .w(px(gap))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .opacity(shown)
                .child(line)
                .child(div().h(px(16.0)).max_w(px(gap)).truncate().text_size(px(12.0)).child(hint))
                .child(pills)
                .children(name)
                .into_any_element(),
        )
    }

    /// "saves as …": click to name the result yourself.
    fn name_line(&self, accent: Hsla, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (_, _, out) = self.naming_target()?;
        let ext = out.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let small = |t: String, a: f32| div().text_size(px(11.5)).text_color(white(a)).child(t);
        let line = div().id("name").flex().items_center().gap_1().occlude();
        Some(match &self.naming {
            None => {
                let stem = out.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                line.cursor_text()
                    .child(small("saves as".into(), 0.3))
                    .child(
                        div()
                            .max_w(px(300.0))
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(white(0.5))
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
        let tk = self.theatre_k.value.max(0.0);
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
        // Where the pointer finds the handles: where they really are.
        let a = (start / duration) as f32 * width;
        let b = (end / duration) as f32 * width;
        // Where they're drawn: the same, but carried on a moment after a
        // drag is let go.
        let at = |s: &Spring| (s.value as f64 / duration).clamp(0.0, 1.0) as f32 * width;
        let (da, db, head) = (at(&self.drawn[0]), at(&self.drawn[1]), at(&self.drawn[2]));
        let accent = hsla(self.hue, 0.75, 0.68, 1.0);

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
                    .child(veil(0.0, da))
                    .child(veil(db, width - db)),
            );
        }
        if let Some(env) = self.envelope.clone()
            && wave_h > 1.0
        {
            let playing = self.player.is_some();
            let playhead = (tk > 0.01).then_some(self.drawn[2].value as f64);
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
        // Along the top of the waveform: where the recording itself clips
        // (dim red), and where what was heard went over (bright).
        let wave_top = strip_h + gap;
        let clip_marks = (wave_h > 1.0).then(|| {
            let clips = self.clips.as_ref().map(|(_, c)| c.clone()).unwrap_or_default();
            let overs = self.overs.clone();
            // Caught (something brings them under full scale): dim green.
            let mark = if self.peaks_caught() { hsla(0.38, 0.6, 0.55, 0.45) } else { hsla(0.0, 0.8, 0.5, 0.75) };
            canvas(|_, _, _| {}, move |bounds, _, window, _| {
                let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                let mut last = f32::NEG_INFINITY;
                for &t in clips.iter() {
                    let x = x0 + (t / duration) as f32 * width;
                    if x - last >= 2.0 {
                        window.paint_quad(gpui::fill(Bounds::new(point(px(x), px(y0)), size(px(1.5), px(6.0))), mark));
                        last = x;
                    }
                }
                for &t in &overs {
                    let x = x0 + (t / duration) as f32 * width;
                    window.paint_quad(gpui::fill(Bounds::new(point(px(x - 2.0), px(y0 - 2.0)), size(px(5.0), px(12.0))), hsla(0.0, 0.95, 0.55, 0.25)));
                    window.paint_quad(gpui::fill(Bounds::new(point(px(x - 0.75), px(y0)), size(px(2.0), px(9.0))), hsla(0.0, 1.0, 0.62, 1.0)));
                }
            })
            .absolute()
            .left_0()
            .top(px(wave_top))
            .w(px(width))
            .h(px(12.0))
        });
        let body = body
            .children(clip_marks)
            // The kept part's outline.
            .child(
                div()
                    .absolute()
                    .top(px(-1.0))
                    .left(px(da))
                    .w(px((db - da).max(0.0)))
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
            .child(handle(da))
            .child(handle(db))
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
                    this.was_playing = this.player.is_some() && this.dragging == Some(Handle::Playhead);
                    this.pause();
                    this.enter_theatre();
                    this.drag_trim(f32::from(ev.position.x), cx);
                }),
            );

        let kept = end - start;
        let words = if tk > 0.5 {
            let keys = if video { " · G colour · S sound" } else { "" };
            format!(
                "cut {} – {} · {}      Space play · I / O set the cut · ← → a second{keys} · Esc done",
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
        // In the theatre, the meter: left and right, beside the timeline,
        // on a −48..0 dB scale. Teal, amber from −9 dB, red from −1.5 (too
        // loud); a held peak line above each; ticks at −24, −12, −6.
        let meter = (tk > 0.3 && m.has_audio).then(|| {
            let (vu, hold) = (self.vu, [self.vu_hold[0].0, self.vu_hold[1].0]);
            let over = self.over_at.is_some_and(|a| a.elapsed() < Duration::from_millis(700));
            let mh = total_h.max(40.0);
            canvas(|_, _, _| {}, move |bounds, _, window, _| {
                let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                let y_of = |v: f32| y0 + mh * (1.0 - v);
                let db = |d: f32| (d + 48.0) / 48.0;
                let quad = |window: &mut Window, x: f32, y: f32, w: f32, h: f32, c: Hsla| {
                    if h > 0.0 {
                        window.paint_quad(gpui::fill(Bounds::new(point(px(x), px(y)), size(px(w), px(h))), c).corner_radii(px(1.0)));
                    }
                };
                for c in 0..2 {
                    let x = x0 + c as f32 * 7.0;
                    quad(window, x, y0, 5.0, mh, white(0.05));
                    // The bar, in its zones.
                    for (from, to, colour) in [
                        (0.0, db(-9.0), hsla(0.47, 0.75, 0.55, 0.95)),
                        (db(-9.0), db(-1.5), hsla(0.12, 0.9, 0.58, 0.95)),
                        (db(-1.5), 1.0, hsla(0.0, 0.95, 0.58, 1.0)),
                    ] {
                        let top = vu[c].min(to);
                        if top > from {
                            quad(window, x, y_of(top), 5.0, y_of(from) - y_of(top), colour);
                        }
                    }
                    if hold[c] > 0.01 {
                        let colour = if hold[c] >= db(-1.5) { hsla(0.0, 1.0, 0.65, 1.0) } else { white(0.85) };
                        quad(window, x, y_of(hold[c]) - 1.0, 5.0, 1.5, colour);
                    }
                }
                for d in [-24.0, -12.0, -6.0] {
                    quad(window, x0 - 3.0, y_of(db(d)), 2.0, 1.0, white(0.3));
                }
                // The ceiling, and a lamp over it that lights when it's hit.
                quad(window, x0 - 3.0, y_of(db(-1.5)), 17.0, 1.0, hsla(0.0, 0.9, 0.6, 0.6));
                quad(window, x0, y0 - 9.0, 12.0, 4.0, if over { hsla(0.0, 1.0, 0.6, 1.0) } else { white(0.08) });
            })
            .absolute()
            .left(px(x0 + width + 16.0))
            .top(px(y))
            .w(px(14.0))
            .h(px(mh))
            .opacity(tk.min(1.0))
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
                .children(meter)
                .children(if tk > 0.5 { self.ab_pill(x0, y - 34.0, cx) } else { None })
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
            let (rx, ry, rw, rh) = self.video_area(w, h);
            let (mw, mh) = self.shown_dims(m);
            let (fw, fh) = player::fit(mw, mh, rw * 4.0, rh * 4.0);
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
            if let Some(frame) = self.frame_overlay(m, (gx, gy, gw, gh), clip, tk, cx) {
                layer = layer.child(frame);
            }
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
        let chrome = self.chrome.value.clamp(0.0, 1.0);
        Some(layer.child(div().opacity(chrome).child(halo_text(readout, w - 250.0, 22.0, 220.0, cx))).into_any_element())
    }

    /// Reframe's frame over the video in the theatre: what's kept, bright;
    /// the rest veiled; drag it to move it. (In the picture as it plays,
    /// before turning.)
    fn frame_overlay(
        &self,
        m: &Media,
        (gx, gy, gw, gh): (f32, f32, f32, f32),
        clip: Bounds<Pixels>,
        tk: f32,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if !self.recipe.active(m).contains(&Action::Reframe) || tk < 0.05 || m.width == 0 {
            return None;
        }
        let (x, y, w, h) = self.recipe.frame(m);
        // The frame is cut before the turn; the theatre shows it turned:
        // where the frame lands, and how a drag on screen moves it in the
        // picture.
        use recipe::Turn;
        let (sw, sh) = (m.width, m.height);
        let turn = self.style().turn;
        let ((dx, dy, dw, dh), turn_m) = match turn {
            None => ((x, y, w, h), [[1.0, 0.0], [0.0, 1.0]]),
            Some(Turn::Right) => ((sh - y - h, x, h, w), [[0.0, 1.0], [-1.0, 0.0]]),
            Some(Turn::Left) => ((y, sw - x - w, h, w), [[0.0, -1.0], [1.0, 0.0]]),
            Some(Turn::Half) => ((sw - x - w, sh - y - h, w, h), [[-1.0, 0.0], [0.0, -1.0]]),
            Some(Turn::Mirror) => ((sw - x - w, y, w, h), [[-1.0, 0.0], [0.0, 1.0]]),
        };
        let shown_w = self.shown_dims(m).0;
        let k = gw / shown_w as f32;
        let (bx, by, bw, bh) = (gx + dx as f32 * k, gy + dy as f32 * k, dw as f32 * k, dh as f32 * k);
        let accent = hsla(self.hue, 0.75, 0.7, 1.0);
        let dragging = self.frame_drag.is_some();
        // The frame's own lines fade with the controls; the veils stay (they
        // show what's kept).
        let chrome = self.chrome.value.clamp(0.0, 1.0);
        let veil = hsla(0.0, 0.0, 0.02, if dragging { 0.5 } else { 0.66 });
        let label = format!("{}  ·  drag to move, corners to resize", self.recipe.aspect(m).label());
        // The frame at full size, on screen (for resizing from a corner).
        let full = {
            let mut r = self.recipe.clone();
            r.picture.frame_size = 1.0;
            let (_, _, w1, h1) = r.frame(m);
            let sideways = turn.is_some_and(Turn::sideways);
            let (dw1, dh1) = if sideways { (h1, w1) } else { (w1, h1) };
            (dw1 as f32 * k, dh1 as f32 * k)
        };
        let painted = canvas(|_, _, _| {}, move |_, _, window, _| {
            window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
                let quad = |window: &mut Window, x: f32, y: f32, w: f32, h: f32, c: Hsla| {
                    if w > 0.0 && h > 0.0 {
                        window.paint_quad(gpui::fill(Bounds::new(point(px(x), px(y)), size(px(w), px(h))), c));
                    }
                };
                // The veils round the frame.
                quad(window, gx, gy, gw, by - gy, veil);
                quad(window, gx, by + bh, gw, gy + gh - by - bh, veil);
                quad(window, gx, by, bx - gx, bh, veil);
                quad(window, bx + bw, by, gx + gw - bx - bw, bh, veil);
                if chrome < 0.01 {
                    return;
                }
                let accent = accent.opacity(chrome);
                let white = |a: f32| white(a * chrome);
                // A soft glow, then the edge.
                for (grow, alpha) in [(6.0, 0.08), (3.0, 0.16)] {
                    window.paint_quad(
                        gpui::outline(
                            Bounds::new(point(px(bx - grow), px(by - grow)), size(px(bw + 2.0 * grow), px(bh + 2.0 * grow))),
                            accent.opacity(alpha),
                            gpui::BorderStyle::Solid,
                        )
                        .border_widths(px(3.0)),
                    );
                }
                window.paint_quad(
                    gpui::outline(Bounds::new(point(px(bx), px(by)), size(px(bw), px(bh))), accent.opacity(0.9), gpui::BorderStyle::Solid)
                        .border_widths(px(1.5)),
                );
                // Thirds, faintly, while it moves.
                if dragging {
                    for i in 1..3 {
                        let f = i as f32 / 3.0;
                        quad(window, bx + bw * f, by, 1.0, bh, white(0.25));
                        quad(window, bx, by + bh * f, bw, 1.0, white(0.25));
                    }
                }
                // Corner handles: bright brackets, and a glowing bead to grab.
                let l = 20.0f32.min(bw / 4.0).min(bh / 4.0);
                for (cx0, cy0, sx, sy) in [(bx, by, 1.0, 1.0), (bx + bw, by, -1.0, 1.0), (bx, by + bh, 1.0, -1.0), (bx + bw, by + bh, -1.0, -1.0)] {
                    let (hx, vy) = (if sx > 0.0 { cx0 } else { cx0 - l }, if sy > 0.0 { cy0 } else { cy0 - l });
                    quad(window, hx, if sy > 0.0 { cy0 } else { cy0 - 3.0 }, l, 3.0, white(0.95));
                    quad(window, if sx > 0.0 { cx0 } else { cx0 - 3.0 }, vy, 3.0, l, white(0.95));
                    for (r, a) in [(9.0, 0.12), (6.0, 0.3), (3.5, 1.0)] {
                        window.paint_quad(
                            gpui::fill(Bounds::new(point(px(cx0 - r), px(cy0 - r)), size(px(2.0 * r), px(2.0 * r))), if a < 1.0 { accent.opacity(a * chrome) } else { white(1.0) })
                                .corner_radii(px(r)),
                        );
                    }
                }
            });
        })
        .absolute()
        .size_full();
        // Room to move, in the picture: 1 px of pointer → this much of it.
        let room = |free: u32| if free > 0 { 1.0 / (free as f32 * k) } else { 0.0 };
        let per = (room(m.width - w), room(m.height - h));
        let handle = div()
            .id("reframe")
            .absolute()
            .left(px(bx))
            .top(px(by))
            .w(px(bw))
            .h(px(bh))
            .cursor(if per.0 > 0.0 || per.1 > 0.0 { gpui::CursorStyle::ClosedHand } else { gpui::CursorStyle::PointingHand })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    this.frame_drag = Some(FrameDrag::Move(ev.position, this.recipe.picture.frame_at, per, turn_m));
                    this.frame_moved = false;
                    cx.notify();
                }),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                // A press that didn't move it: play or pause, as anywhere on the video.
                if !this.frame_moved {
                    this.toggle_play(window);
                }
                cx.notify();
            }));
        // The corners: press one and the opposite one stays put.
        let source = (m.width, m.height);
        let corners = [(bx, by, bx + bw, by + bh), (bx + bw, by, bx, by + bh), (bx, by + bh, bx + bw, by), (bx + bw, by + bh, bx, by)]
            .into_iter()
            .enumerate()
            .map(|(i, (cx0, cy0, ax, ay))| {
                let r = Resize { anchor: (ax, ay), full, video: (gx, gy, gw, gh), per_px: 1.0 / k, turn, source };
                div()
                    .id(("frame-corner", i))
                    .absolute()
                    .left(px(cx0 - 14.0))
                    .top(px(cy0 - 14.0))
                    .size(px(28.0))
                    .rounded_full()
                    .cursor(if i == 0 || i == 3 { gpui::CursorStyle::ResizeUpLeftDownRight } else { gpui::CursorStyle::ResizeUpRightDownLeft })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.frame_drag = Some(FrameDrag::Resize(r));
                            this.frame_moved = false;
                            cx.notify();
                        }),
                    )
                    .on_click(|_, _, cx| cx.stop_propagation())
            })
            .collect::<Vec<_>>();
        let tag = div()
            .absolute()
            .left(px(bx + 24.0))
            .top(px(by + 10.0))
            .opacity(chrome)
            .px(px(8.0))
            .h(px(20.0))
            .rounded(px(10.0))
            .flex()
            .items_center()
            .bg(hsla(0.0, 0.0, 0.0, 0.55))
            .text_size(px(11.0))
            .text_color(white(0.9))
            .child(label);
        Some(
            div()
                .absolute()
                .size_full()
                .opacity(tk)
                .child(painted)
                .child(handle)
                .children(corners)
                .child(tag)
                .into_any_element(),
        )
    }

    /// Colour's dials are on screen.
    fn colour_showing(&self) -> bool {
        self.single_timed().is_some_and(|m| m.kind == Kind::Video && self.recipe.active(m).contains(&Action::Colour))
            && self.colour_open
            && !self.sound_open
    }

    /// Colour's button (or G): turns Colour on and shows its dials, or
    /// shows or hides them.
    fn toggle_colour(&mut self, cx: &mut Context<Self>) {
        let on = self.single_timed().is_some_and(|m| self.recipe.active(m).contains(&Action::Colour));
        if !on {
            self.toggle_action(Action::Colour, cx);
            self.colour_open = true;
        } else {
            self.colour_open = !self.colour_showing();
        }
        if self.colour_open {
            self.sound_open = false;
        }
        cx.notify();
    }

    /// In the theatre over a video, above the timeline's right end: two
    /// glass buttons, icons only. Colour (three lights crossing) and Sound
    /// (an equaliser's bars). Lit while their panel is open, or their
    /// actions are on; a word and its key on hover.
    fn theatre_buttons(&self, w: f32, h: f32, alpha: f32, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let m = self.single_timed().filter(|m| m.kind == Kind::Video)?;
        if alpha < 0.01 {
            return None;
        }
        let active = self.recipe.active(m);
        let (_, strip_y, _) = theatre_strip(w, h);
        let accent = hsla(self.hue, 0.75, 0.68, 1.0);
        const B: f32 = 34.0;
        let y = strip_y - 14.0 - B;
        let mut layer = div().absolute().top_0().left_0().size_full().opacity(alpha);
        let mut x = w - 40.0 - B;
        let mut buttons: Vec<(&'static str, &'static str, bool, bool)> = Vec::new();
        if m.has_audio && !self.sound_open {
            buttons.push(("sound", "Sound · S", self.sound_open, active.iter().any(|a| a.is_sound())));
        }
        buttons.push(("colour", "Colour · G", self.colour_showing(), active.contains(&Action::Colour)));
        for (id, words, open, used) in buttons {
            let hovered = self.button_hover == Some(id);
            let lit = open || used;
            let (bx, by) = (x, y);
            let painted = canvas(|_, _, _| {}, move |_, _, window, _| {
                let r = B / 2.0;
                let (cx0, cy0) = (bx + r, by + r);
                let disc = |window: &mut Window, x: f32, y: f32, r: f32, c: Hsla| {
                    window.paint_quad(gpui::fill(Bounds::new(point(px(x - r), px(y - r)), size(px(2.0 * r), px(2.0 * r))), c).corner_radii(px(r)));
                };
                // A halo when lit, the glass, its rim.
                if lit {
                    disc(window, cx0, cy0, r + 6.0, accent.opacity(0.1));
                    disc(window, cx0, cy0, r + 3.0, accent.opacity(0.16));
                }
                window.paint_quad(
                    gpui::fill(Bounds::new(point(px(bx), px(by)), size(px(B), px(B))), hsla(0.0, 0.0, 0.03, if hovered { 0.8 } else { 0.62 }))
                        .corner_radii(px(r))
                        .border_widths(px(1.0))
                        .border_color(if lit { accent.opacity(0.75) } else { white(if hovered { 0.3 } else { 0.14 }) }),
                );
                let bright = if lit || hovered { 1.0 } else { 0.7 };
                if id == "colour" {
                    // Three lights crossing: red, green, blue.
                    for (k, hue) in [(0.0f32, 0.0f32), (1.0, 0.36), (2.0, 0.62)] {
                        let a = (-90.0 + 120.0 * k).to_radians();
                        let (lx, ly) = (cx0 + 4.2 * a.cos(), cy0 + 4.2 * a.sin());
                        disc(window, lx, ly, 6.2, hsla(hue, 0.9, 0.6, 0.55 * bright));
                    }
                    disc(window, cx0, cy0, 1.6, white(0.9 * bright));
                } else {
                    // An equaliser's bars.
                    for (k, tall) in [5.0f32, 10.0, 14.0, 8.0, 11.0].into_iter().enumerate() {
                        let bx0 = cx0 - 9.0 + k as f32 * 4.0;
                        window.paint_quad(
                            gpui::fill(Bounds::new(point(px(bx0), px(cy0 - tall / 2.0)), size(px(2.2), px(tall))), white(0.9 * bright)).corner_radii(px(1.1)),
                        );
                    }
                }
            })
            .absolute()
            .size_full();
            layer = layer.child(painted);
            if hovered {
                layer = layer.child(
                    div()
                        .absolute()
                        .left(px(bx - 40.0))
                        .top(px(by - 22.0))
                        .w(px(B + 80.0))
                        .flex()
                        .justify_center()
                        .text_size(px(10.5))
                        .text_color(white(0.7))
                        .child(words),
                );
            }
            layer = layer.child(
                div()
                    .id(id)
                    .absolute()
                    .left(px(bx))
                    .top(px(by))
                    .size(px(B))
                    .rounded_full()
                    .cursor_pointer()
                    .occlude()
                    // Anything that blocks what's beneath it must take dropped files too.
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        this.button_hover = if *over { Some(id) } else { this.button_hover.filter(|b| *b != id) };
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if id == "colour" {
                            this.toggle_colour(cx);
                        } else {
                            this.sound_open = true;
                            this.colour_open = false;
                        }
                        cx.notify();
                    })),
            );
            x -= B + 10.0;
        }
        Some(layer.into_any_element())
    }

    /// Colour's dials, over the video's right side in the theatre: each a
    /// glowing timer dial; drag up or down to turn, scroll to nudge,
    /// double-click to rest it. Above them: Auto (Brighten) and Reset.
    fn colour_dials(&self, w: f32, h: f32, alpha: f32, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let m = self.single_timed().filter(|m| m.kind == Kind::Video)?;
        if alpha < 0.01 || !self.colour_open || self.sound_open || !self.recipe.active(m).contains(&Action::Colour) {
            return None;
        }
        const D: f32 = 52.0;
        const CELL_H: f32 = 78.0;
        const CELL_W: f32 = 84.0;
        let top = 72.0;
        let bottom = theatre_strip(w, h).1 - 16.0;
        let rows = (((bottom - top - 36.0) / CELL_H).floor() as usize).clamp(2, recipe::DIALS.len());
        let cols = recipe::DIALS.len().div_ceil(rows);
        let x0 = w - 24.0 - cols as f32 * CELL_W;
        let grade = self.recipe.picture.grade;
        let mut layer = div().absolute().top_0().left_0().size_full().opacity(alpha);
        // A soft dark wash behind the column, so the dials read on any picture.
        layer = layer.child(
            div()
                .absolute()
                .left(px(x0 - 10.0))
                .top(px(top - 12.0))
                .w(px(cols as f32 * CELL_W + 20.0))
                .h(px(36.0 + rows as f32 * CELL_H + 16.0))
                .rounded(px(22.0))
                .bg(hsla(0.0, 0.0, 0.02, 0.42))
                .border_1()
                .border_color(white(0.06)),
        );
        // Auto and Reset.
        let auto_on = self.recipe.actions.contains(&Action::Brighten);
        let accent = hsla(self.hue, 0.75, 0.68, 1.0);
        let chip = |id: &'static str, text: &'static str, lit: bool| {
            div()
                .id(id)
                .h(px(22.0))
                .px(px(10.0))
                .rounded(px(11.0))
                .flex()
                .items_center()
                .text_size(px(11.0))
                .text_color(if lit { white(0.95) } else { white(0.6) })
                .bg(if lit { accent.opacity(0.32) } else { white(0.06) })
                .hover(|s| s.bg(white(0.14)))
                .cursor_pointer()
                .child(text)
        };
        layer = layer.child(
            div()
                .absolute()
                .left(px(x0))
                .top(px(top - 4.0))
                .w(px(cols as f32 * CELL_W))
                .flex()
                .justify_center()
                .gap_2()
                .child(chip("dial-auto", "☀ Auto", auto_on).on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_action(Action::Brighten, cx);
                })))
                .child(chip("dial-reset", "Reset", false).on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.recipe.picture.grade = recipe::Grade::default();
                    cx.notify();
                }))),
        );
        for (i, dial) in recipe::DIALS.iter().enumerate() {
            let (col, row) = (i / rows, i % rows);
            let cx0 = x0 + col as f32 * CELL_W + CELL_W / 2.0;
            let cy0 = top + 36.0 + row as f32 * CELL_H + D / 2.0;
            let v = grade.get(i);
            let span = dial.max - dial.min;
            let t_of = |v: f32| ((v - dial.min) / span).clamp(0.0, 1.0);
            let (t_rest, t_now) = (t_of(dial.neutral), t_of(v));
            let resting = (v - dial.neutral).abs() < 1e-3;
            let lit = self.dial_hover == Some(i) || self.dial_drag.is_some_and(|d| d.0 == i);
            let hue = (self.hue + 0.08 * i as f32).fract();
            let glow = hsla(hue, 0.85, 0.62, 1.0);
            let painted = canvas(|_, _, _| {}, move |_, _, window, _| {
                let r = D / 2.0;
                // 0..1 along the sweep → a point at radius `rr`: from the
                // bottom left, over the top, to the bottom right.
                let at = |t: f32, rr: f32| {
                    let a = (225.0 - 270.0 * t).to_radians();
                    point(px(cx0 + rr * a.cos()), px(cy0 - rr * a.sin()))
                };
                // The disc.
                window.paint_quad(
                    gpui::fill(Bounds::new(point(px(cx0 - r), px(cy0 - r)), size(px(D), px(D))), hsla(0.0, 0.0, 0.04, if lit { 0.75 } else { 0.6 }))
                        .corner_radii(px(r))
                        .border_widths(px(1.0))
                        .border_color(white(if lit { 0.16 } else { 0.08 })),
                );
                // The ticks, a timer's: a longer one every fifth, and at rest.
                for n in 0..=40 {
                    let t = n as f32 / 40.0;
                    let long = n % 5 == 0;
                    let rest = (t - t_rest).abs() < 0.013;
                    let (r0, r1) = (r + 3.0, r + if long || rest { 8.0 } else { 5.5 });
                    let passed = (t - t_rest) * (t_now - t_rest) >= 0.0 && (t - t_rest).abs() <= (t_now - t_rest).abs() + 1e-4;
                    let colour = if !resting && passed { glow.opacity(0.85) } else if rest { white(0.6) } else { white(if long { 0.3 } else { 0.16 }) };
                    let mut tick = gpui::PathBuilder::stroke(px(if long || rest { 1.6 } else { 1.0 }));
                    tick.move_to(at(t, r0));
                    tick.line_to(at(t, r1));
                    if let Ok(p) = tick.build() {
                        window.paint_path(p, colour);
                    }
                }
                // The track, then the value's arc, glowing.
                let arc = |window: &mut Window, from: f32, to: f32, width: f32, colour: Hsla| {
                    let (a, b) = if from <= to { (from, to) } else { (to, from) };
                    let steps = ((b - a) * 60.0).ceil().max(1.0) as usize;
                    let mut path = gpui::PathBuilder::stroke(px(width));
                    for k in 0..=steps {
                        let t = a + (b - a) * k as f32 / steps as f32;
                        if k == 0 { path.move_to(at(t, r - 5.0)) } else { path.line_to(at(t, r - 5.0)) }
                    }
                    if let Ok(p) = path.build() {
                        window.paint_path(p, colour);
                    }
                };
                arc(window, 0.0, 1.0, 2.0, white(0.08));
                if !resting {
                    for (width, a) in [(9.0, 0.1), (5.0, 0.25), (2.2, 1.0)] {
                        arc(window, t_rest, t_now, width, glow.opacity(a));
                    }
                }
                // The bead at the value.
                let p = at(t_now, r - 5.0);
                let (px0, py0) = (f32::from(p.x), f32::from(p.y));
                for (rr, c) in [(7.0, glow.opacity(if resting { 0.0 } else { 0.25 })), (3.5, if resting { white(0.55) } else { white(1.0) })] {
                    window.paint_quad(
                        gpui::fill(Bounds::new(point(px(px0 - rr), px(py0 - rr)), size(px(2.0 * rr), px(2.0 * rr))), c).corner_radii(px(rr)),
                    );
                }
            })
            .absolute()
            .size_full();
            layer = layer.child(painted);
            // The number in the middle, the name under it.
            layer = layer.child(
                div()
                    .absolute()
                    .left(px(cx0 - D / 2.0))
                    .top(px(cy0 - 8.0))
                    .w(px(D))
                    .flex()
                    .justify_center()
                    .text_size(px(10.5))
                    .text_color(if resting { white(0.45) } else { white(0.95) })
                    .child(dial.show(i, v)),
            );
            layer = layer.child(
                div()
                    .absolute()
                    .left(px(cx0 - CELL_W / 2.0))
                    .top(px(cy0 + D / 2.0 + 6.0))
                    .w(px(CELL_W))
                    .flex()
                    .justify_center()
                    .text_size(px(10.5))
                    .text_color(if lit { white(0.9) } else { white(0.55) })
                    .child(dial.label),
            );
            let (min, max, neutral) = (dial.min, dial.max, dial.neutral);
            layer = layer.child(
                div()
                    .id(("dial", i))
                    .absolute()
                    .left(px(cx0 - D / 2.0 - 6.0))
                    .top(px(cy0 - D / 2.0 - 6.0))
                    .size(px(D + 12.0))
                    .rounded_full()
                    .cursor(gpui::CursorStyle::ResizeUpDown)
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        this.dial_hover = if *over { Some(i) } else { this.dial_hover.filter(|h| *h != i) };
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.dial_drag = Some((i, f32::from(ev.position.y), this.recipe.picture.grade.get(i)));
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                        cx.stop_propagation();
                        if ev.click_count() >= 2 {
                            this.recipe.picture.grade.set(i, neutral);
                            this.dial_drag = None;
                        }
                        cx.notify();
                    }))
                    .on_scroll_wheel(cx.listener(move |this, ev: &gpui::ScrollWheelEvent, _, cx| {
                        let dy = f32::from(ev.delta.pixel_delta(px(20.0)).y);
                        let g = &mut this.recipe.picture.grade;
                        g.set(i, g.get(i) - dy * (max - min) / 600.0);
                        this.chrome_at = Instant::now();
                        cx.notify();
                    })),
            );
        }
        Some(layer.into_any_element())
    }

    /// Reframe's frame, resized from a corner to the pointer at `q` (on
    /// screen): its shape kept, the opposite corner where it was, and all of
    /// it on the picture.
    fn resize_frame(&mut self, r: &Resize, (qx, qy): (f32, f32)) {
        use recipe::Turn;
        let (ax, ay) = r.anchor;
        let s = ((qx - ax).abs() / r.full.0).max((qy - ay).abs() / r.full.1).clamp(recipe::FRAME_MIN, 1.0);
        let (w, h) = (r.full.0 * s, r.full.1 * s);
        let (gx, gy, gw, gh) = r.video;
        let x = (if qx < ax { ax - w } else { ax }).clamp(gx, (gx + gw - w).max(gx));
        let y = (if qy < ay { ay - h } else { ay }).clamp(gy, (gy + gh - h).max(gy));
        // On screen → the picture as shown → the picture before turning.
        let k = r.per_px;
        let (dx, dy, dw, dh) = ((x - gx) * k, (y - gy) * k, w * k, h * k);
        let (sw, sh) = (r.source.0 as f32, r.source.1 as f32);
        let (fx, fy, fw, fh) = match r.turn {
            None => (dx, dy, dw, dh),
            Some(Turn::Right) => (dy, sh - dx - dw, dh, dw),
            Some(Turn::Left) => (sw - dy - dh, dx, dh, dw),
            Some(Turn::Half) => (sw - dx - dw, sh - dy - dh, dw, dh),
            Some(Turn::Mirror) => (sw - dx - dw, dy, dw, dh),
        };
        let at = |pos: f32, free: f32| if free > 1.0 { (pos / free).clamp(0.0, 1.0) } else { 0.5 };
        let p = &mut self.recipe.picture;
        p.frame_size = s;
        p.frame_at = (at(fx, sw - fw), at(fy, sh - fh));
    }

    /// Before and after, split where the pointer is.
    fn compare_view(&self, w: f32, shown: f32, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(c) = &self.compare else { return div().into_any_element() };
        let (cw, ch) = COMPARE;
        let x0 = (w - cw) / 2.0;
        let y0 = 150.0;
        let split = c.split * cw;
        let accent = hsla(self.hue, 0.75, 0.7, 1.0);
        let original = c.key.output.and_then(|o| self.media().find(|m| o.fits(m)));
        let before_label = original.map(|m| format!("original · {}", media::human_size(m.size))).unwrap_or_default();
        let after_label = match self.guess(&self.recipe) {
            Guess::Bytes(b) => format!("{} · ≈ {}", self.recipe.label(), media::human_size(b)),
            _ => self.recipe.label(),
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
        let view_label = match (c.view, self.changes_sound()) {
            (View::Whole, false) => "whole frame · Z for 100%",
            (View::Actual, false) => "close up, 1:1 as it will be watched · Z for whole frame",
            (View::Whole, true) => "whole frame · Z for 100% · Space plays the sound, C switches original / as made",
            (View::Actual, true) => "close up, 1:1 · Z for whole frame · Space plays the sound, C switches original / as made",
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
            .children(self.ab_pill(0.0, 6.0, cx).map(|p| div().relative().child(p)))
            .into_any_element()
    }

    /// Under a recording's waveform in the theatre: the sound actions as a
    /// row of pills (heard at once while it plays), and the EQ: a curve with
    /// a point per band. Drag a point (it turns the EQ on); scroll on it for
    /// a wider or narrower band; double-click to flatten it.
    fn sound_desk(&self, w: f32, _h: f32, tk: f32, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let m = self.single_timed().filter(|m| m.has_audio && m.kind != Kind::Image)?;
        let video = m.kind == Kind::Video;
        if video && !self.sound_open {
            // Closed: its button is with Colour's (`theatre_buttons`).
            return None;
        }
        let (desk_y, (ex, ey, ew, eh)) = self.desk_geometry();
        let accent = hsla(self.hue, 0.7, 0.68, 1.0);
        let active = self.recipe.active(m);
        let actions: Vec<Action> =
            [
                Action::LevelVoices,
                Action::Normalise,
                Action::Declip,
                Action::CleanUp,
                Action::RemoveHum,
                Action::DeEss,
                Action::BothEars,
                Action::Eq,
            ]
                .into_iter()
                .filter(|a| (!matches!(a, Action::BothEars | Action::Declip) || self.offered(*a)) && a.available())
                .collect();
        let implied = self.implied();
        let mut row = div().absolute().left_0().top(px(desk_y)).w(px(w)).flex().justify_center().gap_2();
        for a in actions {
            let auto = implied.contains(&a);
            let on = active.contains(&a) || auto;
            let wanted = self.recipe.actions.contains(&a);
            let why = a.conflict(self.recipe.output_for(m));
            let detail: Option<String> = match a {
                _ if auto => Some("with Level".into()),
                Action::LevelVoices if !on => None,
                Action::LevelVoices => Some(match (self.level_plan(), &self.level_busy) {
                    (Some(p), _) if p.useful() => format!("{} voices · up to +{:.0} dB", p.levels.len(), p.max_boost),
                    (Some(_), _) => "one voice: evened out".into(),
                    (None, Some(_)) => "listening…".into(),
                    (None, None) if crate::level::model().is_none() => {
                        format!("fetches {} when made", crate::level::MODEL_SIZE)
                    }
                    (None, None) => "…".into(),
                }),
                Action::Normalise => Some(format!("{:.0} LUFS", sound::target_lufs(self.recipe.output_for(m)))),
                Action::RemoveHum => Some(format!("{} Hz", self.mains())),
                _ => None,
            };
            let mut pill = div()
                .id(SharedString::from(format!("desk-{}", a.id())))
                .h(px(28.0))
                .px_3()
                .rounded(px(14.0))
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(12.0))
                .bg(if on { accent.opacity(0.18) } else { white(0.04) })
                .border_1()
                .border_color(if on { accent.opacity(0.8) } else { white(0.1) })
                .text_color(if why.is_some() && wanted { hsla(0.1, 0.8, 0.65, 1.0) } else if on { white(0.95) } else { white(0.6) })
                .occlude()
                // Anything that blocks what's beneath it must take dropped files too.
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
                .cursor_pointer()
                .hover(|s| s.border_color(white(0.35)))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_action(a, cx)))
                .child(div().text_color(white(0.45)).child(a.glyph()))
                .child(a.label());
            if let Some(d) = detail {
                let hum = a == Action::RemoveHum;
                pill = pill.child(
                    div()
                        .id(SharedString::from(format!("desk-detail-{}", a.id())))
                        .px_1()
                        .rounded(px(5.0))
                        .text_size(px(10.5))
                        .text_color(white(0.5))
                        .when(hum, |d| {
                            // 50 ↔ 60 Hz.
                            d.bg(white(0.06)).hover(|s| s.text_color(white(0.9))).on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.recipe.sound.mains = Some(if this.mains() == 50 { 60 } else { 50 });
                                cx.notify();
                            }))
                        })
                        .child(d),
                );
            }
            row = row.child(pill);
        }

        // --- the EQ ---
        let eq = self.recipe.sound.eq;
        let eq_on = active.contains(&Action::Eq);
        let y_of = move |g: f32| ey + eh / 2.0 - g / EQ_RANGE * (eh / 2.0 - EQ_PAD);
        let x_of = move |f: f32| ex + ew * eq_u(f);
        let curve = canvas(|_, _, _| {}, move |_, _, window, _| {
            let strength = if eq_on { 1.0 } else { 0.45 };
            // The frame, faint lines at 100 Hz, 1 kHz, 10 kHz and at 0 dB.
            window.paint_quad(
                gpui::fill(Bounds::new(point(px(ex), px(ey)), size(px(ew), px(eh))), hsla(0.0, 0.0, 1.0, 0.025)).corner_radii(px(10.0)),
            );
            for f in [100.0, 1000.0, 10_000.0] {
                window.paint_quad(gpui::fill(Bounds::new(point(px(x_of(f)), px(ey + 4.0)), size(px(1.0), px(eh - 8.0))), white(0.05)));
            }
            window.paint_quad(gpui::fill(Bounds::new(point(px(ex + 6.0), px(y_of(0.0))), size(px(ew - 12.0), px(1.0))), white(0.08)));
            let steps = (ew / 3.0) as usize;
            let at = |i: usize| ex + ew * i as f32 / steps as f32;
            // Each band's own hump, softly filled in its colour.
            for (b, &(hh, ss, ll)) in eq.bands.iter().zip(&EQ_HUES) {
                if b.gain.abs() < 0.05 {
                    continue;
                }
                let c = b.coeffs(48_000.0);
                let mut fill = gpui::PathBuilder::fill();
                fill.move_to(point(px(ex), px(y_of(0.0))));
                for i in 0..=steps {
                    let f = eq_freq(i as f32 / steps as f32);
                    fill.line_to(point(px(at(i)), px(y_of(c.response_db(f, 48_000.0).clamp(-EQ_RANGE, EQ_RANGE)))));
                }
                fill.line_to(point(px(ex + ew), px(y_of(0.0))));
                fill.close();
                if let Ok(path) = fill.build() {
                    window.paint_path(path, hsla(hh, ss, ll, 0.16 * strength));
                }
            }
            // The whole curve, glowing.
            let points: Vec<_> = (0..=steps)
                .map(|i| point(px(at(i)), px(y_of(eq.response_db(eq_freq(i as f32 / steps as f32)).clamp(-EQ_RANGE, EQ_RANGE)))))
                .collect();
            for (width, alpha) in [(7.0, 0.06), (3.5, 0.16), (1.6, 0.9)] {
                let mut line = gpui::PathBuilder::stroke(px(width));
                line.move_to(points[0]);
                for p in &points[1..] {
                    line.line_to(*p);
                }
                if let Ok(path) = line.build() {
                    window.paint_path(path, hsla(0.0, 0.0, 0.97, alpha * strength));
                }
            }
        })
        .absolute()
        .size_full();

        let mut out = Vec::new();
        if video {
            // Over the picture: a dark glass panel to hold it, and a way to
            // close it.
            out.push(
                div()
                    .id("sound-panel")
                    .absolute()
                    .left(px(ex - 24.0))
                    .top(px(desk_y - 16.0))
                    .w(px(ew + 48.0))
                    .h(px(ey + eh + 30.0 - (desk_y - 16.0)))
                    .rounded(px(18.0))
                    .bg(hsla(0.0, 0.0, 0.03, 0.82 * tk))
                    .border_1()
                    .border_color(white(0.08 * tk))
                    .occlude()
                    // Anything that blocks what's beneath it must take dropped files too.
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
                    .child(
                        div()
                            .id("sound-close")
                            .absolute()
                            .top(px(8.0))
                            .right(px(12.0))
                            .px_1()
                            .text_size(px(13.0))
                            .text_color(white(0.35))
                            .hover(|s| s.text_color(white(0.9)))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sound_open = false;
                                cx.notify();
                            }))
                            .child("×"),
                    )
                    .into_any_element(),
            );
        }
        out.push(div().absolute().size_full().opacity(tk).child(row).child(curve).into_any_element());
        // The frequency marks under it.
        let mut marks = div().absolute().left(px(ex)).top(px(ey + eh + 4.0)).w(px(ew)).h(px(14.0)).opacity(tk);
        for (f, label) in [(100.0, "100"), (1000.0, "1k"), (10_000.0, "10k")] {
            marks = marks.child(
                div().absolute().left(px(x_of(f) - ex - 20.0)).w(px(40.0)).text_center().text_size(px(10.0)).text_color(white(0.28)).child(label),
            );
        }
        out.push(marks.into_any_element());
        // The points.
        for (i, b) in eq.bands.iter().enumerate() {
            let (hh, ss, ll) = EQ_HUES[i];
            let colour = hsla(hh, ss, ll, 1.0);
            let hot = self.eq_drag == Some(i) || self.eq_hover == Some(i);
            let r = if hot { 8.0 } else { 6.0 };
            let (x, y) = (x_of(b.freq), y_of(b.gain));
            out.push(
                div()
                    .id(("eq-point", i))
                    .absolute()
                    .left(px(x - r - 6.0))
                    .top(px(y - r - 6.0))
                    .size(px(2.0 * r + 12.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(tk)
                    .occlude()
                    // Anything that blocks what's beneath it must take dropped files too.
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.add_files(paths.paths().to_vec(), cx)))
                    .cursor_pointer()
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        this.eq_hover = if *over { Some(i) } else { this.eq_hover.filter(|h| *h != i) };
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            this.eq_drag = Some(i);
                            this.recipe.actions.insert(Action::Eq);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                        if ev.click_count() >= 2 {
                            this.recipe.sound.eq.bands[i].gain = 0.0;
                            cx.notify();
                        }
                    }))
                    .on_scroll_wheel(cx.listener(move |this, ev: &gpui::ScrollWheelEvent, _, cx| {
                        let dy = f32::from(ev.delta.pixel_delta(px(20.0)).y);
                        let b = &mut this.recipe.sound.eq.bands[i];
                        b.q = (b.q * (1.0 + dy * 0.01)).clamp(0.3, 8.0);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .size(px(2.0 * r))
                            .rounded_full()
                            .bg(hsla(0.0, 0.0, 0.06, 0.9))
                            .border_2()
                            .border_color(colour.opacity(if eq_on { 1.0 } else { 0.55 })),
                    )
                    .into_any_element(),
            );
            if hot {
                let words = format!(
                    "{} · {:+.1} dB · {}",
                    if b.freq >= 1000.0 { format!("{:.1} kHz", b.freq / 1000.0) } else { format!("{:.0} Hz", b.freq) },
                    b.gain,
                    match b.shape {
                        sound::Shape::LowShelf => "low shelf".to_string(),
                        sound::Shape::HighShelf => "high shelf".to_string(),
                        _ => format!("width {:.1}", b.q),
                    }
                );
                out.push(
                    div()
                        .absolute()
                        .left(px(x - 90.0))
                        .top(px(y - r - 26.0))
                        .w(px(180.0))
                        .text_center()
                        .text_size(px(10.5))
                        .text_color(white(0.75 * tk))
                        .child(words)
                        .into_any_element(),
                );
            }
        }
        // How to use it, quietly.
        out.push(
            div()
                .absolute()
                .left(px(ex))
                .top(px(ey + eh + 4.0))
                .w(px(ew))
                .flex()
                .justify_end()
                .text_size(px(10.0))
                .text_color(white(0.25 * tk))
                .child(if eq_on { "drag a point · scroll: wider / narrower · double-click: flat" } else { "EQ · drag a point to shape the sound" })
                .into_any_element(),
        );
        Some(div().absolute().size_full().children(out).into_any_element())
    }

    fn corner_buttons(&self, shown: f32, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let chip = if self.theatre { None } else { self.update_chip(shown, cx) };
        let mut out = vec![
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
        out.extend(chip);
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
            // How far along, kept apart so a long recipe never hides it.
            let percent = match &task.state {
                State::Running(Some(p)) => Some(format!("{:.0}%", p * 100.0)),
                _ => None,
            };
            let (status, color): (String, Hsla) = match &task.state {
                State::Waiting => ("waiting".into(), white(0.3)),
                State::Running(_) if task.note.is_some() => (format!("{}…", task.note.clone().unwrap_or_default()), white(0.7)),
                State::Running(Some(_)) => (task.action.label(), white(0.7)),
                State::Running(None) => (format!("{}…", task.action.label()), white(0.7)),
                State::Done(out) => {
                    if matches!(task.action, Job::Send(_)) {
                        let to = match &task.action {
                            Job::Send(s) => s.dest.name.clone(),
                            _ => String::new(),
                        };
                        let more = if task.link.is_some() { " · link copied · click to open" } else { "" };
                        (format!("sent to {to} ✓{more}"), green)
                    } else {
                        let size = media::human_size(disk_size(out));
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
                    marks: None,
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
                    .child(
                        div()
                            .w(px(380.0))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(12.5))
                            .text_color(color)
                            .child(div().flex_1().min_w_0().truncate().child(status))
                            .children(percent.map(|p| div().flex_none().text_color(white(0.9)).child(p))),
                    )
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

/// An output's droplet: "mp3" and "wav" are the same one, as are the
/// ways to split stems.
fn slot_id(o: Output) -> &'static str {
    match o {
        Output::Sound(_) => "sound",
        Output::Stems(_) => "stems",
        o => o.id(),
    }
}

/// A file's size, or everything in a folder (stems).
fn disk_size(path: &std::path::Path) -> u64 {
    match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => std::fs::read_dir(path)
            .map(|d| d.flatten().map(|e| disk_size(&e.path())).sum())
            .unwrap_or(0),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}
