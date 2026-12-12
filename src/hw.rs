//! Encoding on the graphics card, where there is one that works.
//!
//! On this machine (Ryzen + RTX 3050) the whole job on the card (decode,
//! scale, encode) is about five times faster than x264 at the same look.
//! The Radeon's VAAPI can't encode here (Fedora's Mesa leaves H.264/HEVC
//! encoding out), and isn't tried. Each encode walks down its routes until
//! one works, so a card or a file the card can't handle costs a retry, never
//! a failure.

use std::process::{Command, Stdio};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, OnceLock};

use crate::media::Media;

/// How a video gets made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Everything on the card: CUDA decode, scale_cuda, NVENC.
    Card,
    /// Decoded by the card if it can, filtered by the processor (rotation,
    /// odd formats), encoded by the card.
    CardEncode,
    /// x264 / x265.
    Software,
}

impl Route {
    pub fn label(self) -> &'static str {
        match self {
            Route::Card | Route::CardEncode => "graphics card",
            Route::Software => "processor",
        }
    }

    /// Options before `-i`.
    pub fn input_args(self) -> Vec<String> {
        let s = |v: &[&str]| v.iter().map(|a| a.to_string()).collect();
        match self {
            Route::Card => s(&["-hwaccel", "cuda", "-hwaccel_output_format", "cuda"]),
            Route::CardEncode => s(&["-hwaccel", "cuda"]),
            Route::Software => Vec::new(),
        }
    }

    pub fn on_card(self) -> bool {
        self != Route::Software
    }
}

/// Whether NVENC works here: tried once, on a tiny made-up picture.
/// MEDIPULATOR_HW=0 turns the card off.
pub fn nvenc() -> bool {
    static WORKS: OnceLock<bool> = OnceLock::new();
    *WORKS.get_or_init(|| {
        if std::env::var("MEDIPULATOR_HW").is_ok_and(|v| v == "0") {
            return false;
        }
        crate::platform::tool("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-f", "lavfi", "-i"])
            .arg("testsrc=size=640x360:rate=10:duration=0.3")
            .args(["-vf", "format=nv12,hwupload_cuda,scale_cuda=320:180:format=nv12", "-c:v", "h264_nvenc", "-f", "null", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

/// The routes to try for this file, best first.
pub fn routes(m: &Media) -> Vec<Route> {
    if !nvenc() {
        return vec![Route::Software];
    }
    if m.rotated {
        // The card's frames skip ffmpeg's automatic turning upright.
        vec![Route::CardEncode, Route::Software]
    } else {
        vec![Route::Card, Route::CardEncode, Route::Software]
    }
}

/// Starts the checks early, so the first encode doesn't wait on them.
pub fn warm_up() {
    std::thread::spawn(nvenc);
    std::thread::spawn(|| has_filter("volume"));
}

/// Whether this ffmpeg has the filter `name` (asked once).
pub fn has_filter(name: &str) -> bool {
    static FILTERS: OnceLock<Vec<String>> = OnceLock::new();
    let list = FILTERS.get_or_init(|| {
        let out = crate::platform::tool("ffmpeg").args(["-hide_banner", "-filters"]).stdin(Stdio::null()).output();
        let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        text.lines().filter_map(|l| l.split_whitespace().nth(1)).map(str::to_owned).collect()
    });
    // Not knowing (no list at all): assume it's there; ffmpeg will say.
    list.is_empty() || list.iter().any(|f| f == name)
}

/// Whether the filter `filter` has the option `option` (asked once per
/// filter).
pub fn filter_has(filter: &str, option: &str) -> bool {
    static HELP: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);
    let mut help = HELP.lock().unwrap();
    let text = help.entry(filter.to_string()).or_insert_with(|| {
        let out = crate::platform::tool("ffmpeg")
            .args(["-hide_banner", "-h", &format!("filter={filter}")])
            .stdin(Stdio::null())
            .output();
        out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
    });
    text.split_whitespace().any(|w| w == option)
}

/// An ffmpeg command; `low`: at low priority (background work that mustn't
/// starve playback).
pub fn ffmpeg(low: bool) -> Command {
    crate::platform::tool_low("ffmpeg", low)
}
