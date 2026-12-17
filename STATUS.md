# Medipulator: project status


*Last updated: 17 December 2026: 0.3.0 released: Stems (songs split into their parts, a player page, a gallery of the songs sent to a place), sending what's just been made, and the Windows fix for flashing console windows*

A gentle front end to ffmpeg, in Rust + GPUI. The soap bubble is copied from Dictate (`src/bubble.rs`) and allowed to drift; it gained a glowing progress liquid (`Params::fill`) and a picture seen through it like a lens (`Params::inside`).

## Where things stand (17 Dec 2026)

**Released:** [v0.3.0](https://github.com/allinitis/medipulator/releases/tag/v0.3.0) is the latest (17 Dec), for Linux (x86_64), macOS (Apple silicon) and Windows. The earlier releases are 0.1.0 (11 Dec), 0.2.0, 0.2.1 and 0.2.2 (13 Dec). For 0.3.0 the macOS job first failed because GitHub found no Mac runner for 15 minutes; `gh run rerun --failed` built it.

**Updating:**
- From 0.2.0 on, copies update themselves (`src/update.rs`, "Updates from inside the app" below).
- 0.2.0 → 0.2.1 was proven for real on the user's second Linux machine: the chip appeared, it downloaded, and it restarted.
- Mac and Windows updating is still unproven.
- Copies on 0.1.0 need reinstalling by hand once.

**The app now:**
- **As** (what it becomes): Good and small, WhatsApp, Email, Discord, Instagram, YouTube, Archive, MP4 (as is), Just the sound (MP3, WAV, FLAC), Stems (4 parts, 4 · finest, 6 parts, voice + band), Join, Web loop, WebP. **Also** adds side files: .srt, .txt, .mp3.
- **With, for sound:**
  - Normalise, Level voices, Clean up, Remove hum, Repair clipping (offered only when a file really clipped), De-ess, Both ears (offered only for one-sided files), EQ.
  - All heard live while playing.
  - A VU meter, and the bubble flashing red on overs. Caught peaks turn green.
- **With, for the picture:** No pauses, Captions, Stabilise, Turn, Reframe (a draggable, resizable frame), Speed, Brighten, Colour (eight dials), Fade. All seen live in the theatre.
- **The theatre:**
  - Controls fade over video.
  - Icon buttons for Colour (G) and Sound (S).
  - A/B with C.
  - Seeking while playing carries on playing.
- **Several files:** the columns follow the file chosen in the tray, with counts like "1/3".
- **Speed:**
  - Colour work is drawn on the player's decoding thread.
  - Exports apply effects after the shrink: 5.6× faster on 4K.
  - The graphics card (NVENC, CUDA) decodes and encodes.
- **Send to:** FTP, FTPS, WebDAV and AllinGallery, with links copied. Stems folders go up as a page, with a gallery of every song in the place.

**Seen live by the user:** everything up to 0.2.1:
- the as/with screen, the sound and picture actions, the EQ and meter;
- the Colour dials and icon buttons, Compare quality;
- the update chip;
- the per-file columns.

**Not yet confirmed:**
- 0.2.2's green caught marks, De-ess and Repair clipping on screen, and seeking while playing.
- Stems in the app itself (see "Stems" below).
- The Windows console-window fix (df463bf) on a real PC.

**Making a release:**
1. Bump `version` in Cargo.toml and commit.
2. Push `main`, then a `vX.Y.Z` tag.
3. GitHub builds all three, signs each package and writes `version.txt`, then makes a draft (about 10 minutes).
4. Download the draft. `medipulator verify FILE` must say "signed by the release key" for all three.
5. Publish it (`gh release edit vX.Y.Z --draft=false`).

**The signing key:**
- The private half is at `~/.config/medipulator-release/signing-key` and in the repository secret `MEDIPULATOR_SIGNING_KEY`.
- Losing it strands every installed copy's updater. Keep a backup.

**The README:**
- Rewritten 13 Dec around as/with, with six new screenshots in `docs/screenshots/` (studio, recordings, sound, colour, compare, new-place). `theatre.jpg` is gone.
- The screenshots were taken over the user's own desktop: a translucent window, a text file and folder names show faintly behind.

**Ideas not yet built:**
- **Sound:** Remove clicks (adeclick), Even out (a compressor), one-tap EQ shapes (Voice, Warm, Air, Phone), a live spectrum behind the EQ.
- **Effects on the graphics card:** would need libplacebo or CUDA filters, which depend on each ffmpeg build.
- **Mac:** VideoToolbox encoding, files dropped on the Dock, a Finder Quick Action.
- **Windows:** a "Send to" menu entry.
- **Speech:** other languages, speaker labels, a soft subtitle track.
- **Places:** SFTP.
- **Stems:** a mixer inside the app; Demucs run natively (ONNX through `ort`, no Python); an index page listing every song in a place's stems folder.

## Agreed order (11 Dec)

1. ~~Intent presets with target sizes~~ (done) + ~~quality previews~~ (done, the user asked for them)
2. ~~Trim on a filmstrip, thumbnail in the bubble~~ (done)
3. Hardware encoding (VAAPI/NVENC/QSV all present here)
4. Subtitles / silence cutting from Dictate (parakeet, Sortformer)
5. Mac/Windows packaging once features settle (ffmpeg licence: x264/x265 builds are GPL)

## Two modes

- **Studio** (`medipulator [FILES…]`): a transparent window. Empty, it's only the bubble: click → file picker; drag → moves the window; hover → "drop · or click" and a ×. Given files, the window grows (`Studio::fit_window`) and a dark panel blooms out of the bubble (`reveal`); droplets flow out of it into two columns, **as** and **with** (see "As / with" below; this replaced **for…** / **into…** on 12 Dec). Click a droplet to choose it (its sample encode starts: size guess, "weighing…"); click it again, press the bubble, Start, or Enter to make it. **Compare quality** (or C): before/after split following the pointer; Z toggles whole frame / 100% middle crop. **Filmstrip** (one video): drag the ends to trim; "whole" resets; outputs get "(cut)". Esc steps back (compare → choice → clear → close). Clearing folds the panel away and shrinks back to the bubble.
- **Little bubble** (`medipulator run VERB FILES…`): fills, notifies, pops, quits. Click → studio; right-drag moves it.

Presets (`verbs.rs`, `Plan`): Smaller (id `shrink`: H.264 CRF 26 ≤1920), WhatsApp (CRF 28 ≤1280, 30 fps), Email (two-pass to 24 MB), Discord (two-pass to 9.5 MB), Instagram (CRF 21 ≤1920, 30 fps), YouTube (CRF 18 ≤3840), Archive (HEVC CRF 24, hvc1). Size plans pick a resolution from the bitrate (~0.08 bits/pixel/frame). Conversions: MP4 (stream copy when it can), MP3, WAV, Web loop (animated WebP), WebP.

Checked on the 20 s 1440p test clip (`target/trial/`): Email 22.7 MB, Discord 8.95 MB, all presets' codecs/sizes as intended; WhatsApp sample estimate 2 MB vs real 1.6 MB.

Samples (`job::sample`): 3 s from the middle of the trim, encoded with the *whole* file's plan (so size plans get the real bitrate), passes included; kept as a temp file while its `Arc<Sample>` lives. With several files, the first file's sample is scaled by total length.

Hidden test commands: `medipulator do VERB FILES…` (progress in the terminal), `medipulator preview VERB FILE OUTDIR` (estimate + before/after PNGs), `medipulator bubble-png OUT FILL HUE`.

## Nautilus

`~/.local/share/nautilus/scripts/Medipulator/`, one script per verb + "Open in Medipulator". Every launch rewrites them (only files with Medipulator's marker line), so new verbs appear after a rebuild. They call `target/release/medipulator`.

## GNOME extension (written, NOT installed)

`gnome-extension/medipulator@medipulator.local`: keeps the studio's centre (the bubble) still as its window grows/shrinks and keeps it on screen; puts the progress bubble bottom-right, above, on all workspaces. Without it the window grows from its top-left corner, so the bubble jumps. Installing was left to the user (auto mode refused to enable a shell extension): symlink into `~/.local/share/gnome-shell/extensions/`, log out and in, `gnome-extensions enable medipulator@medipulator.local`.

## Seen live 11 Dec ~18:30 (liked), then fixed

- Trim handles only jumped (to the middle or the end) and never dragged: the strip `occlude`s, so the root's `on_mouse_move` never fired over it. Pointer moves and releases are now window-wide listeners (`window.on_mouse_event`, registered from a canvas in `render`; `Studio::on_pointer_move`); the bubble's drag-to-move and the compare split use them too.
- Filmstrip frames took ~2 s each on an 8K HEVC phone clip: an exact seek decodes forward from the last keyframe (~5 s a frame). Thumbnails now take the keyframe itself (`-skip_frame nokey -noaccurate_seek`, ~1 s) and 6 at a time. VAAPI (the Radeon) refuses 8K HEVC; CUDA (RTX 3050, hybrid) works but saves nothing, since waking the dGPU costs about what it saves. Compare frames stay exact.

## Theatre (built 11 Dec evening, not yet seen live)

Grabbing a trim handle or clicking the filmstrip (or Space with one video loaded) opens the theatre: droplets, header and jobs fade; the video fills the window (`video_rect`); the bubble floats to the top-left corner (click it to leave); the filmstrip slides down into a full-width timeline (`theatre_strip`) with a white playhead. Near a handle (≤10 px) a press moves that end; elsewhere it scrubs. Keys: Space play/pause (loops the cut), I / O set the cut at the playhead, ←/→ ±1 s (Shift ±5), Home/End, Esc or Enter leave. Click the video to play/pause.

`player.rs`: `Proxy` decodes the whole video once at ≤512×288 and ≤480 frames (fps = 480/duration, ≤30) for instant scrubbing; before it gets there, `frames::quick` (keyframe). Resting 0.25 s → `frames::exact` (sharp, `-hwaccel auto`). `Player`: ffmpeg → rgb24 pictures at ≤1080p (fps 30) + f32 sound at the device's rate/channels → cpal; the sound's played-sample count is the clock, pictures behind it are skipped. Video frames are painted with `paint::picture` (delayed atlas freeing).

Measured on the 8K HEVC clip: playback 1600×900 first picture 1.1 s, then ~32 fps (keeps up); proxy for 7.7 s took 7.8 s. On the 1440p test clip: 0.5 s, proxy 2.3 s. Hidden: `medipulator playtest FILE SECS`.

## Waveform + full-bleed theatre (built 11 Dec ~19:30, not yet seen live)

`wave.rs`: the user asked for something "even more beautiful and futuristic" than Dictate's rail, with reference images of glowing silk ribbons, spikes, flares and particles. Built as a CPU shader like the bubble, split across up to 8 threads (~13 ms for 1600×180): 5 ribbons × 9 threads (the first of each a brighter "hero" with a little electric fizz), a white-hot spine, needles + star flares on the strongest transients only, twinkling dust, a playhead beam with a flare. Colour from the sound (violet/blue deep, cyan bright, gold/orange loud) mixed 40% with the bubble's soap-film rainbow along the time. Additive light, soft-clipped (1 − e^(−1.25x)). Outside the cut: grey ghost at 22%. `Envelope` analyses the sound once (16 kHz mono via ffmpeg; RMS, peak, zero-crossings per bin; ≤30 000 bins), filling in as it goes. Hidden: `medipulator wave-png INPUT OUT W H PLAYHEAD T` (previews in `target/trial/wave/`).

Theatre now: the window takes the video's shape (`theatre_size`, ≤1280×860, ≥720 wide) and the picture fills the panel to its rounded edges; the timeline (filmstrip + 64 px waveform) overlays the bottom over a dark gradient; the time sits top right with a dark halo (`halo_text`; gpui has no blend modes or text shadows). The bubble is drawn last (top layer, occluding), so in the corner it stays clickable.

Recordings (audio files): the same theatre: name above, a big waveform in the middle (`audio_wave_rect`) that is the timeline (handles, scrub, Space plays the cut, I/O). In the panel a 44 px waveform stands where the filmstrip would. `Player` takes `has_video`.

## Fixed 11 Dec ~19:45: drops ignored after clearing

Dropping onto the empty bubble did nothing (the bubble swelled, the drop was lost). Making the bubble's hit area `occlude` (so the corner bubble stays clickable over the video) also hid the root's `on_drop` beneath it. Every occluding element now has its own `on_drop` (bubble, droplets, timeline, ×, clear, the compact ×), except the Start/Compare pills. **Rule: anything that `occlude`s must also take drops.**

## Several files: tray, per-file cuts, Join (built 11 Dec ~20:00, not yet seen live)

The user found that with 2+ files there was no editing. Now `Studio::focus` is the chosen file; `single_timed()` means "the chosen file, if timed" (name kept). Each `Loaded` keeps its own `trim`; the chosen one's lives in `Studio::trim` and is swapped back on `focus_file`/`remove_file`. `trim_for(m)` gives any file's cut, so every action uses each file's own cut.

The tray (`tray()`, under the header, only with 2+ files) has chips with a kind-coloured dot, ✂ if trimmed, and a ×. Click a chip to focus that file. Tab / Shift+Tab cycle (also in the theatre); Ctrl+←/→ move the chosen file in the order. It shows 6 at a time, with "+n" at the ends.

**Join** (`Action::Join(Vec<(PathBuf, Trim)>)`, `job::join`): offered as the first "into" droplet when every file is a video, or every file is a recording, and there are 2+. One ffmpeg concat filter: videos are scaled/padded to the first one's frame (≤1920 long side), 30 fps, H.264 CRF 20 + AAC 192k; a part with no sound gets `anullsrc` silence. Recordings become MP3 V2 (WAV if all are WAV). The output is "<first> (joined).ext" beside the first file. Hidden: `medipulator join FILE[@START-END] …`. Tested: 2 videos (one trimmed, one silent) gave 7.0 s at 1080p; 2 MP3s gave 4.0 s.

`run_with_progress` was factored out of `job::ffmpeg`. The keyboard-focus field was renamed to `focus_handle`.

## Hardware encoding (built 11 Dec ~20:30)

`hw.rs`. NVENC is checked once at launch in the background (`warm_up`): a 640×360 test through hwupload_cuda → scale_cuda → h264_nvenc. (Smaller frames are refused by NVENC, and testsrc must be `format=nv12` before upload; both bit the first version, which silently fell back to software.) `MEDIPULATOR_HW=0` turns the card off.

Each encode walks `routes(m)` until one works:
- **Card**: CUDA decode, `scale_cuda`, NVENC.
- **CardEncode**: CUDA decode where possible, CPU filters, NVENC. Rotated files start here, because the card's frames skip autorotate; `Media::rotated` is new.
- **Software**: x264 / x265.

Failures are logged to stderr. The progress bar restarts on a retry.

Which verbs use the card (`Verb::uses_card`): Quality H.264 presets (Smaller, WhatsApp, Instagram, YouTube), MP4 re-encodes, and Join (CardEncode, then x264). Size targets (Email, Discord) and Archive (x265) stay software, because there bytes matter more than minutes. NVENC needs ~20–25% more bytes for the same SSIM. The mapping is `-cq = crf + 6`, `-preset p5 -tune hq -rc vbr -b:v 0 -spatial-aq 1 -temporal-aq 1`. The previews' samples use the same routes, so estimates match.

Measured on the 8K HEVC 7.7 s clip:

| Verb | Software | Card | Output |
|---|---|---|---|
| Smaller | 24.8 s | 4.8 s | 3.0 MB vs 2.4 MB, SSIM 0.9094 vs 0.9086 |
| WhatsApp | 23.6 s | 4.6 s | |

Rotated phone video comes out upright (1080×1920). VP8 and 10-bit HEVC went through the card; ProRes fell back to software.

The Radeon iGPU can't encode at all here: Fedora's Mesa omits H.264/HEVC VAAPI encoding (`mesa-freeworld` would add it). Mac (VideoToolbox), Intel QSV and AMD AMF are not written yet; they belong with packaging.

## Fixed 11 Dec ~21:00: playback at half/quarter speed, flanged noisy sound

The cause was starvation, not the player's logic. Running at once:
- the waveform, redrawn every frame on 8 threads (8–56 ms each);
- 8K HEVC decoded and scaled on the CPU (`-hwaccel auto` falls back when the Radeon refuses 8K; it only managed ~19 fps alone, at 25 s of CPU for 7.7 s);
- the proxy, filmstrip and envelope ffmpegs.

The audio feeder fell behind, so the cpal callback played gaps (the flange/noise), and the sample clock (which counts only real samples) ran slow.

Fixes:
- `player::Decoder` decodes and scales on the card (`-hwaccel cuda -hwaccel_output_format cuda`, `scale_cuda`, `hwdownload`) for both the Player and the Proxy, skipped for rotated files. If the card yields no picture at all, it restarts on the CPU (ProRes does this).
- Background ffmpegs (proxy, frames, envelope) run under `nice -n 12` via `hw::ffmpeg(low)`.
- The waveform is memoised (`paint::WaveMemo`): redrawn at ≤30 fps when playing or changing, ≤12 fps while drifting, on ≤4 threads.
- The audio queue is now 1 s ahead (was 0.5 s).

Result on 8K: 30 fps playback with the proxy decoding alongside; the proxy took 3.7 s (was 7.8 s).

`playtest` now runs the proxy alongside and prints the clock, silent unless `MEDIPULATOR_SOUND=1`. `Player::start(m, from, w, h)` takes the Media.

## Fixed 11 Dec ~21:20: the real cause of the 1/4-speed playback

The user said it was still 1/4 speed on every video. The actual bug was cpal's default ALSA buffer: cpal's ALSA host goes through PipeWire's ALSA plugin here, and with `BufferSize::Default` it underran constantly ("A buffer underrun or overrun occurred" ×94 in 4 s). The device asked for only ~1/4 of real time, so the sound was slow, clicky and flanged, and the sound-driven clock crawled (1.9 s per 4 s). Sound playback had never actually been heard working before this.

Fix: `BufferSize::Fixed(1024)` (~21 ms), falling back to the device default if refused. Measured: 512 underruns; 1024 and 2048 are clean; 4096 makes the clock too steppy. `MEDIPULATOR_AUDIO_FRAMES` overrides. The clock is also smoothed between callbacks (`moved_us`, ≤50 ms run-on).

Debugging aids:
- `medipulator audio-info` prints the device config.
- `playtest` prints audio stats (calls, samples asked, starved, queued).
- `MEDIPULATOR_MUTE=1` plays silence through the real device, for testing without noise.

Result: 8K and 1440p clips play 30 fps in real time with sound, with no underruns.

## Words and pauses (built 11 Dec ~22:00)

`speech.rs` and `job::speech_job`. Four new verbs in `verbs::SPEECH`, shown at the end of the "into" column and as Nautilus scripts:

| Verb | id | Output |
|---|---|---|
| No pauses | `tighten` | Video or sound with the silences cut out |
| Captioned | `captions` | Video with captions burnt in |
| Subtitles | `srt` | `.srt` beside the file, same stem, so players auto-load it |
| Transcript | `transcript` | `.txt` |

All respect the cut.

**Speech model:** Parakeet TDT 0.6B v2 (English only, as Dictate, where the user shelved other languages), via `parakeet-rs` 0.4.4 + `ort` =2.0.0-rc.15. It is found in `$MEDIPULATOR_MODELS`, `~/.local/share/medipulator/models`, then `~/Documents/PROJECTS/Dictate/models` (currently the latter: not copied, ~630 MB). Without the model only "No pauses" shows. ORT needs an explicit environment (`ort_env`), as in Dictate.
- Audio is cut into ≤24 s pieces at the quietest 20 ms in each piece's last 6 s. Quiet pieces are skipped.
- `TimestampMode::Words`; punctuation tokens are glued to the previous word.
- Speed: 168 s of speech in ~10 s on CPU (load included). CUDA for ORT is not tried.

**Captions (`speech::cues`):** ≤2 lines of ~42 characters, balanced; ≤6 s; a break at gaps >0.7 s or sentence ends (once >18 characters); linger 0.6 s, never into the next cue. Burnt-in style: Noto Sans Bold 15 (libass PlayRes), white, thin soft dark outline + shadow, MarginV 22. Scaled ≤1920, then NVENC (CardEncode) → x264.

**Pauses (`speech::keep_spans`):** 20 ms RMS in dB. Quiet line = floor (10th percentile) + 25% of the way to the speech level (90th percentile), capped at −35 dB and at least floor + 3 dB. A pause is ≥0.6 s; 0.15 s of it is kept on each side. Cutting uses split/trim/concat (not select, which breaks on VFR phone video), written to a script for `-/filter_complex`. Sound files stay their own format (`verbs::sound_extension` / `sound_codec`).

**Tested:**
- Transcript and SRT of the ElevenLabs file are accurate and well punctuated.
- A 30 s talk video: captions 10 s; tighten 30 → 26.3 s with A/V in sync; the MP3 went 168 → 154 s.

**Layout stopgap:** the "into" column can now reach ~10 options, so long columns pack to ≥46 px steps and their arc flattens. The user plans an interface rework; wait for their ideas.

**Ideas not done:** show the pauses on the waveform before cutting, with an adjustable threshold; speaker labels (Dictate's Sortformer); other languages (Dictate plans Whisper large-v3-turbo); soft subtitle track (mov_text) instead of burnt in.

## Fixes from the user's screenshots (11 Dec ~22:40)

- **Droplets overlapping** at the bottom of the "into" column: the stagger (`0.04 × index`) pushed later droplets' easing past reveal = 1, so they never arrived. The beat is now spread over the count (`0.25 × i / count`).
- **Layout bands:** `strip_top(w, h) = min(h − 200, by + RADIUS + 170)` (clear of the job list). The columns centre at by − 20, with the step from the room above the strip (44–52), and the arc flattens (ry ≥ 2.2 × half span). The action row stays at by + RADIUS + 28. The title max width is 40% of the window. FULL is now 1000×800.
- **Maximised:** the layout used `window_size` (the size asked for, stale when maximised), and the filmstrip sat off-centre across the bubble. Now `viewport` (the real size each frame) drives strip, compare and video geometry. `fit_window` does nothing while maximised or fullscreen.
- **Theatre:** the corner buttons are hidden (× overlapped the time). The video covers the window, cropping a sliver, when that loses <15% of it (maximised), clipped to the panel with `with_content_mask`; otherwise it fits.
- **"no frame at 18.0s":** a sample still running for the previous file landed after `previews.clear()` and was used for the new one. `Preview` now carries `path`; results and compare use it only for the same file.
- **Compare looked the same:** the 100% view cropped the middle of the *original* (a featureless ninth of an 8K frame). Now `frames::compare_pair`'s Actual view is 1:1 with the *result's* pixels (the original scaled to the result's size beside it), at the most detailed spot (`busiest`: 8×8 gradient energy, slight preference for the centre). Compare opens in this view by default. Also honest: size presets on short clips have generous bitrates and genuinely look close.
- **Waiting:** `Studio::waiting()` (a sample being made, compare frames loading, a job with unknown progress) makes the bubble breathe (±6% at 0.8 Hz) and swirl harder, wherever it is: the middle, the compare header, or the theatre corner.

## Stop, name, and the Nautilus reveal (11 Dec ~23:15)

- **"file locations are not supported"** when clicking a finished job: Nautilus gives scripts names *relative* to the folder it shows, so the URI came out as `file://name.mp4`. Paths are made absolute in `expand` and in `show_in_files`.
- **Stopping:** `job::spawn_named` returns a stop flag. The job thread keeps it in a thread-local, and `job::stopped()` is checked:
  - per ffmpeg progress line (the child is killed and the half-made file removed by the usual error path);
  - between routes (no fallback after a stop);
  - between speech pieces;
  - every 100 ms of an upload script.

  `Batch::stop(i)`: a waiting task never starts; a running one is flagged. Rows show "stop" until finished, and a stopped task reads "stopped" (grey). Tested with the hidden `medipulator stoptest VERB FILE SECS`: Email stopped in 0.7 s, captions in ~1.8 s; no `.part` files, no stray ffmpeg.
- **Naming the result:** a "saves as name.ext ✎" line under Start/Compare, when exactly one file fits the chosen verb. Click it: a small accent field with the stem selected (the first key typed replaces it), a caret, ←/→/Home/End, Backspace/Delete, Ctrl+V, Ctrl+A. Enter keeps it, Esc drops it, and Start also keeps what's typed. The name is stored per (verb, file) in `custom_name` and passed through `Batch::add_named` → `Verb::output_named`, which keeps the verb's extension, never overwrites ("name 2"), and turns `/` into `-`. Only the input is protected; an existing file of that name gets " 2".

## Send to: places inside the app (11 Dec ~23:59)

The user wanted the upload GTK (zenity) dialogs inside the app, plus add/edit places. **DataVault Media is dropped** (a long-paused project). Medipulator no longer lists Nautilus "Upload to…" scripts at all (`Sink` is gone). The user's script files are untouched.

- **`dest.rs`:**
  - `Destination { name, kind: AllinGallery|Ftp|Ftps|WebDav, host, user, folder, link }`, saved in `~/.config/medipulator/destinations.json`. With no file, the default is AllinGallery if `~/Documents/PROJECTS/AllinGallery/scripts/desktop/alg-upload.mjs` exists.
  - Passwords live in the keyring via `secret-tool` (attributes `application=medipulator destination=<name>`).
  - Uploads use curl: the login goes through `-K -` on stdin (never argv), `--progress-bar` is parsed for %, `--ftp-create-dirs`, FTPS = `--ssl-reqd`, WebDAV = PUT. `test()` is a list for FTP and PROPFIND Depth 0 for WebDAV.
  - Errors are translated (`friendly`).
  - This curl build has no SFTP, so it isn't offered.
  - AllinGallery runs `node alg-upload.mjs --cli --title --tags --caption FILE`, parsing `NN%` and `Link copied: URL`. "Nothing new" counts as an error ("already in AllinGallery"). If the uploader asks for a password, the job fails with advice to sign in once via its own script.
- **`job::Sending { dest, details, first: Option<(Verb, Trim)> }`:** with a verb chosen, it converts first (0–60% of progress), then uploads the result. `Update::Link` → `Task.link`, which is put on the clipboard (`cx.write_to_clipboard`); clicking the row opens the link.
- **Studio:**
  - The left column is "for", then a "send to" heading, the places, and a faint **+** (an `Entry` enum: Act, Heading, Place, AddPlace). A place's hint reads "as Discord" or "the original(s)"; ✎ on hover or right-click opens its settings.
  - **Cards** (`Card`, `card_view`; the bubble floats up as for compare):
    - Send: Title (with the guess faint), Tags, Caption.
    - Place: Kind chips (FTP/FTPS/WebDAV), Name, Server, User, Password (dots; placeholder "kept in the keyring"), Folder, Web link. Buttons: Save ↵, Test, Remove.
    - Tab/Shift+Tab move between fields, Enter submits, Esc closes. Test makes the bubble breathe, then shows ✓/✗.
    - Renaming moves the password; Remove forgets it.
  - `field.rs` is a reusable one-line text field (the name editor still has its own copy).
- **Nautilus:** "Send to <place>" per place in the Medipulator submenu (`run 'send:<name>'`, exact name match first). Refreshed on launch and on Save/Remove.
- **Tested** with throwaway servers in a temp config: WebDAV (test refused a wrong password and accepted the right one; upload landed in up/here; web link built) and a fake AllinGallery uploader (progress + link parsed). A temporary keyring entry was removed afterwards. Hidden: `medipulator placetest NAME [PASSWORD]`.
- **Not tested:** FTP/FTPS (no local server), a real AllinGallery upload, and how the cards look (no screenshots).

## Mac/Windows packaging, part 1 (11–12 Dec)

This machine can't build for Windows (no Windows Rust std) or macOS (no SDK; GPUI needs Metal), so the builds are set up for GitHub Actions. Repo: private, github.com/allinitis/medipulator (pushed 11 Dec with the user's go-ahead). **Run 48880836595 is all green:** the Linux tarball (60 MB zipped artifact), the macOS .dmg (arm64, 16 MB) and the Windows zip with ffmpeg (149 MB). They were built and packaged, but nobody has run them on a Mac or a Windows PC yet. The first run's macOS job failed only because `macos-14` was retired; it's now `macos-latest`.

- **`platform.rs`:** everything that differs between systems lives here.
  - `tool()`/`tool_low()` find ffmpeg/ffprobe beside the binary, in `bin/`, in `../Resources/bin`, or (on macOS) in Homebrew's folders, else PATH. Background work is `nice` on unix and BELOW_NORMAL on Windows, with no console flash on Windows.
  - `reveal` (FileManager1 D-Bus / `open -R` / `explorer /select,`), `open`, `notify` (notify-send / osascript / nothing on Windows), `config_dir`, `data_dir`, `home`, `NULL` (`/dev/null` or `NUL`, for two-pass encodes and curl tests), `no_ffmpeg()` (the install command for each system).
- **Keyring:** `keyring` 4.2 (v1 mode) replaced `secret-tool`. That means Secret Service on Linux, Keychain on macOS, Credential Manager on Windows. Entries are service=medipulator, username=<place name>. Tested against GNOME Keyring with the throwaway DAV server.
- **Speech model:** downloaded on first use (`speech::ensure_model`) from huggingface istupakov/parakeet-tdt-0.6b-v2-onnx (int8 + config + vocab, ~660 MB). It goes into `<data_dir>/models/parakeet-tdt-v2.part`, resumable with `curl -C -`, renamed into place when complete, and stops with the job. The listening droplets now always show; before the first download their hint reads "first time: fetches 660 MB". The downloader was tested on vocab.txt (byte-identical; hidden `fetchtest DIR`); the full model download wasn't.
- **`desktop.rs`:** `medipulator install` (and old `install-nautilus`) adds a desktop entry (validated) and a 512px icon under XDG_DATA_HOME, plus the Nautilus menu. On macOS/Windows there's no right-click menu yet: install says so and refresh does nothing. `nautilus` is compiled only on Linux.
- **Icon:** the bubble itself (`bubble::write_icon`, hidden `icon-png PATH SIDE`), calm level 0.15, transparent → `packaging/icons/medipulator.{png,ico,icns}` (ico/icns via Pillow). On Windows it's embedded by `build.rs` with `winresource`. Release builds on Windows use `windows_subsystem = "windows"`.
- **Packaging scripts:**
  - `packaging/linux/package.sh` makes a tarball (tested).
  - `packaging/macos/bundle.sh` + `Info.plist` makes an .app with an ad-hoc signature, then a .dmg; ffmpeg comes from Homebrew.
  - `packaging/windows/package.ps1` makes a zip with BtbN's GPL ffmpeg/ffprobe beside the exe.
- **`.github/workflows/build.yml`:** ubuntu-24.04, macos-latest (arm64) and windows-latest. Artifacts are uploaded; a `v*` tag makes a draft release.
- **Known gaps:**
  - No VideoToolbox route on the Mac, so the presets use x264 there (slower).
  - Files dropped on the Dock icon aren't handled (GPUI open-urls isn't wired); dropping on the window works.
  - No Windows notifications; unsigned on both systems (Gatekeeper/SmartScreen warnings).
  - macOS's curl may lack FTP, unverified.
  - BtbN ffmpeg is GPL: fine for personal use; think before public distribution.

## As / with: recipes (phase 1 of the rework, built 12 Dec, since seen live)

The user's brief: the old columns mixed outputs, content changes and side files, and `Studio::selected` was one `Verb`, so WhatsApp + no pauses + captions was impossible. Three phases, stopping after each for the user to look: **1. the recipe model and the new screen (done)**, 2. sound actions (Level voices, Normalise, Clean up, Remove hum, Both ears), 3. picture actions (Stabilise, Turn, Reframe, Speed, Brighten, Fade).

**Model (`recipe.rs`; `verbs.rs` is now only encoding helpers, `Verb` is gone):**
- `Recipe { output: Option<Output>, actions: BTreeSet<Action>, extras: BTreeSet<Extra>, trim }`.
  - Output: Good and small (was "Smaller"/`shrink`), WhatsApp, Email, Discord, Instagram, YouTube, Archive, MP4 (as is), Just the sound (MP3/WAV/FLAC, one droplet; WAV is no longer its own item), Web loop, WebP, plus Join when it applies.
  - Actions so far: No pauses (`tighten`), Captions (`captions`).
  - Extras: `.srt`, `.txt`, `.mp3` (the edited sound beside the output).
  - `output` is an Option, a small departure from the brief: None with only extras means "just the side files" (that's how the old `srt` / `transcript` verbs survive). Actions with no output make the file's own kind (MP4 for a video, its own MP3/WAV/FLAC for a recording, else MP3). So m4a/ogg/opus recordings that used to stay themselves under `tighten` now come out MP3.
- **One graph per job** (`recipe::passes`): trim (input `-ss/-t`) → cut pauses (split/trim/concat) → [picture actions, phase 3] → speed (`setpts`/chained `atempo`; wired but nothing sets it yet) → caption burn → the output's own scale/fps → encode. Sound: trim → cut → [phase 2 chain] → encode. Nothing changed → the old plain `-vf`/stream copy, so the all-on-the-card route still applies. Anything cut or drawn on skips the Card route (CardEncode → x264). A size target's bitrate comes from the *edited* length.
- **Side files from the edited timeline:** words are found once on the trimmed source, then `recipe::retime` moves them through the cuts (and the speed). A word in a cut goes; later ones move up. `.srt` is named after the main output ("clip (whatsapp, tight).srt"), so players find it.
- **Conflicts:** `Action::conflict` / `Extra::conflict` give a reason (Captions with Just the sound, anything with Join or WebP, `.mp3` beside an MP3). In the studio the item stays visible, dimmed, with the reason on hover; if it was on, it stays on and the sentence says "(no captions: …)" in amber. The job leaves it out and prints the reason on stderr; never silently.
- **Analysis cache (`job.rs`):** the pauses and the words are remembered per (file, size, cut) for the session, so a size guess and the real job share them, and the speech model runs once.
- **Estimates (`job::weigh`):** run the whole recipe, analyses included, on a slice of source that makes ~3 s of *result* around the result's middle (`Timeline::window`). `Sample::source_time` maps sample time back to the original, for Compare. A guess never downloads the speech model: without it, captions are left out of the sample (they cost few bytes). Cheap outputs (size targets, sound, MP4 copy) are worked out at once from the edited length, once the pauses are known.
- **Names:** "clip (cut) (whatsapp, tight, captioned).mp4".
- **CLI:** `medipulator do` / `run` / `preview` / `stoptest` take recipes (`whatsapp+tighten+captions+srt`); every old verb id still works (`shrink` = good). `do` prints the recipe it understood. `preview RECIPE FILE OUTDIR` now prints the weighed estimate.
- **Nautilus:** `recipe::MENU` keeps the old scripts' ids; "Smaller video" became "Good and small video", and "Sound as FLAC" is new.
- `job::Action` is now `job::Job` (`Make(Recipe)`, `Send`, `Join`); `Sending.first` is a `Recipe`.
- **Tests** (`cargo test`, the project's first): `captions_follow_the_cuts_and_the_speed` (retiming through cuts and 2× speed, and back), the window, the graph's order (cut < subtitles < scale; Email's first pass has no sound), names, and the old ids.

**Checked on the 30 s talk clip (`target/trial/speech/talk.mp4`, copies in the scratchpad):**

| Recipe | Result | Estimate |
|---|---|---|
| whatsapp+tighten+captions+srt | 1280×720, 30 → 26.35 s, captions in sync (cue 4 at 9.76 s in the result vs 11.92 s in the source), retimed .srt beside it; 8.7 s | 4 MB (real 3.8 MB) |
| email+tighten | 22.7 MB, two passes through the cut graph | 23 MB |
| whatsapp | card route as before, 4.0 MB | 4 MB |
| wav+tighten+side-mp3 | 26.3 s WAV + MP3 beside it | |
| loop+tighten, tighten (MP3 recording, 168 → 154 s), srt+txt (no output), mp4 (stream copy) | all fine | |
| flac+captions | FLAC made; "Captions left out (just the sound has nowhere to show words)" | |

**Screen (`studio.rs`):**
- **Columns:** straight, fixed slots: 36 px droplets on a 44 px step, 212 px wide; left column centred at bubble − 294 px, right at + 294 px, headings at bubble top − 46 px (`column_geometry`). Nothing depends on how many items a file gets, except which items show.
  - Each column shows at most 6 (7 if that's all there is): what's on, then the recently used (`~/.config/medipulator/recent.json`, saved on Start), then the usual favourites (Join, Good, WhatsApp, Just the sound, MP4, Email, YouTube, …). They always appear in slot order. The rest are behind a "more" droplet that opens in place ("less" closes it).
- **Droplets** are one line: the label on the left; on the right, the size guess in tabular figures (outputs) or a little switch (actions). "Just the sound" has its format chip: click it, or scroll on the droplet, to step MP3 → WAV → FLAC.
  - Each droplet has its own uneven corners and a slow ±2 px drift, seeded from its id (`Studio::seed`).
  - The hint is no longer inside the droplet: it shows under the sentence on hover. Resting on an output for 0.35 s weighs it ("weighing…", and the bubble breathes).
- Under **as**: a quieter **also** row of chips (.srt .txt .mp3). Under **with**: **send to** chips for the places, + to add one (right-click a place for its settings). The places left the left column.
- Headings at 50% white, the same height on both sides.
- **The sentence** under the bubble replaces "saves as" as the summary: "As WhatsApp, with pauses cut, captioned → ≈ 3.8 MB · + .srt". Each phrase strikes through on hover; click it to take it out. "· 2 of 3 files" when not all fit. Then the hover hint (amber for a conflict), Start / Compare quality, and the editable name, smaller.
- **Bubble:** its radius follows √(estimate / input), clamped 0.72–1.3, eased, for the hovered output or else the chosen one. With files in it, the decorative inner bubbles become one bubble per active action (`bubble::mark`, `Params::marks`), each carrying its glyph (⇥, CC). Each extra buds off the lower-left rim as a little satellite bubble with its label.
- **Compare quality** compares the whole recipe (the sample is cut and captioned like the result). It's offered for video outputs that change the picture (presets, or MP4 with an action), not for the web loop.
- Keys: Esc steps back compare → recipe → files → close; Enter starts; C compares.
- `strip_top` moved down 20 px (`min(h − 180, bubble + R + 190)`) to make room for the sentence block.
- Also fixed: the send/place card occluded without taking drops (the rule below).

**What to look at (phase 1):**
1. Open a video. Do the **as** and **with** columns sit straight and level, with the headings at the same height and readable? Is the wobble and drift pleasant or fidgety?
2. Hover the outputs: after a moment each gets a size, and the bubble grows or shrinks with it. Too much? Too little?
3. Choose WhatsApp, then turn on No pauses and Captions. The sentence should read "As WhatsApp, with pauses cut, captioned → ≈ …". Two little bubbles with ⇥ and CC appear inside the big one. Click a phrase to take it out.
4. Click .srt under "also": a satellite buds off the rim. Is lower-left the right place?
5. Choose Just the sound with Captions on: Captions dims, and the sentence says why in amber. Click its format chip or scroll on it to change MP3/WAV/FLAC.
6. Compare quality with No pauses on: before and after should show the same moment.
7. A recording: only Just the sound (and Join with two) on the left, and No pauses on the right. Is that balanced enough, or too bare?
8. Start the WhatsApp + No pauses + Captions + .srt recipe and check the result plays in sync.
9. Window sizes: at the default size, the "also" row sits just above the filmstrip. On a smaller screen the columns may now reach the filmstrip: tell me if they collide.

**Not done / to decide:** README still describes "For… / Into…" (wait until the screen is settled, then new screenshots). The "more" droplet opens downwards and could cover the filmstrip if a column ever has many items (phase 2/3 will add ~11 actions). The bubble's grow/shrink doesn't apply in the compare/card view.

## Stems (17 Dec, branch `stems`, NOT yet seen in the app)

It began as a test by hand: `Giselle Band Showreel/Sequence 01.mp3` split with Demucs through `uvx`, and a hand-made player page put up at https://ponyartgarden.com/Stem/. The user liked it and asked for it in Medipulator. Of the two ways offered, they chose A: Demucs through uv and Python. B, native ONNX through `ort`, stays an idea.

**In the studio:**
- `Output::Stems(Split)` in `recipe.rs`: one "as" pill, **Stems**, after Just the sound.
- Its chip cycles `Split` (click or scroll), like the sound format: **4 parts** (`htdemucs`), **4 · finest** (`htdemucs_ft`, a bag of 4), **6 parts** (`htdemucs_6s`, adds guitar and piano), **voice + band** (`--two-stems vocals`).
- Recipe ids: `stems`, `stems-finest`, `stems-6`, `stems-vocals`.
- It fits anything with sound that isn't a picture.
- Conflicts: Captions and the picture actions ("stems have no picture"), and the .mp3 side file.
- The size guess is the MP3s plus the WAVs.
- The hover hint says when the first use will set Demucs up, and how big that is.

**The job** (`job::stems`):
1. Encodes the sound as changed (trim, sound chain, fade) to a WAV, in a hidden `.Song (stems).part` folder.
2. `stems::ensure`: sets Demucs up if needed.
3. Splits it (85% of the bar).
4. Makes the page: MP3s at 192k with ffmpeg, `stems.json`, and `index.html` from `src/stems_player.html`.
5. Renames the folder into place as `Song (stems)` (`Song (stems) 2`… if taken).
- The job row shows notes as it goes (`Update::Note`): "setting up Demucs…", "splitting · 4 parts…", "making the page…".

**Demucs** (`src/stems.rs`):
- It lives in `~/.local/share/medipulator/demucs/` (`data_dir()`). `env/` is a Python 3.12 venv with `demucs==4.1.0` and numpy (4.1.0 forgets to require it). `env/medipulator-ready` records the build (`backend=cpu` or the CUDA one).
- uv is the first one that works from Medipulator's own copy or the PATH (`uv cache dir` must succeed: `~/.local/bin/uv` 0.10 chokes on Fedora's `/etc/uv/uv.toml`), otherwise downloaded from uv's GitHub release.
- uv runs with its own Python (`UV_PYTHON_DOWNLOADS=automatic`, `only-managed`; Fedora's system Python is 3.15, too new for PyTorch) and `UV_HTTP_TIMEOUT=120`.
- The order of attempts: what's already in uv's cache first (`--offline`), then online. With an NVIDIA card it tries the card build (`--torch-backend auto`, about 3 GB) before the processor one (`cpu`, about 600 MB). If only the processor build came, the job row says so.
- Splitting runs `python -m demucs` at low priority, reading tqdm's percentages (several bars for a bag of models). Model weights download on first use of each split.
- If the card runs out of memory (4 GB here), it splits again on the processor.
- Stop kills Demucs and removes the part folder.
- Hidden command: `medipulator stems-setup [card|processor]` builds (or rebuilds) the environment from a terminal.

**The page** (`src/stems_player.html`, filled in by `stems::page`):
- Web Audio: every track starts on the same clock, so they stay sample-locked.
- Per track: on/off, solo, a gain slider (−30 to +12 dB, double-click resets), and a waveform.
- An Original ↔ Stems switch, click to seek, loop, and keys (Space plays and pauses, 1–9 switch parts).
- Colours per part; no server code. It works opened straight from disk or from any web server.

**Sending** (`dest::send_stems`):
- A stems folder (one with `stems.json` and `index.html`) goes to `{folder}/{song-name}/`, e.g. `Stem/sequence-01/`: the MP3s, then `stems.json`, then `index.html` last. The WAVs aren't sent.
- On WebDAV, `MKCOL` makes the folders. On FTP, `--ftp-create-dirs` does.
- A folder of that name holding anything else is refused. Into a stems folder its files are written over, so sending again updates it. AllinGallery refuses stems.
- The link copied is `{web link}/{song-name}/`.

**Tried (from the command line, on Linux, on the processor):**
- `medipulator do stems` on Sequence 01 took 33 s. `stems-vocals` also worked.
- The page, served from a local WebDAV test (Apache), was driven in headless Chrome: play, mute, −6 dB, solo, A/B, seek, and stop at the end. No console errors.
- Sending: to the local WebDAV, then again (updated), a foreign folder refused and left alone, a plain folder refused.
- Tests: 24 pass (split ids, cycling, conflicts, tqdm parsing, web names).

**Not tried:**
- The studio itself: the pill, the chip, the notes in the job row.
- The card build: the network ran at about 1.6 kB/s that day. The env here was built from uv's cache as the processor build. `medipulator stems-setup card` switches it.
- 4 · finest and 6 parts (their models need downloading).
- FTP to the real server. Stopping mid-split. Mac and Windows.

**For the user's server:** an FTP place for `147.79.96.170`, user `u415970085.ponyartgarden.com`, folder `public_html/Stem`, web link `https://ponyartgarden.com/Stem`. The hand-made page at `/Stem/` itself is left as it is.

## Stems, after the user's first go (17 Dec evening, branch `stems`)

The user tried Stems in the app and it worked. Two things came of it:

**Sending what's already made** (`Studio::already_made`, used by `send_now`; for every output, not just stems):
- They chose Stems, made it, then clicked their place "Pony Stem", and the whole split ran again.
- Now a place click first looks in the job list for a finished job from the same file with exactly the same recipe (cut included) whose result is still on disk, and sends that.
- The place hint says "the Stems already made" when that will happen.
- Only this session's jobs count: the job list isn't kept between runs.

**A gallery for a place's stems** (`dest::refresh_gallery`, `src/stems_gallery.html`):
- After each stems upload, Medipulator rewrites `stems-index.json` at the top of the place's folder from what's there: every folder with a `stems.json`.
- It writes the gallery `index.html` beside it only if there's none, or the one there carries its mark (`<meta name="generator" content="medipulator-stems-gallery">`). Anyone else's page is never written over.
- If the folder can't be listed (Apache WebDAV with `DirectoryIndex` answers PROPFIND with a 405), it takes the old list plus the song just sent, and only rewrites a page it has read and seen is ours. This was found in testing: the first version took a failed listing as an empty folder and wrote over a foreign page.
- The gallery: cards with title, split, length, date, a waveform in the parts' colours, part chips, and ▶ for the original. Click the waveform to jump. It has search (`/`), Newest and A–Z, and works on a phone.
- Songs from before this have no `peaks`: the page works them out from `original.mp3` when the card comes into view.
- `stems.json` gained `seconds` and `peaks` (160 RMS steps, 0–100, from the sound that was split).
- The song page shows "← all songs" when `../stems-index.json` is there.
- New hidden commands: `send-to PLACE PATH`, `stems-gallery PLACE`.

**Web names:**
- "Song (stems) 2" now goes to the same folder as "Song (stems)", so sending again updates it.
- Other splits get their own folder: `-4-finest`, `-6-parts`, `-voice-band`.
- The user's `my-funny-valentine-2` on the server came from the old naming. Sending that song again now goes to `my-funny-valentine`.

**Live at https://ponyartgarden.com/Stem/:**
- The hand-made Sequence 01 page that was the folder's index (identical to `Giselle Band Showreel/Stems/web-player/`, checked by md5) was removed over SSH.
- Sequence 01 was split again and sent as `sequence-01`.
- The gallery lists bjornallin2-6-4, my-funny-valentine-2 and sequence-01. It was driven in headless Chrome: play, search, sort, the back link. No console errors.

Tests: 25 pass.

## Fixed 17 Dec: console windows flashing on Windows (df463bf, on main)

On a Windows PC, dozens of console windows cascaded open and shut while the app worked. Cause: `platform::tool_low` set `BELOW_NORMAL_PRIORITY_CLASS` with `creation_flags`, which replaces the flags, and so dropped the `CREATE_NO_WINDOW` that `quiet` had set. Every background ffmpeg (thumbnails, waveforms, analysis, playback) opened a console. Both flags are now set together. The join's rebuilt command (`job.rs`) is quieted too. Every other place that starts a program already was. GitHub's build passed. Not yet confirmed on a real PC.

## 0.2.2: Repair clipping, De-ess, caught peaks; seek keeps playing (13 Dec)

- **Fixes:**
  - A recording's theatre no longer fades while it plays; only a video's controls do.
  - A click or drag on the timeline (and ← →, Home, End) while playing carries on playing from there. Grabbing a trim end still pauses.
- **Caught peaks.**
  - The live limiter now matches the export: untouched up to −3 dB, rounded toward a −1.5 dB ceiling it never passes (the old one let peaks through to ~0 dB). With Normalise or Level voices on, the meter therefore stops flashing red.
  - The source's clip marks turn dim green when they're caught (`peaks_caught`).
  - The user's `Bubble Masks-30S.wav` (peaks at 0.0 dB, −16.3 LUFS, not really clipped) came out of Normalise at −16.0 LUFS with peaks at −1.5 dB.
- **Repair clipping** (`Action::Declip`, `sound::DECLIP` = adeclip).
  - It's first in the chain and brings Normalise along, in the studio (`implied`), in the job and in the size estimate, because rebuilt peaks pass full scale.
  - It's offered only when `sound::clipped` finds flat tops: astats' flat factor > 0.5 with a peak > −0.5 dB, at the file's own rate. The waveform's 16 kHz analysis smooths flat tops away, so it can't tell.
  - The check runs in the background, once per file, and only when the waveform has full-scale peaks.
  - Measured on a test sound clipped 3 dB over: distortion went from 12 dB below the sound to 32 dB below, peaks rebuilt to within 1% (1.87 vs 1.89).
  - **Limit:** clipping in MP3 or AAC isn't found, by this check or by adeclip itself (it detects 0 clipped samples there), so the action isn't offered for them. It's for WAV, FLAC and AIFF.
  - Hidden command: `clipcheck FILE…`.
- **De-ess** (`Action::DeEss`, `deesser=i=0.4`): last in the chain, after the EQ. On a test voice, the esses fell 12 dB and the ordinary highs were untouched (to 0.001 dB). It's previewed through the decode filter, like Clean up; the decode filter is now a chain (Repair, Clean up, De-ess).
- Tests: 21 pass (the limiter never reaches the over; the chain order).

**What to look at:**
- Play a recording with peaks: the red marks and arcs, then Normalise on, so they turn green and stop flashing.
- A clipped WAV, if you have one: Repair clipping should appear in the sound row.
- A voice with De-ess.
- Click around the timeline while playing.

## Updates from inside the app; 0.2.0 (13 Dec, released; proven 0.2.0 → 0.2.1 on Linux)

- **`src/update.rs`.**
  - **The check:** once every 20 h, the app reads `version.txt` from GitHub's latest release, in the background. The result is kept in `update.json` in the config folder; a failed check also waits.
  - **Never checks:**
    - with `MEDIPULATOR_UPDATES=0`;
    - in a copy run from a cargo `target` folder (the user's own builds and Nautilus scripts);
    - where its folder can't be written;
    - on a system releases aren't made for.
  - **The chip:** a newer version shows as a glowing chip at the top right, beside ×: "Update to 0.2.1". While jobs run it reads "… when the jobs finish".
  - **A click:**
    1. downloads this system's package and its `.sig`;
    2. checks an ed25519 signature over the package's SHA-256 against `PUBLIC_KEY`;
    3. swaps the app in place and restarts it.
  - **The swap on each system:**
    - Linux: the new binary must first run `--help`, then it's renamed over the old.
    - Mac: the `.app` comes from the dmg via `ditto` and is renamed in, with the old one kept until the rename succeeds.
    - Windows: the running files are renamed `.old`, the new ones copied in, and `tidy()` deletes the leftovers at the next start.
- **The signing key.**
  - Private half: `~/.config/medipulator-release/signing-key` (mode 600, outside the repo), and the repository secret `MEDIPULATOR_SIGNING_KEY`. **Back it up:** without it, future releases can't be installed by the updater.
  - Public half: in `update.rs`.
  - Hidden commands: `keygen`, `sign FILE` (refuses a key the build doesn't trust), `verify FILE`, `self-update`. Testing: `MEDIPULATOR_UPDATE_URL` (e.g. `file://` a folder) and `MEDIPULATOR_PRETEND_VERSION`.
- **Workflow.** On a tag, each job signs its package, the Linux job writes `version.txt`, and the release gets the `.sig` files and `version.txt`. A missing secret fails the release build.
- **Tested on Linux, end to end:**
  - A real 0.2.0 package, signed with the real key, served from a local folder. An installed copy pretending to be 0.1.0 updated itself: its file then matched the new build byte for byte, and it then reported itself up to date.
  - A package changed by one byte was refused ("its signature doesn't match"), with the installed copy unchanged and no leftovers.
  - The dev build never checks.
  - The window starts with an update waiting and records the check, without panicking. (The chip itself has not been seen on screen.)
  - Tests: 19 pass, including key and version tests.
- **Not tested:** the Mac and Windows swaps. They need a tester to update from 0.2.0 to the next release.
- Copies on 0.1.0 have no updater: they need installing by hand once.
- Version bumped to **0.2.0** (Cargo.toml).

## Effects on the result's pixels: 5.6× faster on 4K (13 Dec)

The user asked whether processing could use the graphics card. It already does at both ends: the card decodes (`-hwaccel cuda`) and encodes (`h264_nvenc`). During their 4K render the card was 3% busy while ffmpeg used ~5 processor cores. The filters were the cost: every effect ran on the full 3840×2160 picture, and the shrink to 1920 came last.

- **New order** (`recipe::passes`):
  - `Prepared.frame` (Reframe's crop, Turn) is applied first, on the picture's own pixels.
  - Then the output's shrink and frame rate (`output_scale`, taken out of each output's branch).
  - Then `Prepared.picture` (Stabilise, Brighten, Colour), Speed, the fades and the captions, all on the result's pixels.
  - Stabilise's first look sees the same shrunk pictures as its second.
  - Captions keep their look (ASS sizes are relative to the picture's height).
- **Measured:** 20 s of the user's 4K HEVC clip, `good+brighten+colour+tighten+stabilise+fade+normalise`.
  - Before: 552 s. After: **98 s**.
  - Same size (1920×1080), same length (16.4 s after cutting pauses), same average brightness (92.4 vs 92.3).
  - SSIM between the two is 0.959: Stabilise now measures the shake on the smaller picture, so its smoothed path differs slightly.
- **Not done:** the effects themselves on the card. That would need ffmpeg's Vulkan (libplacebo) or CUDA filters, which depend on how each tester's ffmpeg was built, and differ again on Mac and Windows.

## Icon buttons, and smooth playback with effects (13 Dec, since seen live)

- **Two icon buttons** over a video in the theatre, above the timeline's right end, with no words: **Colour** (three crossing red, green and blue lights) and **Sound** (an equaliser's bars). They're round glass, lit with a halo while their panel is open or their actions are on, and show a word and its key on hover.
  - **Colour (or G):** turns Colour on and shows the dials, or shows or hides them.
  - **Sound (or S):** opens the sound panel.
  - Only one panel at a time. Esc closes the open one first. The hint under the timeline mentions G and S.
- **Why playback stuttered with many effects:** every frame's colour work (Brighten, the dials, the turn: ~7.5 ms at 1600×900) ran on the main thread, on top of drawing the window. Now the player's decoding thread draws each picture in the current style as it decodes it (`Player::style`, `player::Ready`), a few frames ahead. The main thread only shows finished pictures. When paused, a change is still redrawn at once on the main thread (one frame). While playing, a dial's change shows within the frames already queued (≤ 6, ~0.2 s).
  - The sound effects were never the cause: they're cheap and run in the audio callback, apart from Clean up, which runs inside the sound's own ffmpeg.
- **Measured** (`playtest`, now with `MEDIPULATOR_HEAVY=1` for every colour effect plus a turn): 114 pictures in 4 s with everything on, against 113 with nothing. Full rate either way.

**What to look at:** the two buttons (hover, click, G and S). Then turn on lots of colour plus Normalise and Level voices, and play: it should stay smooth.

## Colour dials, a resizable frame, controls that fade (13 Dec, since seen live)

From the user's screenshot: Reframe's frame couldn't be reached at the top or bottom (the timeline and the clock sat over it). They also asked for controls that fade in on a mouse move and out while just watching, and "very sexy" colour controls, perhaps timer dials.

- **The frame's room:** while Reframe is on, the video springs into the clear space above the timeline (`video_area`; 64 px from the top, 40 px in at the sides), so every edge is in reach.
- **Resizing:** each corner has a glowing bead. Drag it and the frame grows or shrinks, keeping its shape, the opposite corner staying put, and never leaving the picture (`resize_frame`). The size is `frame_size` (1 = as big as fits, down to 0.15), worked back through Turn when the picture is shown turned. Dragging inside the frame still moves it, and a click still plays.
- **Controls that fade:** in the theatre the timeline, the clock, the sound panel and pill, the A/B pill, the dials, and the frame's edge, corners and label fade out 2.5 s after the pointer last moved, while playing. They stay while paused or while anything is held, and come back on any move. The frame's veils stay (they show what's kept).
- **Colour** (new action, `colour`, glyph ◍): eight dials over the video's right side, wrapping into a second column when the window is short.
  - **Each dial:** a glass disc with a timer's ticks on a 270° sweep (the gap at the bottom; a longer tick every fifth and at rest). A glowing arc in the dial's own hue runs from rest to the value, the ticks it passes light up, a bead sits at the value, and the number is in the middle.
  - **Controls:** drag up or down to turn (the whole range in ~220 px; it settles on rest as it passes); scroll to nudge; double-click to rest. Above: **☀ Auto** (Brighten on or off) and **Reset**.
  - **The dials:**

    | Dial | Range | Filter |
    |---|---|---|
    | Exposure | ±2 EV | `exposure` |
    | Brightness, Contrast (0.5–1.6), Midtones (gamma 2^±1), Saturation (0–2) | | one `eq` |
    | Warmth, Tint | | `colorchannelmixer` gains (±12% red/blue, ±8% green) |
    | Vignette | | `vignette`, lens angle up to 1.2, round the reframed picture |

  - **In the graph:** after Brighten, only the filters that moved. The command line takes `colour`/`color`/`grade` (the dials are set in the studio).
- **The preview** does the same in the same order, per pixel, split across threads; the vignette is centred on the reframed picture, as it will be made. 7.5 ms for a 1600×900 frame with everything on (Brighten, all dials, turned).
  - **Against ffmpeg** (`lookcheck`, mean difference per channel; the figure in brackets is what you'd see with no preview at all):

    | Setting | Difference | No preview |
    |---|---|---|
    | Exposure | 0.9 | 31.5 |
    | Warmth/tint | 0.4 | 7.4 |
    | Vignette | 0.4 | 33.6 |
    | Midtones | 9.3 | 27.2 |
    | Contrast with brightness | 7.4 | 7.4 |
    | Everything | 11.1 | 15.1 |

  - **Contrast** is the weak one. ffmpeg's brightness curve is modelled right (checked on the luma alone, within a level), but its colour round trip through YUV with clipping makes the colours drift by ~6 levels in strong contrast. Several models were tried; none closed it. The direction and size of every change are right.

**What to look at:**
1. Reframe on, in the theatre: the video sits above the timeline; drag each corner.
2. Play, and leave the mouse: everything but the picture (and the veils) fades; move it, and it's back.
3. Colour on: the dials. Turn them while it plays; try Auto and Reset; double-click one.
4. Make one with Colour and Reframe, and compare it with the preview.

## Live previews: Turn, Brighten, Speed (13 Dec, since seen live)

The theatre now shows the picture actions as they'll be made, playing or paused:
- **Turn and Brighten** are applied while each frame becomes an image (`Picture::render_styled`): the turn as a remapping of pixels, then Brighten's curve on the brightness with the colour around it scaled, as `eq` does. Each shown frame keeps its decoded pixels, so changing either redraws at once without decoding again. Turned sideways, the theatre (and the window, which takes the video's shape) uses the turned shape, and Reframe's frame is drawn turned: a drag moves it the way the pointer goes.
- **Brighten's look** is worked out in the background as soon as Brighten is on (`want_look`; the same key-frame pass the job uses, cached), so it applies a moment later.
- **Speed:** the player decodes the sound through `atempo` (pitch kept), its clock runs at the speed, and the pictures follow the clock. The Level voices curve steps by the speed too. Changing the speed restarts playback at the playhead.
- **Checked** with the hidden `medipulator lookcheck VIDEO` (the preview against ffmpeg's own filters on the same frame):

  | Check | Result |
  |---|---|
  | All four turns | difference 0.0 |
  | Brighten, average level | 110.4 previewed vs 108.1 made (original 95.6) |
  | Brighten, per pixel | off by 7.7 levels on average; with no preview it would be 13.6 (`eq` works in YUV before the chroma is upsampled; tried and measured, the simple curve is the closest) |
  | `playtest` with `MEDIPULATOR_SPEED`, 3 s of playing | the clock reached 2.84 s at 1×, 5.59 s at 2×, 1.43 s at 0.5×; at 2× the decoder kept up (169 pictures) |

**What to look at:** a video in the theatre, then turn on Turn (and step it), Brighten, and Speed 2×. Each should show at once, paused and playing. With Turn ↻ 90° and Reframe 9:16, the frame should be upright and drag naturally.

**Still not previewed:** Stabilise (it needs the whole clip looked at first) and Fade.

## A/B with C (13 Dec, NOT yet seen live)

The brief's last open item: Compare quality should compare the whole recipe, so Level voices can be heard as an A/B.
- **In the theatre:** C switches between the original sound and the sound as it will be made, while it plays. Live playback already runs every sound action (Level voices' curve, Normalise's lift, Clean up, Remove hum, Both ears, EQ), so no sample is needed. Switching Clean up restarts the decoder at the playhead, so there's a tiny gap.
- **In Compare quality:** Space plays the cut and C switches; the panel's hint says so. The picture side compares the sample, which is now made with the whole recipe, picture actions included (Level voices is still left out of samples: it's heard here instead).
- **The A/B pill** ("A original | B as made  C") shows which is playing, and clicking it switches too. It appears while playing whenever the recipe changes the sound: above the timeline's left end in the theatre, under the panel in Compare. Leaving both puts it back to B.
- Outside these, C still opens Compare quality.

**What to look at:** the interview with Level voices: theatre, Space, then C back and forth. The quiet voice should drop away on A.

## Phase 3: picture actions (13 Dec, since seen live)

Committed and pushed before this phase as c961256 (phases 1–2, the meter, the layout fixes); CI green on all three systems.

Six actions in the "with" column. Slot order: No pauses, Captions, Stabilise, Turn, Reframe, Speed, Brighten, Fade, then the sound ones. A recording shows only Speed and Fade of these. With "Just the sound", the picture ones are dimmed ("just the sound has no picture").

- **The graph:** cut → Stabilise → Reframe's crop → Turn → Brighten → Speed (`setpts` + chained `atempo`) → Fade → captions → the output's own scale. The crop comes *before* the turn, so the frame drawn over the video sits on the picture exactly as it plays. Turned sideways, its shape is the turned one ("9:16 once turned").
- **Inline choices** (the brief's one per action): a chip inside the droplet. The first click turns the action on; later clicks step it, and the wheel steps both ways. Turn: ↻ 90° / 180° / ↺ 90° / mirror. Reframe: 9:16 / 4:5 / 1:1 / 16:9. Speed: 0.5× / 1.5× / 2×. They're in the recipe (`PictureSettings`) and on the command line: `turn-left`, `mirror`, `reframe-4x5`, `speed-2`.
- **Stabilise:**
  - With vidstab: `vidstabdetect` in a pass of its own over the cut picture, then `vidstabtransform` (smoothing 20, static zoom to hide edges) and a light unsharp. The detect pass is part of the sample, so it counts in size guesses.
  - Without vidstab: `deshake`.
  - **Found:** this ffmpeg's vid.stab can't read back its own *binary* motion file ("Cannot parse localmotion!"). So the motion is written as text (`fileformat=ascii`) wherever that option exists; older builds only write text.
  - **Measured** on a still picture with a known handheld shake (1–3 Hz, ±40 px): mean change between frames 4.37 → 1.64, as made by the app; the same picture unshaken is 2.43 (encoder noise). Detecting took ~3.5 s for a 10 s 1080p clip.
- **Turn:** `transpose` / `hflip,vflip` / `hflip`. When the result would otherwise be a copy (MP4, nothing else changing the picture), only the rotation tag changes (`-display_rotation`, `-display_hflip`, added to the file's own rotation). The picture bytes are identical to the original. Both were checked by decoding and comparing with the real filters: difference 0.0.
- **Reframe:** the biggest frame of that shape (even sizes), at `frame_at` (0..1 across the room it has; the middle to start). Shape left on auto: 4:5 for Instagram, which suggests 4:5 or 9:16 (the hover says so, nothing is forced); 9:16 for a wide picture; square for a tall one. **In the theatre** the frame is drawn over the video: veils outside, a glowing edge, corner marks, and thirds while dragging. Drag it to move it; a press that doesn't move it still plays or pauses.
- **Speed:** the timeline's speed: captions retimed, the Level voices script and Normalise's measurement follow it. Slowing down halves the frames (no interpolation). A 10 s clip at 2× comes out 5.0 s, and at 0.5× 20.0 s.
- **Brighten** (`job::look`), worked out from the picture:
  - It reads the key frames of the cut (`-skip_frame nokey`, 320 px, `signalstats`), or 2 a second if there are fewer than 4. From them it takes the mean of each frame's average brightness (the "middle") and the mean spread between its darkest and brightest tenth, in video range mapped to 0..1.
  - **Gamma:** 60% of the way to a middle of 0.45, never below 1 (it never darkens), at most 1.45.
  - **Contrast:** 0.72 ÷ spread, between 1 and 1.15.
  - **Saturation:** 1.06 when the gamma is over 1.15.
  - All of it goes into `eq`, and the job prints the numbers. A darkened test clip went from an average of 77 to 91 (the original was 126): modest, as asked.
- **Fade:** 0.5 s in and out (a quarter of the length for very short results), on the picture (`fade`) and the sound (`afade`, after Normalise). The first frame comes out black (16 of 16–235) and the sound starts at −95 dB. Samples have no fades.
- **Combined runs that worked:**

  | Recipe | Time | Result |
  |---|---|---|
  | `whatsapp+tighten+stabilise+reframe+mirror+brighten+speed+fade+normalise` | 26 s | 606×1080, 6.2 s |
  | `email+stabilise+reframe-1x1+fade+level` (three passes) | 54 s | 1080×1080 |
  | `loop+reframe-4x5+speed-2+fade` | 1.5 s | 480×600 WebP |

- New test: `the_picture_is_steadied_cropped_turned_lit_then_sped_and_faded` (graph order, the turn tag, choices on the command line). 16 tests pass.

**What to look at:**
1. A video, then "more" on "with": the six new droplets. Click Turn's / Reframe's / Speed's chip, and scroll over the droplet.
2. Reframe on, then Space: the frame over the video. Drag it, and click it to play. Switch the shape (it re-centres). Try it with Turn ↻ 90° too.
3. Instagram + Reframe: it offers 4:5 by itself, and the hover says what Instagram suggests.
4. Make a shaky phone clip with Stabilise; a dark one with Brighten; anything with Fade.
5. MP4 (as is) + Turn on a phone video: done in a moment, and it plays turned.

**Not done:** (live previews of Turn, Brighten and Speed came next, below.) No smooth slow motion. Stabilise and Turn aren't offered when joining.

## Layout fixes and the meter (13 Dec, small hours, since seen live)

From the user's screenshot (a video plus a recording, with "more" open on "as"): the columns ran into the sentence, the filmstrip and the job list; the sentence overlapped both columns; the name line sat on the filmstrip; commas floated (" , "); labels were cut off ("Good and sma…").

- **Columns page instead of growing.** `column_room` counts the rows that fit between the headings and the filmstrip (keeping one for "also" / "send to" and one for "more"), at most 6. "more" now shows the *other* items in their place, and "back" returns. A column never grows past its room.
- **The sentence block** (sentence, hint, Start / Compare, name line) is as wide as the gap between the columns (336 px). It's anchored by its bottom to 14 px above the filmstrip, growing upwards, so it can't land on the strip. The name line is at most 300 px.
- **Commas** sit against the word before. "with" is gone: "Good and small, captioned, voices levelled, hum removed, normalised, cleaned up → ≈ 280 MB".
- **Droplets** are 228 px wide (were 212), so a label and its figures fit.

**The meter** (the user asked for a good VU meter, peaks on the waveform, and the bubble as a meter with red at its edges when it peaks):
- **What's measured:** the player measures what's *heard*, after the sound actions, in the output callback. It keeps each channel's highest peak since last read and the last moment's mean square (`Player::meter`). Checked against ffmpeg on the one-sided file: L −0.6 dB / R −51.1 dB, exactly what `astats` says (`playtest` now prints it).
- **Too loud** means over −1.5 dB, Normalise's ceiling (`OVER`).
- **In the theatre, a stereo meter** beside the timeline's right end: −48 to 0 dB, teal, then amber from −9, red from −1.5. The level falls back at ~24 dB/s, the peak line holds for 1.5 s, ticks sit at −24/−12/−6, there's a red ceiling line, and a lamp on top lights on an over.
- **The bubble:** while playing, its liveliness follows the level, and the corner bubble grows from 15 px up to 24 px with it. On an over, four red arcs flash round its rim and fade in 0.7 s.
- **On the waveform,** along its top edge: dim red ticks where the recording itself clips (its analysis now keeps the peak of either channel, not of their mix; a bin ≥ 0.985), and bright red marks where what was heard went over while playing. Those are cleared when the sound actions change, so they always show the current settings.

**What to look at:**
1. The same two files as the screenshot: "more" on "as" swaps the list in place; nothing reaches the sentence, the strip or the job list. The sentence reads cleanly between the columns.
2. Play something loud in the theatre: the meter moves, the bubble pulses, red arcs flash on overs, and red marks appear along the top of the waveform where it went over. Turn on Normalise: the overs should stop.
3. A file that clips in itself shows dim red ticks along the top before you play it.

## Phase 2b: Level voices, and the sound panel over videos (built 12 Dec, late night, since seen live)

- **Level voices** (`level.rs`; id `level`, glyph ⇅), the brief's headline sound action:
  - **Who speaks when:** NVIDIA's Sortformer diarization, through `parakeet-rs`'s `sortformer` feature (now on in Cargo.toml). The model is the one Dictate uses: found in Medipulator's models folder or in Dictate's, otherwise downloaded on the first make (~400 MB, from `altunenes/parakeet-rs` on Hugging Face) as a share of the progress bar.
  - **Each speaker's loudness** is measured over the moments only they speak, gated like R128. Speakers heard for less than 1.5 s aren't counted.
  - **The gain curve:** every 10 ms, each speaker is brought up to the loudest, capped at +24 dB. Where voices overlap it takes the lower gain; pauses take the lower gain of the turns either side, so the room isn't pumped up. 80 ms ramps.
  - **In ffmpeg:** `asetnsamples` (10 ms frames) → `asendcmd` with a script of gain changes, mapped through the cut (`Plan::commands(timeline)`) → `volume@level` → `alimiter` (0.89, `level=false`).
  - **Without the model, or with one voice:** `speechnorm`, or `dynaudnorm` if speechnorm is missing.
  - **Brings along:** Normalise always, and Clean up when the lift is above 12 dB. The sentence and the pills say so ("normalised", "cleaned up", "with Level"); the job prints the voices and their levels.
  - **Chain order now:** Clean up → Both ears → Level voices → Remove hum → EQ → Normalise.
  - **Live:** with the model present, the plan is worked out in the background when Level voices is on (`want_level_plan`). Its curve then plays in the output callback (`sound::LevelCurve`, positioned by the samples played), and Normalise's live lift is taken from the plan's target. The pill says "2 voices · up to +20 dB", "listening…", "one voice: evened out", or "fetches 400 MB when made".
  - Samples (size guesses) leave Level voices out: it costs a whole listen and hardly changes the size.
- **The test** from the brief, a hidden command: `medipulator leveltest VOICE_A VOICE_B DIR`. It builds an interview (six turns each, the second voice 20 dB down, pink room noise), levels it as a real job, and measures.

  | | Voice A | Voice B | Apart | True peak |
  |---|---|---|---|---|
  | Before | −18.0 LUFS | −38.1 LUFS | 20.1 LU | |
  | After | −15.8 LUFS | −16.0 LUFS | **0.2 LU** | **−1.5 dBTP** |

  PASS (the brief asks for 2 LU and −1 dBTP). It took 9 s, found 2 voices, and Clean up came along. Run with `~/Music/aamark-seals.wav` and the talk clip. Also checked: `mp3+level+tighten` on it keeps the levels through the cut (per-second RMS −14 to −20 dB, no 20 dB alternation).
- **Filters checked once** (`hw::has_filter`, warmed at launch). An action whose filters this ffmpeg lacks isn't offered (`Action::available`).
- **The sound panel over videos:** in the theatre, a "♪ Sound  S" pill sits above the timeline's right end. Press it or S: a dark glass panel opens above the timeline with the same pills and EQ (`desk_geometry`). × or Esc closes it; Esc again leaves the theatre.

**What to look at (2b):**
1. Open `interview.wav` from the scratchpad (`p2/`), or a real interview. Theatre → turn on Level voices: "listening…", then "2 voices · up to +20 dB". Play: the quiet voice should come up to the loud one, smoothly at the turns. The Normalise and Clean up pills light "with Level".
2. Main screen: the sentence says "…voices levelled, normalised, cleaned up".
3. A video in the theatre: "♪ Sound" (or S) opens the panel over the picture. Drag the EQ while it plays.
4. Make one, and listen for pumping in the pauses or a clipped first syllable at a turn.

## Phase 2a: sound actions and the EQ (built 12 Dec, night, since seen live)

The user asked for Normalise "and other effects" in the theatre, plus an EQ whose points can be dragged while it plays. That's the brief's phase 2 minus Level voices, so it's split: **2a (this)** is Normalise, Clean up, Remove hum, Both ears and the EQ; **2b (next)** is Level voices (speaker separation from Dictate's Sortformer, per-speaker gain, its synthetic-interview test).

- **`sound.rs`** (new):
  - The filters are the textbook "cookbook" biquads, the same maths as ffmpeg's `equalizer`, `lowshelf`, `highshelf`, `highpass` and `bandreject`. The export uses those ffmpeg filters with the same frequency, Q and gain.
  - **Proof:** `medipulator fxcheck` runs noise through a shaped EQ plus hum removal both ways. The difference is **70.8 dB below the sound**: what's heard while playing is what gets made.
  - `Live`/`Dsp` run in the player's output callback: Both ears → hum → EQ → Normalise's gain (with a ~20 ms glide) → a soft limiter. A changed setting is picked up within one callback (~20 ms) and never waited for. A dragged band keeps its filter memory, so it changes without clicks.
- **The actions** (`recipe::Action`; ids `normalise`/`normalize`, `clean`, `dehum`, `both-ears`, `eq`). Export chain, after the cut: Clean up → Both ears → Remove hum → EQ → Normalise.
  - **Normalise:** two-pass `loudnorm`. The first pass measures the *edited* sound; it's its own share of the progress bar. Targets: −14 LUFS for YouTube/Instagram, −23 for Archive, −16 otherwise; true peak −1.5. Samples use one pass. Live, it's a gain from the envelope's estimate (gated like R128, but not K-weighted) plus the soft limiter.
  - **Clean up:** `afftdn=nr=12:nf=-50:tn=1`, or `arnndn` if `~/.local/share/medipulator/rnnoise.rnnn` exists. Live it's in the *decoder*, so switching it on or off restarts the sound from where it is (a tiny gap).
  - **Remove hum:** high-pass at 80 Hz plus notches at the 2nd to 4th overtones. 50 or 60 Hz is found from the sound (Goertzel on 0.2 s blocks while the envelope is read); the "50 Hz" chip on the pill switches it.
  - **Both ears:** offered only when one side is 10 dB quieter or silent (found while reading the envelope, which now reads stereo); `pan` copies the good side.
  - **EQ:** five bands (low shelf 90 Hz, peaks 300 / 1.2 k / 4 kHz, high shelf 10 kHz), ±15 dB. It's in the "with" column only once the curve isn't flat. Its settings travel in `Recipe.sound` (`SoundSettings`: eq, mains, ear), not on the command line.
  - **Conflicts:** a web loop has no sound. A plain MP4 with its sound changed still copies the picture and re-makes the sound.
- **The theatre, for a recording:**
  - The waveform is a bit smaller (`audio_wave_rect`). Under it is a row of pills (Normalise −16 LUFS, Clean up, Remove hum 50 Hz, Both ears if offered, EQ).
  - Under that is the EQ (`sound_desk`, `eq_rect`): faint grid lines at 100 Hz, 1 kHz and 10 kHz and at 0 dB. Each band's hump is filled in its own neon colour, and the whole curve is a glowing line drawn with GPUI paths.
  - The points: drag one (that turns the EQ on); it snaps to flat near the 0 dB line. Scroll on a point for a wider or narrower band, double-click to flatten it, hover for its frequency and gain. Everything is heard live while playing.
  - Videos don't get the desk yet: their theatre is all picture. Their sound actions are in the "with" column.
- **Checked end to end** (copies in the scratchpad):

  | Test | Result |
  |---|---|
  | talk mp3 + normalise + dehum | −17.6 → **−16.5 LUFS**, true peak −1.2 dBFS (MP3 adds a few tenths over −1.5) |
  | talk mp4 + normalise + clean | picture copied (h264), sound re-made, **−16.2 LUFS** |
  | one-sided wav + both ears | R from −68.8 to **−18.4 dB** = L |
  | speech + 60 Hz hum + dehum | 60 Hz found by itself; hum tones at 120 / 180 / 240 Hz down **44 / 30 / 30 dB** |

  Tests: 14 pass, including chain order, the live filter's gain, and reading loudnorm's numbers.

**What to look at (2a):**
1. Open a recording and press Space: the pills under the waveform and the EQ below them.
2. Play, and drag an EQ point up and down: it should change the sound at once, smoothly. Try scrolling on a point (width) and double-clicking (flat).
3. While playing, switch Normalise on and off (the level jumps to the target), and Remove hum. Clean up gives a small gap as it restarts.
4. A recording that's only in one ear should offer "Both ears".
5. Back on the main screen: shaped EQ and the chosen sound actions are in "with", with their marks in the bubble and their words in the sentence.
6. Make one and check the result sounds like what you heard.

**Not done:** A live spectrum behind the EQ curve (would look good; the analyser could come from the player's samples). Normalise's live gain doesn't account for what the EQ adds.

## Fixes after the springs (12 Dec, night, since seen live)

- **File chips couldn't be clicked.** The invisible strip for dragging the window by its top edge was drawn *over* them, so pressing a chip started a window move. The strip is now underneath everything. The chips sit just above the heading (`header_top`); with several files the heading keeps 64 px clear above it.
- **The waveform: two looks.** A first try (three stacked low/mid/high layers) was truthful but lost the beauty, so it's gone. Now:
  - **The small strip:** the earlier silk again, unchanged (the user likes it there).
  - **Big (the theatre, 110 px tall or more):** "take 3", ported from the user's prototype `~/Downloads/wave_proto3.py` (Claude online), and made a little brighter (×1.35), since it read a bit dull.
    - Five ribbons of 30 fine dotted threads twist through the envelope. Their edges have a bloom of their own, plus a tight and a wide bloom and a coloured haze, tone-mapped so crossings burn toward white.
    - Kept true: how far the ribbons spread is the loudness (smoothed at screen scale, never more than 2 px above it); silence pulls everything onto one thin line; the colour (orange → pink → magenta → violet → blue → cyan along the recording) leans 30% on how bright the sound is.
    - It costs ~35 ms at 1150×500 (~130 ms at twice that), too much for every frame. So it's drawn once and kept (`paint::neon_wave`). It's redrawn when the size has held for 150 ms (until then the old picture is stretched), while the sound is still being read, or when it fades. The cut's veils and the playhead (a beam with a soft flare) are laid over it as quads. So the ribbons stand still; they don't drift or move with playback.
- **The low / mid / high key is gone** (the colours no longer mean bands).

**What to look at:**
1. With two or more files, click the chips at the top; drag the window by the empty top edge.
2. The theatre waveform (Space with a sound file): glowing ribbons, true to the loudness. Bright enough now?
3. The cut: veiled outside it, at once while dragging the handles. The playhead's beam and flare while playing.
4. Opening the theatre: the strip stretches, then the ribbons appear about 150 ms after it settles. Is that switch visible?
5. The small strip: should be exactly as before.

## Springs instead of easing (built 12 Dec, late evening, since seen live)

The user's brief: `paint::ease` has no velocity (every motion starts at full speed, never overshoots, and turns round instantly), and the droplets' smoothstep stagger looked wrong when the panel folded back mid-bloom.

- **`spring.rs`** (~150 lines with tests, no crate).
  - `Spring { value, velocity, target }` and `Spring2`, tuned by `Feel { response, damping }`: ω = 2π / response, damping 1 = critical.
  - Semi-implicit Euler on fixed 1/240 s substeps, so a 100 ms frame stays stable.
  - `set_target` keeps value and velocity; `snap` jumps. `settled()` means within 0.002 (0..1 values), 0.1 px or 1 ms, with velocity under 20× that; on settling the value is set to exactly the target.
  - Presets: `GENTLE` (0.45 s, 1.0), `FOLD` (0.32 s, 1.0, for folding away), `SNAPPY` (0.25 s, 0.85), `WOBBLY` (0.5 s, 0.6).
  - Tests: converges exactly; no overshoot at damping 1, and WOBBLY overshoots a little (between 2% and 25%); retargeting mid-flight keeps value and velocity; stable at dt = 0.1; settles within 1.5× response. For the last one the 0..1 threshold had to be 0.002, not 0.001 (GENTLE took 0.70 s against the 0.675 s bound).
- **In the studio:**
  - `reveal`: opens GENTLE, folds FOLD. The panel's shape now follows the spring directly; the `ease_out(reveal)` on top of it is gone.
  - `theatre_k`: SNAPPY, so the corner bubble overshoots its spot a hair. Opacities are clamped.
  - `swell` (files dragged over): WOBBLY.
  - The bubble's size (`bubble_scale`, replacing `size_k`; it also does compare's 0.4 shrink, which used to jump) and its lift above a card or the comparison (`bubble_lift`, which also used to jump): GENTLE.
- **Droplets** (`DropAnim`, `Studio::motion`): each has its own position (Spring2), opacity and scale.
  - The stagger is in *when* its target changes: 35 ms apart, in order going out and the reverse coming back. Folding mid-bloom reverses each droplet from wherever it is.
  - Hover grows a droplet to 1.045, chosen to 1.02, on WOBBLY. The text just rides along.
  - A droplet that appears with the panel already open (another file, "more", back from the theatre or compare) grows in where it stands instead of flying out of the bubble. One that's no longer drawn is forgotten.
- **Direct manipulation is still exact:**
  - **Timeline:** the trim handles and playhead follow the pointer 1:1 and snap while dragged or playing. On release, the *drawn* handle (`drawn`, `release_drag`) keeps the pointer's speed (smoothed; zero if the pointer had stopped for 60 ms) and settles back where it was let go. The cut itself is exactly where the user released; only the drawing carries on.
  - **Compare split and dragging the bubble:** nothing to hand over. The compare split follows the pointer without a press, so there's no release. Dragging the bubble is the compositor moving the window; Medipulator never sees a release velocity.
- **Left on `paint::ease`:** `activity`, `flow`, `fill`, `waiting_k`, the thumbnail fade, the hue and the satellites (`sat_k`).
- **Frames** (`schedule_frame`):
  - Every frame while something moves: an unsettled spring, a droplet, playback, a job, a sample weighing, a drag, a drop being dragged over.
  - Otherwise a timer at ~30 fps for the idle drift and slow things: the theatre's sharp frame after a rest, a caret, the waveform filling in, ambient eases, an output about to be weighed. The timer adapts its wait so it really is 33 ms frame to frame; a fixed 33 ms gave 17 fps.
  - With reduced motion and nothing happening: no frames at all.
  - Hidden: `MEDIPULATOR_FPS=1` prints frames per second and why.
- **CPU at rest, panel open, the talk clip, release build:**
  - before: 77–84% of one core (a frame every display refresh: the bubble is shaded on the CPU each frame);
  - after: 59% at 30 fps;
  - with reduced motion: 0.7%. It goes to 0 fps about 5 s after loading, once the thumbnail and hue have faded in.
- **Reduced motion:** GNOME's `org.gnome.desktop.interface enable-animations`, read at launch and followed with `gsettings monitor` (`spring::watch_motion_setting`); `MEDIPULATOR_MOTION=reduced` forces it.
  - Every spring then uses 0.08 s with no overshoot.
  - The idle drift stops: the bubble's flow and the droplets' drift use `Studio::clock`, which stands still unless something's happening.
  - Linux only; elsewhere only the variable.

**What to look at (springs):**
1. Drop a file on the bubble: the panel opens, the droplets go out one after another and settle without a hard stop. Clear (Backspace) halfway through the opening: each droplet should turn back smoothly from where it is.
2. Hover droplets: a small, soft grow with a hint of overshoot. Too bouncy, or not enough?
3. Hover outputs: the bubble's size change is now springy. Compare (C) and back: the bubble shrinks and floats up, then returns (both used to jump).
4. Space for the theatre: the bubble flies to the corner with a whisper of overshoot.
5. Fling a trim handle and let go while moving: it carries on a hair and settles back where you let go. The cut is where you let go.
6. Leave it at rest: it should feel the same as before, but cost less (59% vs ~80%).
7. Turn off Settings → Accessibility → "Animations" (or run with `MEDIPULATOR_MOTION=reduced`): quick and plain, and the idle drift stops.

**Worth tuning later (not changed in this pass):**
- The bubble's CPU shading is still the cost at rest: 59% at 30 fps. It could draw the idle drift at 20 fps, or reuse frames.
- `fill` (the progress liquid) eases at 4/s up and 1.2/s down, and could use a spring for a slosh.
- The satellites budding off could use WOBBLY.
- I/O keys and "whole" now make the drawn handles glide (GENTLE) instead of jumping. That fell out of the drawn springs and isn't separately tuned.
- The 35 ms stagger could be 25 ms with many droplets.
- The mini bubble (`mini.rs`) still asks for every frame.

## Future (user, 11 Dec)

- Previews and estimated sizes for every conversion, not only the presets and audio. "1 of 2" now has the per-file columns beside it (13 Dec).
- ~~An interface rework as options fill up~~: done as as/with (12–13 Dec).

## Known / to check live

- MP4 stream copy with a trim cuts at keyframes (not exact).
- gpui atlas: bubble frames are kept ~250 ms before being freed (`paint::Cache`); freeing at once panicked.
- Filmstrip / compare images are never freed from the atlas (small).
