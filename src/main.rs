//! Medipulator: a gentle front end to ffmpeg.
// On Windows a released build opens no console window beside its own.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//!
//!     medipulator [FILES…]              the studio window
//!     medipulator run RECIPE FILES…     just the little progress bubble
//!     medipulator run send:NAME FILES…  hand files to an upload script
//!     medipulator install               add it to the app grid and Nautilus's menu
//!
//! A RECIPE is an output, actions and side files joined with +, such as
//! whatsapp+tighten+captions+srt (see USAGE).

mod batch;
mod bubble;
mod dest;
mod field;
mod frames;
mod hw;
mod job;
mod media;
mod mini;
mod desktop;
#[cfg(all(unix, not(target_os = "macos")))]
mod nautilus;
mod platform;
mod paint;
mod player;
mod level;
mod recipe;
mod sound;
mod speech;
mod stems;
mod spring;
mod studio;
mod update;
mod verbs;
mod wave;

use std::path::PathBuf;

use gpui::{
    App, AppContext as _, Application, Bounds, WindowBackgroundAppearance, WindowBounds, WindowDecorations,
    WindowOptions, px, size,
};

use job::Job;

const USAGE: &str = "\
medipulator [FILES…]              the studio window
medipulator run RECIPE FILES…     just the little progress bubble
medipulator run send:NAME FILES…  hand files to an upload script
medipulator install               add it to the app grid and Nautilus's menu

RECIPE is parts joined with +, such as whatsapp+tighten+captions+srt:
  one output:  good, whatsapp, email, discord, instagram, youtube, archive,
               mp4, mp3, wav, flac, loop, webp   (shrink = good)
  actions:     tighten (no pauses), captions, level (voices), normalise, clean, dehum, declip,
               deess, both-ears, eq (the curve is set in the studio), stabilise, turn
               (turn-left, turn-180, mirror), reframe (reframe-9x16, -4x5, -1x1,
               -16x9), speed (speed-0.5, speed-2; 1.5 alone), brighten, fade
  side files:  srt, txt (or transcript), side-mp3
Actions alone make the file's own kind (a video stays an MP4).
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !matches!(args.first().map(String::as_str), Some("install" | "install-nautilus" | "keygen" | "sign" | "verify")) {
        desktop::refresh();
        hw::warm_up();
        spring::watch_motion_setting();
    }
    update::tidy();
    match args.first().map(String::as_str) {
        Some("install" | "install-nautilus") => {
            if let Err(e) = desktop::install() {
                eprintln!("medipulator: {e:#}");
                std::process::exit(1);
            }
        }
        Some("-h" | "--help") => print!("{USAGE}"),
        // Releases: a signing key pair; signing a package (on GitHub's
        // machines); checking one; and updating without a window.
        Some("keygen") => {
            let out = PathBuf::from(args.get(1).expect("keygen WHERE-TO-PUT-THE-PRIVATE-KEY"));
            match update::keygen(&out) {
                Ok(public) => println!("public key: {public}
private key written to {}", out.display()),
                Err(e) => fail(e),
            }
        }
        Some("sign") => {
            for f in &args[1..] {
                match update::sign(std::path::Path::new(f)) {
                    Ok(sig) => println!("{}", sig.display()),
                    Err(e) => fail(e),
                }
            }
        }
        // Whether Repair clipping would be offered for each file.
        Some("clipcheck") => {
            for f in &args[1..] {
                println!("{f}: {}", if sound::clipped(std::path::Path::new(f)) { "clipped" } else { "not clipped" });
            }
        }
        Some("verify") => {
            let f = PathBuf::from(args.get(1).expect("verify FILE"));
            match update::verify(&f, &PathBuf::from(format!("{}.sig", f.display()))) {
                Ok(()) => println!("signed by the release key"),
                Err(e) => fail(e),
            }
        }
        Some("self-update") => match update::check() {
            None => println!("{} is the latest (or this copy can't update itself)", update::current()),
            Some(v) => match update::install(&v, |_| {}) {
                Ok(at) => println!("updated to {v}: {}", at.display()),
                Err(e) => fail(e),
            },
        },
        // For trying things without a window: runs a verb, printing progress.
        Some("do") => {
            let action = args.get(1).and_then(|a| parse_job(a)).expect("do what? (see --help)");
            if let Job::Make(r) = &action {
                eprintln!("recipe: {}", r.id());
            }
            for path in &args[2..] {
                let rx = job::spawn(PathBuf::from(path), action.clone());
                while let Ok(update) = rx.recv_blocking() {
                    match update {
                        job::Update::Progress(Some(p)) => eprint!("\r{path}: {:>3.0}%", p * 100.0),
                        job::Update::Progress(None) => eprint!("\r{path}: …"),
                        job::Update::Done(Ok(out)) => eprintln!("\r{path}: done → {}", out.display()),
                        job::Update::Done(Err(e)) => eprintln!("\r{path}: failed: {e}"),
                        job::Update::Link(l) => eprintln!("\r{path}: at {l}"),
                        job::Update::Note(n) => eprintln!("\r{path}: {n}"),
                    }
                }
            }
        }
        // For trying joins: medipulator join FILE[@START-END] ...
        Some("join") => {
            let parts = args[1..]
                .iter()
                .map(|a| match a.rsplit_once('@').and_then(|(p, r)| Some((p, r.split_once('-')?))) {
                    Some((p, (s, e))) => {
                        (PathBuf::from(p), verbs::Trim { start: s.parse().unwrap(), end: Some(e.parse().unwrap()) })
                    }
                    None => (PathBuf::from(a), verbs::Trim::default()),
                })
                .collect::<Vec<_>>();
            let rx = job::spawn(parts[0].0.clone(), job::Job::Join(parts));
            while let Ok(update) = rx.recv_blocking() {
                match update {
                    job::Update::Progress(p) => eprint!("\rjoin: {:>3.0}%", p.unwrap_or(0.0) * 100.0),
                    job::Update::Done(Ok(out)) => eprintln!("\rjoin: done → {}", out.display()),
                    job::Update::Done(Err(e)) => eprintln!("\rjoin: failed: {e}"),
                    job::Update::Link(_) | job::Update::Note(_) => {}
                }
            }
        }
        // For trying previews: medipulator preview RECIPE FILE OUTDIR
        // Level voices on a made-up interview: medipulator leveltest A B DIR
        Some("leveltest") => level::self_test(&args[1], &args[2], &args[3]).expect("leveltest"),
        // The live sound filters against ffmpeg's: medipulator fxcheck
        Some("fxcheck") => sound::check().expect("fxcheck"),
        Some("preview") => {
            let recipe = recipe::Recipe::parse(&args[1]).expect("recipe");
            let m = media::probe(std::path::Path::new(&args[2])).expect("probe");
            let started = std::time::Instant::now();
            let w = job::weigh(&m, &recipe).expect("weigh");
            println!("estimate {} (weighed in {:.1}s)", media::human_size(w.bytes), started.elapsed().as_secs_f64());
            let Some(s) = w.sample else { return };
            if s.path.extension().is_some_and(|e| e == "webp") {
                return;
            }
            println!("sample {} bytes, {:.2}s, from {:.2}s of the original", s.bytes, s.secs, s.at);
            let made = media::probe(&s.path).expect("probe sample");
            for (name, view) in [("whole", frames::View::Whole), ("actual", frames::View::Actual)] {
                let mid = s.secs / 2.0;
                let (b, a) = frames::compare_pair(&m.path, s.source_time(mid), &s.path, mid, (m.width, m.height), (made.width, made.height), view, 880, 480).expect("pair");
                for (tag, p) in [("before", b), ("after", a)] {
                    image::RgbImage::from_raw(p.w as u32, p.h as u32, p.rgb).unwrap().save(format!("{}/{name}-{tag}.png", args[3])).unwrap();
                }
            }
        }
        // For trying playback: medipulator playtest FILE SECONDS (no sound)
        Some("audio-info") => player::audio_info(),
        // For trying stopping: medipulator stoptest RECIPE FILE SECS
        Some("stoptest") => {
            let action = parse_job(&args[1]).expect("recipe");
            let (rx, stop) = job::spawn_named(PathBuf::from(&args[2]), action, Some("stoptest result".into()));
            let after: f64 = args[3].parse().unwrap();
            let started = std::time::Instant::now();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs_f64(after));
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
            });
            while let Ok(update) = rx.recv_blocking() {
                if let job::Update::Done(r) = update {
                    println!("{r:?} after {:.2}s", started.elapsed().as_secs_f64());
                }
            }
        }
        // For trying places: medipulator placetest NAME [PASSWORD]
        // Fetches the model's small vocab file into DIR (tries the downloader).
        Some("fetchtest") => {
            let to = std::path::Path::new(&args[1]).join("vocab.txt");
            let r = speech::download(&format!("{}/vocab.txt", speech::MODEL_URL), &to, |f| eprint!("\r{:.0}%", f * 100.0));
            println!("\n{r:?} {:?}", std::fs::metadata(&to).map(|m| m.len()));
        }
        // Sets Demucs up afresh: `stems-setup card` for the graphics card's
        // PyTorch (a big download), `stems-setup processor`, or neither for
        // the best that can be had.
        Some("stems-setup") => {
            let want = match args.get(1).map(String::as_str) {
                Some("card") => stems::Want::Card,
                Some("processor") => stems::Want::Processor,
                _ => stems::Want::Best,
            };
            match stems::setup(want, |n| eprintln!("{n}"), |p| if let Some(p) = p { eprint!("\r{:.0}%", p * 100.0) }) {
                Ok(py) => println!("Demucs is ready: {}", py.display()),
                Err(e) => fail(e),
            }
        }
        // Sends a file or a stems folder to a place, here in the terminal:
        // `send-to "Pony Stem" "Song (stems)"`.
        Some("send-to") => {
            let place = find_place(args.get(1));
            let Some(path) = args.get(2) else { fail(anyhow::anyhow!("send what?")) };
            match place.send(std::path::Path::new(path), &Default::default(), |p| {
                if let Some(p) = p {
                    eprint!("\r{:.0}%", p * 100.0)
                }
            }) {
                Ok(link) => println!("\nsent{}", link.map(|l| format!(": {l}")).unwrap_or_default()),
                Err(e) => fail(e),
            }
        }
        // Rewrites a place's list of stems songs and its gallery page.
        Some("stems-gallery") => match find_place(args.get(1)).refresh_gallery(None) {
            Ok(n) => println!("the gallery lists {n} song{}", if n == 1 { "" } else { "s" }),
            Err(e) => fail(e),
        },
        Some("placetest") => {
            let d = dest::load().into_iter().find(|d| d.name == args[1]).expect("no such place");
            println!("{:?}", d.test(args.get(2).map(String::as_str)));
        }
        Some("playtest") => {
            let mut m = media::probe(std::path::Path::new(&args[1])).expect("probe");
            // Silent unless asked (it would play through the speakers).
            m.has_audio &= std::env::var("MEDIPULATOR_SOUND").is_ok_and(|v| v == "1");
            let secs: f64 = args[2].parse().unwrap();
            let (w, h) = player::fit(m.width, m.height, 1600.0, 900.0);
            // As in the studio: the proxy decodes in the background meanwhile.
            let busy = player::Proxy::start(m.path.clone(), m.width, m.height, m.duration, m.rotated);
            let started = std::time::Instant::now();
            // MEDIPULATOR_HEAVY=1: every picture drawn with all the colour work on.
            let heavy = if std::env::var("MEDIPULATOR_HEAVY").is_ok_and(|v| v == "1") {
                let g = recipe::Grade { exposure: 0.4, contrast: 1.2, midtones: 0.3, saturation: 1.2, warmth: 0.5, vignette: 0.5, ..Default::default() };
                frames::Styling { look: Some(recipe::Look::from_light(0.3, 0.5)), grade: Some(g), turn: Some(recipe::Turn::Right), vignette_box: (0.5, 0.5, 0.57, 1.78) }
            } else {
                Default::default()
            };
            let mut p = player::Player::start(&m, 0.0, w, h, Default::default(), None, std::env::var("MEDIPULATOR_SPEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0), heavy).expect("player");
            let (mut shown, mut first) = (0, None);
            let mut loudest = [0.0f32; 2];
            while started.elapsed().as_secs_f64() < secs {
                if p.picture().is_some() {
                    shown += 1;
                    first.get_or_insert(started.elapsed().as_secs_f64());
                }
                if let Some(m) = p.meter() {
                    for c in 0..2 {
                        loudest[c] = loudest[c].max(m[c].0);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            let db = |x: f32| 20.0 * x.max(1e-9).log10();
            println!("meter: loudest peak L {:.1} dB, R {:.1} dB", db(loudest[0]), db(loudest[1]));
            println!(
                "{w}x{h}: first picture after {:.2}s, {shown} pictures in {secs}s, clock at {:.2}s",
                first.unwrap_or(-1.0),
                p.position()
            );
            println!("audio (calls, samples asked, starved calls, queued): {:?}", p.audio_stats());
            busy.stop();
            drop(p);
            let proxy = player::Proxy::start(m.path.clone(), m.width, m.height, m.duration, m.rotated);
            let t = std::time::Instant::now();
            while t.elapsed().as_secs_f64() < 20.0 && proxy.frames.lock().unwrap().len() < (m.duration * proxy.fps) as usize - 1 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            println!("proxy: {} frames at {:.1} fps in {:.1}s", proxy.frames.lock().unwrap().len(), proxy.fps, t.elapsed().as_secs_f64());
        }
        // How close the theatre's preview of Turn and Brighten is to what
        // ffmpeg makes: medipulator lookcheck VIDEO
        Some("lookcheck") => {
            let m = media::probe(std::path::Path::new(&args[1])).expect("probe");
            let (w, h) = (480usize, 270usize);
            let at = m.duration / 2.0;
            let pic = frames::exact(&m.path, at, w, h).expect("a frame");
            let look = job::look(&m, &verbs::Trim::default()).expect("the light");
            let ffmpeg = |vf: &str| -> Vec<u8> {
                let out = platform::tool("ffmpeg")
                    .args(["-v", "error", "-ss", &format!("{at:.3}"), "-i"])
                    .arg(&m.path)
                    .args(["-frames:v", "1", "-vf", &format!("scale={w}:{h},{vf}"), "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
                    .output()
                    .expect("ffmpeg");
                out.stdout
            };
            let differ = |ours: (usize, usize, Vec<u8>), theirs: Vec<u8>| -> f32 {
                let rgb: Vec<u8> = ours.2.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
                let n = rgb.len().min(theirs.len()).max(1);
                rgb.iter().zip(&theirs).map(|(a, b)| (*a as f32 - *b as f32).abs()).sum::<f32>() / n as f32
            };
            use frames::Styling;
            let none = Styling { vignette_box: (0.5, 0.5, (0.25f32 + 0.25 * (h * h) as f32 / (w * w) as f32).sqrt(), w as f32 / h as f32), ..Default::default() };
            let plain = differ(pic.styled_bgra(&none), ffmpeg("null"));
            println!("mean difference per channel (0-255), preview vs ffmpeg:");
            println!("  untouched {plain:.1} (the baseline: decoding and scaling alone)");
            let mean = |rgb: &[u8]| rgb.iter().map(|v| *v as f32).sum::<f32>() / rgb.len().max(1) as f32;
            let rgb_of = |b: (usize, usize, Vec<u8>)| -> Vec<u8> { b.2.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect() };
            let check = |name: &str, style: Styling, vf: String| {
                let theirs = ffmpeg(&vf);
                let ours = pic.styled_bgra(&style);
                let level = (mean(&rgb_of(pic.styled_bgra(&none))), mean(&theirs), mean(&rgb_of(ours.clone())));
                println!(
                    "  {name:11} {:.1} (no preview: {:.1}) · average level: original {:.1}, made {:.1}, preview {:.1}",
                    differ(ours, theirs.clone()),
                    differ(pic.styled_bgra(&none), theirs),
                    level.0,
                    level.1,
                    level.2
                );
            };
            check("brightened", Styling { look: Some(look), ..none }, look.filter());
            let mut grades: Vec<(&str, recipe::Grade)> = Vec::new();
            let g = recipe::Grade::default();
            grades.push(("exposure", recipe::Grade { exposure: 0.8, ..g }));
            grades.push(("contrast", recipe::Grade { contrast: 1.3, brightness: 0.05, ..g }));
            grades.push(("midtones", recipe::Grade { midtones: 0.6, saturation: 1.4, ..g }));
            grades.push(("warm/tint", recipe::Grade { warmth: 0.8, tint: -0.5, ..g }));
            grades.push(("vignette", recipe::Grade { vignette: 0.7, ..g }));
            grades.push(("exp+con", recipe::Grade { exposure: 0.4, contrast: 1.2, ..g }));
            grades.push(("con+vig", recipe::Grade { contrast: 1.2, vignette: 0.5, ..g }));
            grades.push(("exp+vig", recipe::Grade { exposure: 0.4, vignette: 0.5, ..g }));
            grades.push(("mid+warm", recipe::Grade { midtones: 0.3, warmth: 0.5, saturation: 1.2, ..g }));
            grades.push(("all", recipe::Grade { exposure: 0.4, contrast: 1.2, midtones: 0.3, saturation: 1.2, warmth: 0.5, vignette: 0.5, ..g }));
            for (name, g) in grades {
                check(name, Styling { grade: Some(g), ..none }, g.filters().join(","));
            }
            // What it costs per frame at the theatre's size.
            let big = frames::exact(&m.path, at, 1600, 900).expect("a frame");
            let all = recipe::Grade { exposure: 0.4, contrast: 1.2, midtones: 0.3, saturation: 1.2, warmth: 0.5, vignette: 0.5, ..recipe::Grade::default() };
            let full = Styling { look: Some(look), grade: Some(all), turn: Some(recipe::Turn::Right), ..none };
            let t0 = std::time::Instant::now();
            for _ in 0..10 {
                std::hint::black_box(big.styled_bgra(&full));
            }
            println!("  a 1600×900 frame with everything on: {:.1} ms", t0.elapsed().as_secs_f64() * 100.0);
            for t in recipe::Turn::ALL {
                let vf = match t {
                    recipe::Turn::Right => "transpose=clock",
                    recipe::Turn::Left => "transpose=cclock",
                    recipe::Turn::Half => "hflip,vflip",
                    recipe::Turn::Mirror => "hflip",
                };
                println!("  {:11} {:.1}", t.label(), differ(pic.styled_bgra(&Styling { turn: Some(t), ..none }), ffmpeg(vf)));
            }
        }
        // For trying looks: medipulator wave-png INPUT OUT.png W H PLAYHEAD_SECS T
        Some("wave-png") => {
            let n = |i: usize, d: f64| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(d);
            wave::write_png(&args[1], &args[2], n(3, 1600.0) as usize, n(4, 160.0) as usize, n(5, 10.0), n(6, 1.0) as f32)
                .expect("wave");
        }
        // For trying looks: medipulator bubble-png OUT.png FILL HUE
        Some("icon-png") => {
            bubble::write_icon(&args[1], args.get(2).and_then(|a| a.parse().ok()).unwrap_or(512)).expect("png");
        }
        Some("bubble-png") => {
            let arg = |i: usize, d: f32| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(d);
            bubble::write_png(&args[1], 0.3, arg(3, 0.62), 2.0, 0.1, 0.25, arg(2, 0.5)).expect("png");
        }
        Some("run") => {
            let Some(action) = args.get(1).and_then(|a| parse_job(a)) else {
                eprintln!("medipulator: run what? (see --help)");
                std::process::exit(2);
            };
            let paths: Vec<PathBuf> = args[2..].iter().map(PathBuf::from).collect();
            if paths.is_empty() {
                eprintln!("medipulator: no files given");
                std::process::exit(2);
            }
            Application::new().run(move |cx: &mut App| open_mini(paths, action, cx));
        }
        _ => {
            let paths: Vec<PathBuf> = args.iter().map(PathBuf::from).collect();
            Application::new().run(move |cx: &mut App| {
                quit_when_last_window_closes(cx);
                open_studio(paths, cx);
            });
        }
    }
}

fn parse_job(s: &str) -> Option<Job> {
    if let Some(name) = s.strip_prefix("send:") {
        let name = name.to_lowercase();
        let places = dest::load();
        let exact = places.iter().position(|d| d.name.to_lowercase() == name);
        let found = exact.or_else(|| places.iter().position(|d| d.name.to_lowercase().contains(&name)));
        return found.map(|i| places[i].clone()).map(|dest| {
            Job::Send(job::Sending { dest, details: Default::default(), first: None })
        });
    }
    recipe::Recipe::parse(s).map(Job::Make)
}

/// A place by its name (or part of it), for the terminal commands.
fn find_place(name: Option<&String>) -> dest::Destination {
    let Some(name) = name.map(|n| n.to_lowercase()) else { fail(anyhow::anyhow!("which place?")) };
    let places = dest::load();
    let exact = places.iter().find(|d| d.name.to_lowercase() == name);
    match exact.or_else(|| places.iter().find(|d| d.name.to_lowercase().contains(&name))) {
        Some(d) => d.clone(),
        None => fail(anyhow::anyhow!("there's no place called {name}")),
    }
}

fn quit_when_last_window_closes(cx: &mut App) {
    cx.on_window_closed(|cx| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
}

pub fn open_studio(paths: Vec<PathBuf>, cx: &mut App) {
    // It opens at its full size if it has files, or as just the bubble; it
    // resizes itself as files come and go (see Studio::fit_window).
    let (w, h) = if paths.is_empty() { studio::COMPACT } else { studio::full_size(cx) };
    let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some("medipulator".into()),
            window_background: WindowBackgroundAppearance::Transparent,
            window_decorations: Some(WindowDecorations::Client),
            titlebar: None,
            ..Default::default()
        },
        |window, cx| cx.new(|cx| studio::Studio::new(paths, window, cx)),
    )
    .expect("couldn't open the studio window");
}

fn open_mini(paths: Vec<PathBuf>, action: Job, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(mini::SIZE.0), px(mini::SIZE.1)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some("medipulator-bubble".into()),
            window_background: WindowBackgroundAppearance::Transparent,
            window_decorations: Some(WindowDecorations::Client),
            focus: false,
            ..Default::default()
        },
        |_, cx| cx.new(|cx| mini::Mini::new(paths, action, cx)),
    )
    .expect("couldn't open the bubble");
}

pub fn notify(title: &str, body: &str) {
    platform::notify(title, body);
}

fn fail(e: anyhow::Error) -> ! {
    eprintln!("medipulator: {e:#}");
    std::process::exit(1);
}
