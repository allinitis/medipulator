//! Watching a video inside the window.
//!
//! * `Proxy`: the whole video, small and at a low frame rate, decoded once in
//!   the background and kept in memory, so scrubbing shows a frame at once.
//! * `Player`: real playback from a point: ffmpeg decodes pictures (at the
//!   size they're shown) and sound into pipes; the sound plays through cpal
//!   and its clock paces the pictures.

use std::collections::VecDeque;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use anyhow::{Context as _, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::frames::Picture;
use crate::media::{Kind, Media};

/// Fits `aw` × `ah` inside `w` × `h`, in even numbers (for ffmpeg).
pub fn fit(aw: u32, ah: u32, w: f32, h: f32) -> (usize, usize) {
    let aspect = aw.max(1) as f32 / ah.max(1) as f32;
    let (mut fw, mut fh) = (w, w / aspect);
    if fh > h {
        fh = h;
        fw = h * aspect;
    }
    ((fw as usize / 2 * 2).max(2), (fh as usize / 2 * 2).max(2))
}

// ------------------------------------------------------------------ proxy

/// At most this many frames are kept (about 200 MB at the size below).
const PROXY_FRAMES: f64 = 480.0;
const PROXY_BOX: (f32, f32) = (512.0, 288.0);

pub struct Proxy {
    pub fps: f64,
    pub frames: Mutex<Vec<Arc<Picture>>>,
    stop: AtomicBool,
}

impl Proxy {
    /// Starts decoding `input` in the background.
    pub fn start(input: PathBuf, width: u32, height: u32, duration: f64, rotated: bool) -> Arc<Self> {
        let fps = (PROXY_FRAMES / duration.max(0.1)).clamp(0.5, 30.0);
        let proxy = Arc::new(Self { fps, frames: Mutex::new(Vec::new()), stop: AtomicBool::new(false) });
        let (w, h) = fit(width, height, PROXY_BOX.0, PROXY_BOX.1);
        let p = proxy.clone();
        let card = crate::hw::nvenc() && !rotated;
        std::thread::spawn(move || {
            // In the background, gently: playback and the sound come first.
            let decoder = Decoder { input, from: None, fps, w, h, low: true };
            let child = Arc::new(Mutex::new(None));
            decoder.read(card, &child, &|| p.stop.load(Ordering::Relaxed), |rgb| {
                p.frames.lock().unwrap().push(Arc::new(Picture { w, h, rgb }));
                true
            });
            if let Some(mut c) = child.lock().unwrap().take() {
                c.kill().ok();
                c.wait().ok();
            }
        });
        proxy
    }

    /// The frame nearest `t`, if it's been decoded yet.
    pub fn at(&self, t: f64) -> Option<Arc<Picture>> {
        let frames = self.frames.lock().unwrap();
        let i = (t * self.fps).floor().max(0.0) as usize;
        frames.get(i).cloned()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

// ---------------------------------------------------------------- decoding

/// Pictures out of a video, as raw RGB, `w` × `h`, `fps` a second.
struct Decoder {
    input: PathBuf,
    from: Option<f64>,
    fps: f64,
    w: usize,
    h: usize,
    /// Background work: at low priority.
    low: bool,
}

impl Decoder {
    /// On the card: decoded and shrunk there (an 8K frame never touches the
    /// processor). Otherwise ffmpeg's own choice.
    fn spawn(&self, card: bool) -> Result<Child> {
        let (w, h, fps) = (self.w, self.h, self.fps);
        let mut cmd = crate::hw::ffmpeg(self.low);
        cmd.args(["-hide_banner", "-nostdin", "-loglevel", "error"]);
        if card {
            cmd.args(["-hwaccel", "cuda", "-hwaccel_output_format", "cuda"]);
        } else {
            cmd.args(["-hwaccel", "auto"]);
        }
        if let Some(from) = self.from {
            cmd.args(["-ss", &format!("{from:.3}")]);
        }
        let vf = if card {
            format!("fps={fps:.4},scale_cuda={w}:{h}:format=nv12,hwdownload,format=nv12")
        } else {
            format!("fps={fps:.4},scale={w}:{h}:flags=fast_bilinear")
        };
        cmd.arg("-i")
            .arg(&self.input)
            .args(["-an", "-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("couldn't run ffmpeg")
    }

    /// Reads pictures until `stopped`, the end, or `each` says no more. If
    /// the card gives nothing at all, starts again without it. The running
    /// ffmpeg is kept in `child`, so it can be killed from outside.
    fn read(
        &self,
        card: bool,
        child: &Arc<Mutex<Option<Child>>>,
        stopped: &dyn Fn() -> bool,
        mut each: impl FnMut(Vec<u8>) -> bool,
    ) {
        let mut buf = vec![0u8; self.w * self.h * 3];
        for card in if card { vec![true, false] } else { vec![false] } {
            let Ok(mut c) = self.spawn(card) else { continue };
            let mut out = c.stdout.take().unwrap();
            if let Some(mut old) = child.lock().unwrap().replace(c) {
                old.kill().ok();
                old.wait().ok();
            }
            let mut n = 0;
            while !stopped() && out.read_exact(&mut buf).is_ok() {
                n += 1;
                if !each(buf.clone()) {
                    return;
                }
            }
            if n > 0 || stopped() {
                return;
            }
            if card {
                eprintln!("medipulator: the graphics card couldn't decode this; using the processor");
            }
        }
    }
}

// ----------------------------------------------------------------- player

/// Pictures are paced at this rate (ffmpeg repeats or drops to match).
const FPS: f64 = 30.0;

struct Audio {
    /// Samples waiting to be played, interleaved.
    queue: Mutex<VecDeque<f32>>,
    /// Frames (samples per channel) actually played.
    played: AtomicU64,
    /// The decoder has finished.
    ended: AtomicBool,
    /// For debugging: callbacks, samples asked for, times found empty.
    pub calls: AtomicU64,
    pub asked: AtomicU64,
    pub starved: AtomicU64,
    /// When `played` last moved (µs since `epoch`), to smooth the clock
    /// between the device's requests.
    moved_us: AtomicU64,
    epoch: Instant,
    /// What's being heard (after the sound actions), left and right: the
    /// highest peak since last read, and the mean square of the last
    /// moment, as f32 bits.
    peak: [std::sync::atomic::AtomicU32; 2],
    power: [std::sync::atomic::AtomicU32; 2],
}

pub struct Player {
    from: f64,
    pictures: Receiver<(u64, Ready)>,
    /// The next picture, already read but not yet due.
    next: Option<(u64, Ready)>,
    children: Vec<Arc<Mutex<Option<Child>>>>,
    stop: Arc<AtomicBool>,
    audio: Option<(Arc<Audio>, cpal::Stream, u32)>,
    started: Instant,
    /// The filter the sound is decoded through (Clean up), if any: changing
    /// it means starting again from where it is.
    pub decode_filter: Option<String>,
    /// How fast it plays (Speed): the clock runs this many seconds of the
    /// file a second.
    pub speed: f64,
    /// How the pictures are shown (the picture actions): the decoding
    /// thread draws each one this way, so playing never waits on it.
    pub style: Arc<Mutex<crate::frames::Styling>>,
}

/// A picture made ready off the main thread: as decoded, and drawn.
pub struct Ready {
    pub raw: Arc<Picture>,
    pub image: Arc<gpui::RenderImage>,
    pub style: crate::frames::Styling,
}

impl Player {
    /// Plays `m` from `from` seconds, pictures `w` × `h` (if it has any);
    /// the sound decoded through `decode_filter`, then through `live`'s
    /// effects as it plays.
    pub fn start(
        m: &Media,
        from: f64,
        w: usize,
        h: usize,
        live: Arc<crate::sound::Live>,
        decode_filter: Option<String>,
        speed: f64,
        style: crate::frames::Styling,
    ) -> Result<Self> {
        let (input, has_audio) = (m.path.as_path(), m.has_audio);
        let stop = Arc::new(AtomicBool::new(false));
        let mut children = Vec::new();
        // A few pictures ahead, no more: the reader waits when it's full.
        let (tx, pictures): (SyncSender<(u64, Ready)>, _) = sync_channel(6);
        let style = Arc::new(Mutex::new(style));
        if m.kind == Kind::Video {
            let style = style.clone();
            let card = crate::hw::nvenc() && !m.rotated;
            let decoder = Decoder { input: m.path.clone(), from: Some(from), fps: FPS, w, h, low: false };
            let child = Arc::new(Mutex::new(None));
            children.push(child.clone());
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut n = 0;
                decoder.read(card, &child, &|| stop.load(Ordering::Relaxed), |rgb| {
                    let raw = Arc::new(Picture { w, h, rgb });
                    let style = *style.lock().unwrap();
                    let image = raw.render_styled(&style);
                    let ok = tx.send((n, Ready { raw, image, style })).is_ok();
                    n += 1;
                    ok
                });
            });
        }

        let audio = if has_audio {
            // Faster or slower, the voices keeping their pitch.
            let mut filters: Vec<String> = decode_filter.iter().cloned().collect();
            if speed != 1.0 {
                filters.push(crate::recipe::atempo(speed));
            }
            let filter = (!filters.is_empty()).then(|| filters.join(","));
            match start_audio(input, from, &stop, live, filter.as_deref(), speed) {
                Ok((audio, stream, rate, child)) => {
                    children.push(Arc::new(Mutex::new(Some(child))));
                    Some((audio, stream, rate))
                }
                Err(e) => {
                    eprintln!("medipulator: no sound: {e:#}");
                    None
                }
            }
        } else {
            None
        };
        Ok(Self { from, pictures, next: None, children, stop, audio, started: Instant::now(), decode_filter, speed, style })
    }

    /// Where playback is, in seconds into the file. The sound is the clock;
    /// without sound, the wall clock.
    pub fn audio_stats(&self) -> Option<(u64, u64, u64, usize)> {
        let (a, _, _) = self.audio.as_ref()?;
        let o = Ordering::Relaxed;
        Some((a.calls.load(o), a.asked.load(o), a.starved.load(o), a.queue.lock().unwrap().len()))
    }

    /// The meter: for left and right, (the highest peak since last asked,
    /// the level of the last moment), both 0..1 (1 = full scale). None
    /// without sound.
    pub fn meter(&self) -> Option<[(f32, f32); 2]> {
        let (a, _, _) = self.audio.as_ref()?;
        Some(std::array::from_fn(|c| {
            let peak = f32::from_bits(a.peak[c].swap(0, Ordering::Relaxed));
            let power = f32::from_bits(a.power[c].load(Ordering::Relaxed));
            (peak, power.sqrt())
        }))
    }

    pub fn position(&self) -> f64 {
        match &self.audio {
            Some((audio, _, rate)) => {
                let played = audio.played.load(Ordering::Relaxed);
                if played == 0 {
                    return self.from;
                }
                // Between requests the clock would stand still, then jump:
                // run it on, by at most one request's worth (~21 ms).
                let since = audio.epoch.elapsed().as_micros() as u64 - audio.moved_us.load(Ordering::Relaxed);
                let between = (since as f64 / 1e6).min(0.05);
                self.from + (played as f64 / *rate as f64 + between) * self.speed
            }
            None => self.from + self.started.elapsed().as_secs_f64() * self.speed,
        }
    }

    /// The newest picture that's due, if there's a new one: (its time, it).
    /// Pictures that fell behind are skipped.
    pub fn picture(&mut self) -> Option<(f64, Ready)> {
        let now = self.position();
        let mut due = None;
        loop {
            let next = match self.next.take() {
                Some(n) => n,
                None => match self.pictures.try_recv() {
                    Ok(n) => n,
                    Err(_) => break,
                },
            };
            let t = self.from + next.0 as f64 / FPS;
            if t <= now + 0.5 / FPS {
                due = Some((t, next.1));
            } else {
                self.next = Some(next);
                break;
            }
        }
        due
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for child in &self.children {
            if let Some(mut c) = child.lock().ok().and_then(|mut c| c.take()) {
                c.kill().ok();
                c.wait().ok();
            }
        }
    }
}

type AudioParts = (Arc<Audio>, cpal::Stream, u32, Child);

fn start_audio(
    input: &Path,
    from: f64,
    stop: &Arc<AtomicBool>,
    live: Arc<crate::sound::Live>,
    decode_filter: Option<&str>,
    speed: f64,
) -> Result<AudioParts> {
    let device = cpal::default_host().default_output_device().ok_or_else(|| anyhow!("no audio output device"))?;
    let config = device.default_output_config().context("reading the output config")?;
    let rate = config.sample_rate();
    let channels = config.channels() as usize;

    // ffmpeg does the resampling and the channel layout.
    let mut child = crate::platform::tool("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-loglevel", "error"])
        .args(["-ss", &format!("{from:.3}"), "-i"])
        .arg(input)
        .args(["-vn"])
        .args(decode_filter.map(|f| ["-af", f]).into_iter().flatten())
        .args(["-ac", &channels.to_string(), "-ar", &rate.to_string()])
        .args(["-f", "f32le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("couldn't run ffmpeg")?;
    let mut out = child.stdout.take().unwrap();
    let audio = Arc::new(Audio { queue: Mutex::new(VecDeque::new()), played: AtomicU64::new(0), ended: AtomicBool::new(false), calls: AtomicU64::new(0), asked: AtomicU64::new(0), starved: AtomicU64::new(0), moved_us: AtomicU64::new(0), epoch: Instant::now(), peak: Default::default(), power: Default::default() });
    {
        let audio = audio.clone();
        let stop = stop.clone();
        // Keeps about a second queued, so a busy moment can't starve it.
        let ahead = rate as usize * channels;
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 4096 * 4];
            while !stop.load(Ordering::Relaxed) {
                if audio.queue.lock().unwrap().len() > ahead {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    continue;
                }
                match out.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let n = n / 4 * 4;
                        let mut q = audio.queue.lock().unwrap();
                        q.extend(buf[..n].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])));
                    }
                }
            }
            audio.ended.store(true, Ordering::Relaxed);
        });
    }
    let format = config.sample_format();
    let mut config: cpal::StreamConfig = config.into();
    // The default buffer (tiny, through PipeWire's ALSA plugin) underruns
    // constantly: sound at a quarter speed, full of clicks. ~40 ms is safe.
    let frames = std::env::var("MEDIPULATOR_AUDIO_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(1024);
    let make = |config: cpal::StreamConfig| match format {
        SampleFormat::F32 => build::<f32>(&device, config, channels, audio.clone(), live.clone(), rate, from, speed),
        SampleFormat::I16 => build::<i16>(&device, config, channels, audio.clone(), live.clone(), rate, from, speed),
        SampleFormat::I32 => build::<i32>(&device, config, channels, audio.clone(), live.clone(), rate, from, speed),
        other => Err(anyhow!("unsupported output sample format {other}")),
    };
    let default = config.clone();
    config.buffer_size = cpal::BufferSize::Fixed(frames);
    // A device that won't take that size gets its own.
    let stream = make(config).or_else(|_| make(default))?;
    stream.play()?;
    Ok((audio, stream, rate, child))
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    channels: usize,
    audio: Arc<Audio>,
    live: Arc<crate::sound::Live>,
    rate: u32,
    from: f64,
    speed: f64,
) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let mut dsp = crate::sound::Dsp::new(channels, rate, from, speed);
    let mut one = vec![0.0f32; channels];
    Ok(device.build_output_stream(
        config,
        move |data: &mut [T], _: &_| {
            dsp.refresh(&live);
            let mut q = audio.queue.lock().unwrap();
            let mut frames = 0u64;
            let mut peak = [0.0f32; 2];
            let mut sq = [0.0f32; 2];
            let mut heard = 0u32;
            audio.calls.fetch_add(1, Ordering::Relaxed);
            audio.asked.fetch_add(data.len() as u64, Ordering::Relaxed);
            if q.len() < data.len() {
                audio.starved.fetch_add(1, Ordering::Relaxed);
            }
            let gain = if std::env::var_os("MEDIPULATOR_MUTE").is_some() { 0.0 } else { 1.0 };
            for frame in data.chunks_mut(channels) {
                if q.len() < channels {
                    // Nothing decoded yet (or the end): silence. Once the
                    // sound has ended, the clock keeps going so the picture
                    // can finish.
                    frame.fill(T::from_sample(0.0));
                    if audio.ended.load(Ordering::Relaxed) {
                        frames += 1;
                    }
                    continue;
                }
                for v in one.iter_mut() {
                    *v = q.pop_front().unwrap_or(0.0);
                }
                // The sound actions, live.
                dsp.frame(&mut one);
                for (c, v) in one.iter().enumerate() {
                    let c = c.min(1);
                    peak[c] = peak[c].max(v.abs());
                    sq[c] += v * v;
                }
                if channels == 1 {
                    peak[1] = peak[0];
                    sq[1] = sq[0];
                }
                heard += 1;
                for (s, v) in frame.iter_mut().zip(&one) {
                    *s = T::from_sample(v * gain);
                }
                frames += 1;
            }
            if heard > 0 {
                for c in 0..2 {
                    // Peaks only rise until read (fetch_max on the bits of a
                    // positive float keeps the larger).
                    audio.peak[c].fetch_max(peak[c].to_bits(), Ordering::Relaxed);
                    audio.power[c].store((sq[c] / heard as f32).to_bits(), Ordering::Relaxed);
                }
            }
            if frames > 0 {
                audio.moved_us.store(audio.epoch.elapsed().as_micros() as u64, Ordering::Relaxed);
            }
            audio.played.fetch_add(frames, Ordering::Relaxed);
        },
        |err| eprintln!("medipulator: sound output: {err}"),
        None,
    )?)
}

/// For debugging: what the sound device says it wants.
pub fn audio_info() {
    let host = cpal::default_host();
    println!("host: {:?}", host.id());
    if let Some(d) = host.default_output_device() {
        println!("device: {:?}", d.description().map(|d| d.name().to_string()));
        println!("default config: {:?}", d.default_output_config());
    }
}
