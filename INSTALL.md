# Installing Medipulator

## Linux and macOS: one command

```sh
curl -fsSL https://raw.githubusercontent.com/allinitis/medipulator/main/install.sh | sh
```

It downloads the latest release and installs it for you, without `sudo`:

- **Linux:** in the app grid, in Nautilus (right-click → Scripts →
  Medipulator), and as `medipulator` in the terminal.
- **macOS:** in Applications.

Run the same command again to update.

It doesn't install ffmpeg itself. If ffmpeg is missing (or, on Fedora, is
the cut-down `ffmpeg-free`), it prints the commands that fix that.

To read the script first, see [install.sh](install.sh).

## Windows

Download **Medipulator-windows.zip** from the
[latest release](https://github.com/allinitis/medipulator/releases/latest),
unzip it anywhere, and run `Medipulator.exe`. ffmpeg is included.

Windows warns about an unknown publisher the first time: click
**More info → Run anyway**.

---

## ffmpeg

**Fedora:** Fedora's own `ffmpeg-free` can't make H.264, which most presets
use. Swap in RPM Fusion's full ffmpeg:

```sh
sudo dnf install https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm
sudo dnf swap ffmpeg-free ffmpeg --allowerasing    # or: sudo dnf install ffmpeg
```

**Ubuntu / Debian:** `sudo apt install ffmpeg`

**macOS:** install Homebrew from [brew.sh](https://brew.sh), then:

```sh
brew install ffmpeg
```

## Which systems

- **Linux:** x86_64 with glibc 2.39 or newer (Fedora 40+, Ubuntu 24.04+).
  For older ones, build it yourself (below).
- **macOS:** Apple silicon (M1 or newer).
- **Windows:** 10 or 11, 64-bit.

---

## Building it yourself

### Linux (Fedora)

```sh
sudo dnf install git rust cargo gcc pkgconf-pkg-config \
  libxkbcommon-devel libxkbcommon-x11-devel wayland-devel libxcb-devel \
  vulkan-loader-devel alsa-lib-devel fontconfig-devel freetype-devel \
  dbus-devel openssl-devel
git clone https://github.com/allinitis/medipulator ~/Documents/PROJECTS/Medipulator
cd ~/Documents/PROJECTS/Medipulator
cargo build --release              # 5–15 minutes the first time
target/release/medipulator install
```

To update: `git pull && cargo build --release`.

### macOS

This needs Xcode itself, from the App Store, not only its command line
tools, because the graphics compile through Metal.

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
git clone https://github.com/allinitis/medipulator ~/Documents/PROJECTS/Medipulator
cd ~/Documents/PROJECTS/Medipulator
cargo build --release
sh packaging/macos/bundle.sh       # makes target/package/Medipulator.app and a .dmg
cp -R target/package/Medipulator.app /Applications/
```

---

## Where things live

| What | Linux | macOS | Windows |
|---|---|---|---|
| The app (via install.sh) | `~/.local/share/medipulator/app` | `/Applications/Medipulator.app` | where you unzipped it |
| Places to send to | `~/.config/medipulator/destinations.json` | `~/Library/Application Support/Medipulator/destinations.json` | `%APPDATA%\Medipulator\destinations.json` |
| Passwords | the keyring (Passwords and Keys) | Keychain | Credential Manager |
| Speech model | `~/.local/share/medipulator/models` | `~/Library/Application Support/Medipulator/models` | `%LOCALAPPDATA%\Medipulator\models` |

- **Speech model:** subtitles, captions and transcripts download it the
  first time they're used (about 660 MB). To skip the download, copy the
  `parakeet-tdt-v2` folder from a machine that has it.
- **Places:** copying `destinations.json` between machines brings your
  places along. Passwords stay in each machine's keyring, so enter them
  again with ✎.

## Removing it

**Linux:**

```sh
rm -rf ~/.local/share/medipulator ~/.local/bin/medipulator \
  ~/.local/share/applications/medipulator.desktop \
  ~/.local/share/icons/hicolor/512x512/apps/medipulator.png \
  ~/.local/share/nautilus/scripts/Medipulator
```

This also removes the downloaded speech model. Your places stay in
`~/.config/medipulator`.

**macOS:** drag Medipulator from Applications to the Bin.

## If something's wrong

Run it from a terminal to see its messages:

- **Linux:** `medipulator`
- **macOS:** `/Applications/Medipulator.app/Contents/MacOS/medipulator`
- **Windows:** `Medipulator.exe` from a Command Prompt
