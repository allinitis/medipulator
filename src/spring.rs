//! Springs: motion with momentum. A value chases its target with a velocity
//! of its own, so it starts gently, may overshoot a little, and a change of
//! mind mid-way bends the path instead of reversing it at once.
//!
//! Tuned as a `Feel`: `response` (seconds, about the settle time) and
//! `damping` (1 = critically damped, no overshoot; below 1 overshoots).
//! Integrated with semi-implicit Euler on fixed 1/240 s substeps, so a slow
//! frame (dt up to 0.1 s) stays stable.

use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel {
    pub response: f32,
    pub damping: f32,
}

/// Calm and even: the panel opening, the bubble's size.
pub const GENTLE: Feel = Feel { response: 0.45, damping: 1.0 };
/// The panel folding away: a touch quicker than it opened.
pub const FOLD: Feel = Feel { response: 0.32, damping: 1.0 };
/// Quick, with the faintest overshoot: the theatre.
pub const SNAPPY: Feel = Feel { response: 0.25, damping: 0.85 };
/// Soft overshoot: hover and selection.
pub const WOBBLY: Feel = Feel { response: 0.5, damping: 0.6 };

/// Reduced motion: everything settles in about 80 ms, without overshoot.
const REDUCED_FEEL: Feel = Feel { response: 0.08, damping: 1.0 };

static REDUCED: AtomicBool = AtomicBool::new(false);

/// Whether motion is reduced (GNOME's "Animations" off, or
/// MEDIPULATOR_MOTION=reduced).
pub fn reduced() -> bool {
    REDUCED.load(Ordering::Relaxed)
}

fn set_reduced(on: bool) {
    REDUCED.store(on, Ordering::Relaxed);
}

impl Feel {
    /// As it applies now (reduced motion overrides every feel).
    fn now(self) -> Feel {
        if reduced() { REDUCED_FEEL } else { self }
    }
}

const STEP: f32 = 1.0 / 240.0;

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    /// How close counts as there (in the value's own units).
    precision: f32,
}

impl Spring {
    /// At rest at `v`, settling to within 0.002 (for 0..1 values).
    pub fn new(v: f32) -> Self {
        Spring { value: v, velocity: 0.0, target: v, precision: 0.002 }
    }

    /// At rest at `v`, for pixels (settles to within 0.1 px).
    pub fn px(v: f32) -> Self {
        Spring { precision: 0.1, ..Spring::new(v) }
    }

    /// For seconds on a timeline (settles to within 1 ms).
    pub fn secs(v: f32) -> Self {
        Spring { precision: 0.001, ..Spring::new(v) }
    }

    /// A new target; where it is and how fast it's going are kept.
    pub fn set_target(&mut self, t: f32) {
        self.target = t;
    }

    /// Jumps there, at rest.
    pub fn snap(&mut self, v: f32) {
        *self = Spring { value: v, velocity: 0.0, target: v, precision: self.precision };
    }

    /// Advances it by `dt` seconds.
    pub fn step(&mut self, dt: f32, feel: Feel) {
        if self.settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return;
        }
        let feel = feel.now();
        let omega = std::f32::consts::TAU / feel.response.max(0.01);
        let (k, c) = (omega * omega, 2.0 * feel.damping * omega);
        let n = (dt / STEP).ceil().max(1.0) as usize;
        let h = dt / n as f32;
        for _ in 0..n {
            let a = -k * (self.value - self.target) - c * self.velocity;
            self.velocity += a * h;
            self.value += self.velocity * h;
        }
        if self.settled() {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }

    /// Close enough and slow enough to call it there.
    pub fn settled(&self) -> bool {
        (self.value - self.target).abs() < self.precision && self.velocity.abs() < self.precision * 20.0
    }
}

/// A point on two springs.
#[derive(Clone, Copy, Debug)]
pub struct Spring2 {
    pub x: Spring,
    pub y: Spring,
}

impl Spring2 {
    pub fn px(x: f32, y: f32) -> Self {
        Spring2 { x: Spring::px(x), y: Spring::px(y) }
    }

    pub fn set_target(&mut self, x: f32, y: f32) {
        self.x.set_target(x);
        self.y.set_target(y);
    }

    pub fn step(&mut self, dt: f32, feel: Feel) {
        self.x.step(dt, feel);
        self.y.step(dt, feel);
    }

    pub fn settled(&self) -> bool {
        self.x.settled() && self.y.settled()
    }

    pub fn get(&self) -> (f32, f32) {
        (self.x.value, self.y.value)
    }
}

/// Follows the desktop's "Animations" switch (GNOME), now and as it
/// changes. MEDIPULATOR_MOTION=reduced forces reduced motion.
pub fn watch_motion_setting() {
    if std::env::var("MEDIPULATOR_MOTION").is_ok_and(|v| v == "reduced") {
        set_reduced(true);
        return;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    std::thread::spawn(|| {
        use std::io::BufRead as _;
        let key = ["org.gnome.desktop.interface", "enable-animations"];
        let read = || {
            std::process::Command::new("gsettings")
                .arg("get")
                .args(key)
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "false")
        };
        if let Some(off) = read() {
            set_reduced(off);
        }
        // "enable-animations: false" each time it changes.
        let Ok(mut child) = std::process::Command::new("gsettings")
            .arg("monitor")
            .args(key)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
        else {
            return;
        };
        if let Some(out) = child.stdout.take() {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                set_reduced(line.trim_end().ends_with("false"));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut Spring, feel: Feel, secs: f32, dt: f32) -> (f32, f32) {
        // (largest value seen, time it settled)
        let (mut max, mut settled_at, mut t) = (s.value, f32::MAX, 0.0);
        while t < secs {
            s.step(dt, feel);
            t += dt;
            max = max.max(s.value);
            if s.settled() && settled_at == f32::MAX {
                settled_at = t;
            }
        }
        (max, settled_at)
    }

    #[test]
    fn converges_exactly() {
        for feel in [GENTLE, FOLD, SNAPPY, WOBBLY] {
            let mut s = Spring::new(0.0);
            s.set_target(1.0);
            run(&mut s, feel, 3.0, 1.0 / 60.0);
            assert_eq!(s.value, 1.0, "{feel:?}");
            assert_eq!(s.velocity, 0.0);
        }
    }

    #[test]
    fn critically_damped_never_overshoots() {
        let mut s = Spring::new(0.0);
        s.set_target(1.0);
        let (max, _) = run(&mut s, GENTLE, 3.0, 1.0 / 60.0);
        assert!(max <= 1.0, "overshot to {max}");
        // …and wobbly does, a little.
        let mut s = Spring::new(0.0);
        s.set_target(1.0);
        let (max, _) = run(&mut s, WOBBLY, 3.0, 1.0 / 60.0);
        assert!(max > 1.02 && max < 1.25, "wobbly peaked at {max}");
    }

    #[test]
    fn a_change_of_mind_is_continuous() {
        let mut s = Spring::new(0.0);
        s.set_target(1.0);
        for _ in 0..8 {
            s.step(1.0 / 60.0, GENTLE);
        }
        let (v, vel) = (s.value, s.velocity);
        assert!(vel > 0.5, "moving: {vel}");
        s.set_target(0.0);
        assert_eq!((s.value, s.velocity), (v, vel));
        // One more small step: still near where it was, still moving on a
        // little before it turns back.
        s.step(1.0 / 240.0, GENTLE);
        assert!((s.value - v).abs() < 0.02 && s.value > v);
    }

    #[test]
    fn stable_with_slow_frames() {
        for feel in [GENTLE, SNAPPY, WOBBLY, REDUCED_FEEL] {
            let mut s = Spring::px(0.0);
            s.set_target(500.0);
            let (max, _) = run(&mut s, feel, 4.0, 0.1);
            assert!(max < 700.0 && s.value == 500.0, "{feel:?}: max {max}, ended {}", s.value);
        }
    }

    #[test]
    fn settles_within_one_and_a_half_responses() {
        for feel in [GENTLE, FOLD, SNAPPY] {
            let mut s = Spring::new(0.0);
            s.set_target(1.0);
            let (_, at) = run(&mut s, feel, 3.0, 1.0 / 120.0);
            assert!(at <= 1.5 * feel.response, "{feel:?} settled at {at}");
        }
    }
}
