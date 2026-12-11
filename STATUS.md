# Medipulator: project status

*Last updated: 11 December 2026, evening*

A gentle front end to ffmpeg, in Rust + GPUI. The soap bubble is copied from Dictate (`src/bubble.rs`) and allowed to drift; it gained a glowing progress liquid (`Params::fill`) and a picture seen through it like a lens (`Params::inside`).

## Agreed order (11 Dec)

1. ~~Intent presets with target sizes~~ (done) + ~~quality previews~~ (done, the user asked for them)
2. ~~Trim on a filmstrip, thumbnail in the bubble~~ (done)
3. Hardware encoding (VAAPI/NVENC/QSV all present here)
4. Subtitles / silence cutting from Dictate (parakeet, Sortformer)
5. Mac/Windows packaging once features settle (ffmpeg licence: x264/x265 builds are GPL)

## Two modes

- **Studio** (`medipulator [FILES…]`): a transparent window. Empty, it's only the bubble: click → file picker; drag → moves the window; hover → "drop · or click" and a ×. Given files, the window grows (`Studio::fit_window`) and a dark panel blooms out of the bubble (`reveal`); droplets flow out of it into two columns: **for…** (presets) and **into…** (conversions + the user's "Upload to …" scripts). Click a droplet to choose it (its sample encode starts: size guess, "weighing…"); click it again, press the bubble, Start, or Enter to make it. **Compare quality** (or C): before/after split following the pointer; Z toggles whole frame / 100% middle crop. **Filmstrip** (one video): drag the ends to trim; "whole" resets; outputs get "(cut)". Esc steps back (compare → choice → clear → close). Clearing folds the panel away and shrinks back to the bubble.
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

## Future (user, 11 Dec)

- Previews and estimated sizes for every conversion, not only the presets and audio. Also clarify "1 of 2" (which file fits).
- An interface rework as options fill up (the user has changes in mind; wait for them).

## Known / to check live

- Not yet seen live: the bloom, the filmstrip, compare, the picture in the bubble.
- MP4 stream copy with a trim cuts at keyframes (not exact).
- gpui atlas: bubble frames are kept ~250 ms before being freed (`paint::Cache`); freeing at once panicked.
- Filmstrip / compare images are never freed from the atlas (small).
