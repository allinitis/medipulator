# Installing Medipulator

The repository is private, so each machine signs in to GitHub once with the
`gh` command, then downloads a ready-made build (or builds from source).

GitHub keeps the ready-made builds for 90 days. Every push to `main` makes
fresh ones, and the commands below always fetch the newest build that worked.

---

## Linux (Fedora)

### 1. GitHub sign-in and the full ffmpeg

```sh
sudo dnf install gh
gh auth login --web --git-protocol https
```

Fedora's own ffmpeg (`ffmpeg-free`) leaves out the H.264 encoder most presets
use. Swap it for RPM Fusion's full one:

```sh
sudo dnf install https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm
sudo dnf swap ffmpeg-free ffmpeg --allowerasing
```

### 2a. The ready-made build (Fedora 40 or newer)

```sh
mkdir -p ~/Apps && cd ~/Apps
RUN=$(gh run list -R allinitis/medipulator -w Build -s success -L 1 --json databaseId -q '.[0].databaseId')
gh run download "$RUN" -R allinitis/medipulator -n medipulator-Linux
tar xzf medipulator-*-linux-x86_64.tar.gz
cd medipulator-*-linux-x86_64
./medipulator install
```

Medipulator is now in the app grid, and in Nautilus under right-click →
Scripts → Medipulator.

`install` remembers where the program lives, so keep the folder where it is.
If you move it, run `./medipulator install` again.

The build is made on Ubuntu 24.04. If it says `GLIBC_2.39 not found`, that
Fedora is too old for it: use 2b.

### 2b. Build it on the machine (any version)

```sh
sudo dnf install git rust cargo gcc pkgconf-pkg-config \
  libxkbcommon-devel libxkbcommon-x11-devel wayland-devel libxcb-devel \
  vulkan-loader-devel alsa-lib-devel fontconfig-devel freetype-devel \
  dbus-devel openssl-devel
gh repo clone allinitis/medipulator ~/Documents/PROJECTS/Medipulator
cd ~/Documents/PROJECTS/Medipulator
cargo build --release              # 5–15 minutes the first time
target/release/medipulator install
```

To update it later:

```sh
cd ~/Documents/PROJECTS/Medipulator && git pull && cargo build --release
```

### Where things live on Linux

| What | Where |
|---|---|
| Places to send to | `~/.config/medipulator/destinations.json` |
| Passwords | GNOME Keyring (Passwords and Keys app) |
| Speech model | `~/.local/share/medipulator/models/parakeet-tdt-v2` |

---

## macOS (Apple silicon: M1 or newer)

### 1. Homebrew, ffmpeg and GitHub sign-in

If Homebrew isn't installed yet (see https://brew.sh):

```sh
/bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"
```

Then:

```sh
brew install ffmpeg gh
gh auth login --web --git-protocol https
```

### 2a. The ready-made build

```sh
cd ~/Downloads
RUN=$(gh run list -R allinitis/medipulator -w Build -s success -L 1 --json databaseId -q '.[0].databaseId')
gh run download "$RUN" -R allinitis/medipulator -n medipulator-macOS
open Medipulator-*-macos.dmg
```

Drag **Medipulator** into **Applications**.

The app isn't signed with an Apple developer account. If macOS refuses to
open it the first time, either:

- go to System Settings → Privacy & Security, scroll down, and click
  **Open Anyway**; or
- in Terminal, run:

  ```sh
  xattr -dr com.apple.quarantine /Applications/Medipulator.app
  ```

To update, download again the same way and replace the app in Applications.

### 2b. Build it on the Mac

This needs Xcode itself, from the App Store, not only its command line
tools, because the graphics compile through Metal. Then:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
gh repo clone allinitis/medipulator ~/Documents/PROJECTS/Medipulator
cd ~/Documents/PROJECTS/Medipulator
cargo build --release
sh packaging/macos/bundle.sh       # makes target/package/Medipulator.app and a .dmg
cp -R target/package/Medipulator.app /Applications/
```

### Where things live on macOS

| What | Where |
|---|---|
| Places to send to | `~/Library/Application Support/Medipulator/destinations.json` |
| Passwords | Keychain (Keychain Access app, under "medipulator") |
| Speech model | `~/Library/Application Support/Medipulator/models/parakeet-tdt-v2` |

### What's different on the Mac (for now)

- **Opening files:** no right-click menu in Finder. Drag files onto the
  Medipulator window; dropping them on its Dock icon doesn't work yet.
- **Speed:** no graphics-card encoding, so presets encode on the processor
  and are slower than on an NVIDIA PC.

---

## Both systems

### Speech model

Subtitles, captions and transcripts download it the first time they're used
(about 660 MB; the droplets say so). To skip the download, copy the
`parakeet-tdt-v2` folder from a machine that has it into the "Speech model"
folder above.

### Places to send to

Copy `destinations.json` between machines (see the tables above).
Passwords stay in each machine's keyring: enter them again with ✎ on each
place.

### AllinGallery

It only appears if its uploader is at
`~/Documents/PROJECTS/AllinGallery/scripts/desktop/alg-upload.mjs`, and it
needs `node`. On a Mac: `brew install node`.

### If something's wrong

Run Medipulator from a terminal to see its messages:

- Linux: `~/Apps/medipulator-*/medipulator`
- macOS: `/Applications/Medipulator.app/Contents/MacOS/medipulator`
