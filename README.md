<p align="center">
  <img src="packaging/icons/medipulator.png" width="160" alt="The Medipulator bubble">
</p>

<h1 align="center">Medipulator</h1>

<p align="center">
  Shrink, trim, convert, caption, clean up, colour, split and send video and sound,<br>
  from one glowing bubble.
</p>

---

Medipulator is a calm front end to [ffmpeg](https://ffmpeg.org). Drop files
on the bubble, then choose two things: what they should become (**as**) and
what to do to them on the way (**with**). Medipulator shows how big the
result will be before you start. You can trim on a filmstrip, hear and see
the changes live while it plays, and compare the quality up close. When
it's done, it sends the result wherever it needs to go. The controls fade
away while you're watching.

It's written in Rust with [GPUI](https://www.gpui.rs) and runs on Linux, macOS
and Windows. **This is an early test version.** See [Testing](#testing).

<p align="center">
  <img src="docs/screenshots/studio.png" width="820" alt="The studio with two recordings and a video: what it becomes on the left, what to do to it on the right, the bubble showing the video, the filmstrip below">
</p>

## Install

**Linux and macOS:**

```sh
curl -fsSL https://raw.githubusercontent.com/allinitis/medipulator/main/install.sh | sh
```

**Windows:** download **Medipulator-windows.zip** from the
[latest release](https://github.com/allinitis/medipulator/releases/latest),
unzip it, and run `Medipulator.exe`.

It needs [ffmpeg](https://ffmpeg.org) (included on Windows). For details, other
systems and building it yourself, see **[INSTALL.md](INSTALL.md)**.

**Updates (from 0.2.0):**
- **The check:** once a day, Medipulator asks GitHub whether there's a newer release. The check sends nothing but the request itself.
- **The update:** when there is one, a small **Update to …** appears at the top right. A click downloads it, checks it was signed by this project's release key, swaps it in and restarts. Nothing installs without that click.
- **Turning it off:** set `MEDIPULATOR_UPDATES=0`. Copies built from source never check.

---

## What it does

### As: what it becomes

The size of the result is shown before you start. For video, Medipulator gets
it by encoding a few real seconds in that preset, not by guessing.

| As | What you get |
|---|---|
| **Good and small** | H.264, at most 1920 px: looks good, a fair size |
| **WhatsApp** | 720p, 30 fps, small |
| **Email** | under 25 MB, whatever it takes |
| **Discord** | under 10 MB |
| **Instagram** | at most 1920 px, 30 fps, the bitrate it likes |
| **YouTube** | upload quality: barely touched |
| **Archive** | HEVC, about half the size at the same look |
| **MP4 (as is)** | plays anywhere; copied untouched when nothing changes |
| **Just the sound** | MP3, WAV or FLAC (scroll or click the format) |
| **Stems** | a song split into its parts (voice, drums, bass…), with a page that plays them together ([below](#stems-a-song-in-parts)) |
| **Join** | two or more files into one, in the order along the top |
| **Web loop** | an animated WebP, silent |
| **WebP** | pictures, smaller |

**Also** adds side files: subtitles (**.srt**, named to match, so players find
them), a transcript (**.txt**), or the sound as **.mp3** beside it.

<p align="center">
  <img src="docs/screenshots/recordings.png" width="820" alt="Two recordings: Just the sound as MP3 with Normalise on, and finished jobs below, one sent to a web gallery with its link copied">
</p>

### With: what to do to it

Everything you switch on is heard and seen **while it plays**. So what you
watch in the theatre is what gets made. **C** switches between the original
sound and the changed one (A/B).

**For sound:**

- **Normalise:** as loud as where it's going expects (−16 LUFS for most
  things). It lowers loud files as well as raising quiet ones, and keeps
  the peaks under −1.5 dB. Caught peaks turn green on the waveform.
- **Level voices:** every voice as loud as the loudest. Made for interviews
  recorded without a microphone each.
- **Clean up:** turns down steady background noise: fans, hiss, the room.
- **Remove hum:** takes out mains hum (50 or 60 Hz, found for you) and
  rumble.
- **Repair clipping:** rebuilds the flattened peaks where a recording
  distorted. It's offered only when the file really clipped (WAV, FLAC,
  AIFF).
- **De-ess:** softens sharp "s" sounds and leaves the rest of the voice
  alone.
- **Both ears:** for a recording with sound on one side only.
- **EQ:** your own curve. Drag a point, scroll for a wider or narrower band,
  double-click to flatten it.

A **VU meter** at the side shows the level. The bubble pulses with it and
flashes red at the edges when the sound goes over. Marks along the top of
the waveform show where.

<p align="center">
  <img src="docs/screenshots/sound.png" width="820" alt="A recording in the theatre: a glowing waveform, the sound actions as pills, and the EQ curve with its five points">
</p>

**For the picture:**

- **No pauses:** cuts out the silences; picture and sound stay together.
- **Captions:** the words drawn into the picture.
- **Stabilise:** smooths out the shake.
- **Turn:** a quarter, a half, or mirrored. When nothing else changes, it
  only re-tags the file, so the picture is left untouched.
- **Reframe:** 9:16, 4:5, 1:1 or 16:9. Drag the frame over the video, and
  resize it from its corners.
- **Speed:** 0.5×, 1.5× or 2×. Voices keep their pitch, and captions follow.
- **Brighten:** a gentle lift for dark footage, worked out from the picture.
- **Colour:** exposure, brightness, contrast, midtones, saturation, warmth,
  tint and vignette, on glowing dials over the video. **Auto** adds Brighten's
  lift, worked out from the picture, and **Reset** clears the dials.
- **Fade in and out:** from black and to black, the sound too.

Captions, subtitles, transcripts and Level voices use speech models (NVIDIA's
Parakeet, English) that run on your own computer: nothing is sent anywhere.
They download once, the first time you use them.

<p align="center">
  <img src="docs/screenshots/colour.png" width="820" alt="A video in the theatre with the Colour dials over its right side, the Colour and Sound buttons, and the filmstrip and waveform below">
</p>

### The theatre

Press **Space** (or click the filmstrip) and the video fills the window. Its
filmstrip and waveform sit along the bottom, and the controls fade while it
plays.

- **Playing:** **Space** plays and pauses. Click anywhere on the timeline to
  jump there; it keeps playing if it was playing.
- **Trimming:** drag the ends to trim. **I** and **O** set the start and
  end at the playhead.
- **Stepping:** **←/→** step a second (**Shift** for five).
- **Panels:** **G** opens the Colour dials, and **S** opens the sound panel:
  its actions and the EQ. They're also the two round buttons at the bottom
  right.

### Compare quality

**Compare quality** (or **C**) shows the original beside the result, split by
a line that follows the pointer. It shows them 1:1 at the spot with the most detail, as
it will be watched. **Z** switches to the whole frame.

<p align="center">
  <img src="docs/screenshots/compare.png" width="640" alt="Compare quality: the original on the left of the line, Good and small with Colour on the right, with each one's size">
</p>

### Stems: a song in parts

**Stems** separates a song into its parts with
[Demucs](https://github.com/adefossez/demucs), on your own computer. Click or
scroll the chip to choose how:

| Split | Parts |
|---|---|
| **4 parts** | voice, drums, bass, and everything else |
| **4 · finest** | the same four, cleaner, about four times slower |
| **6 parts** | adds guitar and piano |
| **voice + band** | the voice, and everything else together |

- **What you get:** a folder beside the song, such as `Song (stems)`. It holds
  a page (`index.html`) that plays the original and every part together, in
  step. Each part can be switched on and off, soloed, or turned up and down
  while it plays, and one switch flips between the original and the parts.
  Lossless WAVs of each part are in `wav/`.
- **What's split:** the song as you've changed it. Trims and sound actions
  (Normalise, EQ, …) are applied first.
- **Putting it online:** send the folder to an FTP or WebDAV place. The
  page goes into its own folder there, named after the song, and the link
  is copied. The WAVs stay at home. Sending the same song again updates it.
- **A gallery of every song:** the place's folder gets a page listing all
  the songs sent there, each with its waveform, its parts and a play
  button, and every song's page links back to it. An `index.html` that's
  already there and isn't the gallery is left alone.
- **The first time** sets Demucs up: about 600 MB, or about 3 GB with an
  NVIDIA card, which splits much faster. On the processor, a three-minute
  song takes a few minutes.

### Send to: uploads from inside the app

- **Your own places:** add an FTP, FTPS or WebDAV server with **+**, test the
  connection, and save it. Passwords go in the system keyring, never in a
  file.
- **One click:** clicking a place sends the original. If an *as* is
  chosen, it makes that first and sends the result. If that result was
  just made and is still there, it sends that instead of making it again.
- **The link:** when a place has a web address, the link to the uploaded file
  is copied for you. Clicking the finished job opens it.
- **AllinGallery:** a card asks for the title, tags and caption first.
- **Stems:** a stems folder goes up as a page in its own folder. Medipulator
  won't write into a folder of that name that holds something else.

<p align="center">
  <img src="docs/screenshots/new-place.png" width="560" alt="The new place card: kind, name, server, user, password, folder and web link">
</p>

### Opening files

Drop files or folders on the bubble. Clicking it opens a chooser for
**files**; **Shift+click** (or **Ctrl+Shift+O**) chooses a **folder**. From a
folder, only video, sound and pictures are taken.

### Several files at once

- **The tray:** more files line up as chips along the top. **Tab** moves
  between them, **Ctrl+←/→** reorders them, and × takes one out.
- **What's offered:** the choices follow the file picked in the tray, so a
  recording shows only what can be done to sound.
- **What's made:** whatever you choose applies to every file it fits. "1/3"
  means it fits one file of three.

### Jobs

Progress shows in the bubble and in a row per job, with **stop**. The ✎
under Start renames the result. Clicking a finished job shows the file in
your file manager.

### Speed

- **NVIDIA graphics card:** Medipulator decodes and encodes on the card when
  it can (and plays 4K/8K smoothly), and falls back to the processor if not.
- **Effects at the result's size:** on a 4K source made smaller, the effects
  run after it's shrunk. That's about five times faster.
- **Background priority:** background work runs at low priority, so
  playback stays smooth.

### Linux extras

`medipulator install` adds Medipulator to the app grid and to Nautilus's
right-click menu (Scripts → Medipulator). Every preset and every place is in
that menu, and each opens just the little progress bubble.

---

## Keys

| Key | What it does |
|---|---|
| **Space** | watch (the theatre); pause and play inside it |
| **Enter** | start |
| **Esc** | back, step by step; on an empty window, closes it |
| **C** | compare quality; while sound is changed, the original ↔ as made |
| **Z** | in compare: close-up ↔ whole frame |
| **I / O** | in the theatre: trim start / end at the playhead |
| **← / →** | in the theatre: a second back/on (Shift: five) |
| **G** | in the theatre: the Colour dials |
| **S** | in the theatre: the sound panel |
| **Tab / Shift+Tab** | next / previous file |
| **Ctrl+← / Ctrl+→** | move the chosen file earlier / later |
| **Ctrl+O** | choose files |
| **Ctrl+Shift+O** | choose a folder |
| **Backspace** | clear everything |

---

## Testing

Thank you for trying it! Things that would help most:

- **Which system:** Linux distribution, macOS version, or Windows version,
  and whether there's an NVIDIA card.
- **What you did and what happened:** a screenshot helps a lot.
- **Its messages:** run it from a terminal and copy what it prints (see the
  end of INSTALL.md).
- **Anything that felt confusing,** even if it worked.

### Known gaps

- **Mac and Windows** builds are new and lightly tried. Updating from inside
  the app has been proven on Linux so far.
- **No right-click menu** on Mac or Windows. Drop files on the window.
- **Mac:** no graphics-card encoding yet, so it's slower there. Files dropped
  on the Dock icon aren't picked up.
- **Unsigned builds:** macOS and Windows warn the first time (see
  INSTALL.md). Updates are signed, and checked by the app itself.
- **English only:** speech is English only for now.
- **No SFTP:** places don't support SFTP yet.
- **Stems** are new: tried on Linux, on the processor, with 4 parts and
  voice + band. Not yet on Mac or Windows, or with 4 · finest and 6 parts.
  AllinGallery can't take a stems folder.
- **Effects on the graphics card:** filters run on the processor; the card
  decodes and encodes.
