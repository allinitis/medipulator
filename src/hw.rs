//! Encoding on the graphics card, where there is one that works.
//!
//! On this machine (Ryzen + RTX 3050) the whole job on the card (decode,
//! scale, encode) is about five times faster than x264 at the same look.
//! The Radeon's VAAPI can't encode here (Fedora's Mesa leaves H.264/HEVC
//! encoding out), and isn't tried. Each encode walks down its routes until
//! one works, so a card or a file the card can't handle costs a retry, never
//! a failure.

use std::process::{Command, Stdio};
use std::sync::OnceLock;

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

/// Starts the check early, so the first encode doesn't wait on it.
pub fn warm_up() {
    std::thread::spawn(nvenc);
}

/// An ffmpeg command; `low`: at low priority (background work that mustn't
/// starve playback).
pub fn ffmpeg(low: bool) -> Command {
    crate::platform::tool_low("ffmpeg", low)
}
