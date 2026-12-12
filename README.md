<p align="center">
  <img src="packaging/icons/medipulator.png" width="160" alt="The Medipulator bubble">
</p>

<h1 align="center">Medipulator</h1>

<p align="center">
  Shrink, trim, convert, caption and send video and sound,<br>
  from one glowing bubble.
</p>

---

Medipulator is a calm front end to [ffmpeg](https://ffmpeg.org). Drop files
on the bubble and choose what they're **for** or what they should become.
Medipulator shows how big the result will be before you start, lets you trim
on a filmstrip, compares the quality up close, and sends the result to
wherever it needs to go. The controls fade away when you're watching.

It's written in Rust with [GPUI](https://www.gpui.rs) and runs on Linux, macOS
and Windows. **This is an early test version.** See [Testing](#testing).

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

**Updates** (from 0.2.0): once a day it asks GitHub whether there's a newer
release. When there is, a small "Update to …" appears at the top right; a
click downloads it, checks it was signed by this project's release key,
swaps it in and restarts. Nothing installs without that click, and the
check sends nothing but the request itself. `MEDIPULATOR_UPDATES=0` turns it
off. Copies built from source never check.

<p align="center">
  <img src="docs/screenshots/studio.png" width="820" alt="The studio: a video in the bubble, presets on the left with their sizes, conversions on the right, the filmstrip below">
</p>

---

## What it does

### For…: presets with the size up front

| Preset | What you get |
|---|---|
| **Smaller** | H.264, at most 1920 px |
| **WhatsApp** | 720p, small |
| **Email** | under 25 MB |
| **Discord** | under 10 MB |
| **Instagram** | at most 1920 px, 30 fps |
| **YouTube** | upload quality |
| **Archive** | HEVC, about half the size |

Under each preset is an estimate of the result's size. Medipulator gets it by
encoding a few real seconds of your video in that preset, not by guessing.
**Compare quality** (or **C**) shows the original beside that sample, 1:1 at
the spot with the most detail. **Z** switches between the close-up and the
whole frame.

<p align="center">
  <img src="docs/screenshots/compare.png" width="640" alt="Compare quality: the original on the left of the line, the Discord version on the right">
</p>

### Into…: other kinds of file

- **Join:** two or more videos (or recordings) into one, in the order shown.
- **Just the sound** (MP3), **Sound as WAV**, **Web loop** (an animated WebP,
  silent), **Make MP4**, and pictures to WebP.
- **No pauses:** cuts out the silences. Good for talks and voice notes.
- **Captioned:** burns the words into the video.
- **Subtitles:** an SRT file.
- **Transcript:** the words as plain text.

Captions, subtitles and transcripts use NVIDIA's Parakeet speech model
(English), which runs on your own computer: nothing is sent anywhere. It
downloads once, the first time you use one of them (about 660 MB).

### Send to…: uploads from inside the app

- **Your own places:** add an FTP, FTPS or WebDAV server with **+**, test the
  connection, and save it. Passwords go in the system keyring, never in a
  file.
- **One click:** clicking a place sends the original. If a preset is chosen,
  it converts first and sends the result.
- **The link:** when a place has a web address, the link to the uploaded file
  is copied for you. Clicking the finished job opens it.
- **AllinGallery:** a card asks for the title, tags and caption first.

<p align="center">
  <img src="docs/screenshots/new-place.png" width="560" alt="The new place card: kind, name, server, user, password, folder and web link">
</p>

### Opening files

Drop files or folders on the bubble. Clicking it opens a chooser for
**files**; **Shift+click** (or **Ctrl+Shift+O**) chooses a **folder**. From a
folder, only video, sound and pictures are taken.

### Trimming and the theatre

- **Trimming:** drag the ends of the filmstrip. Press **Space** to watch.
- **The theatre:** the video fills the window, with its waveform beneath.
  **I** and **O** set the start and end at the playhead. **←/→** step by a
  second (**Shift** for five), and **Esc** comes back.

<p align="center">
  <img src="docs/screenshots/theatre.jpg" width="820" alt="The theatre: the video fills the window, with the filmstrip and a glowing waveform along the bottom">
</p>

### Several files at once

Drop more files and they line up as chips along the top of the window. **Tab** moves between
them, **Ctrl+←/→** reorders them, and × removes one. A preset applies to
every file it fits; "2 of 3" on a preset means one of the files isn't
suitable for it.

### Jobs

Progress shows in the bubble and in a row per job, with **stop**. The ✎
under Start renames the result. Clicking a finished job shows the file in
your file manager.

### Speed

- **NVIDIA graphics card:** Medipulator encodes (and plays 4K/8K) on the card
  when it can, and falls back to the processor if not.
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
| **Enter** | start the chosen preset |
| **Esc** | back, step by step; on an empty window, closes it |
| **C** | compare quality |
| **Z** | in compare: close-up ↔ whole frame |
| **I / O** | in the theatre: trim start / end at the playhead |
| **← / →** | in the theatre: a second back/on (Shift: five) |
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

- **Mac and Windows** builds are new and lightly tried.
- **No right-click menu** on Mac or Windows. Drop files on the window.
- **Mac:** no graphics-card encoding yet, so it's slower there. Files dropped
  on the Dock icon aren't picked up.
- **Unsigned builds:** macOS and Windows warn the first time (see
  INSTALL.md).
- **English only:** speech is English only for now.
- **No SFTP:** places don't support SFTP yet.
