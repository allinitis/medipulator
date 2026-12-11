#!/bin/sh
# Installs (or updates) Medipulator from the latest release, for this user.
#
#   curl -fsSL https://raw.githubusercontent.com/allinitis/medipulator/main/install.sh | sh
#
# Linux: into ~/.local/share/medipulator/app, with `medipulator` in
#        ~/.local/bin, the app grid and Nautilus's menu.
# macOS: into /Applications (or ~/Applications).
# It never installs ffmpeg itself; it says how if it's missing.
set -eu

REPO="allinitis/medipulator"
URL="${MEDIPULATOR_RELEASE_URL:-https://github.com/$REPO/releases/latest/download}"

say() { printf '\033[1;35m▸\033[0m %s\n' "$*"; }
fail() { printf '\033[1;31m✗\033[0m %s\n' "$*" >&2; exit 1; }

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

case "$(uname -s)" in
Linux)
    arch=$(uname -m)
    [ "$arch" = x86_64 ] || fail "There's no Linux build for $arch yet (only x86_64)."
    say "Downloading Medipulator…"
    curl -fL --progress-bar "$URL/medipulator-linux-x86_64.tar.gz" -o "$tmp/m.tar.gz" ||
        fail "Couldn't download it. Is there a release yet? https://github.com/$REPO/releases"
    tar -xzf "$tmp/m.tar.gz" -C "$tmp"
    dest="${XDG_DATA_HOME:-$HOME/.local/share}/medipulator/app"
    mkdir -p "$dest" "$HOME/.local/bin"
    cp "$tmp"/medipulator-linux-x86_64/medipulator "$dest/medipulator.new"
    mv -f "$dest/medipulator.new" "$dest/medipulator"
    ln -sf "$dest/medipulator" "$HOME/.local/bin/medipulator"
    "$dest/medipulator" install >/dev/null ||
        fail "It downloaded but won't start here. (The build needs glibc 2.39: Fedora 40, Ubuntu 24.04 or newer.)"
    say "Installed: it's in your apps, and in Nautilus under right-click → Scripts → Medipulator."

    if ! command -v ffmpeg >/dev/null 2>&1; then
        echo
        say "Medipulator needs ffmpeg, which isn't installed. On Fedora:"
        echo "    sudo dnf install https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-\$(rpm -E %fedora).noarch.rpm"
        echo "    sudo dnf install ffmpeg"
        echo "  On Ubuntu/Debian:  sudo apt install ffmpeg"
    elif ! ffmpeg -hide_banner -encoders 2>/dev/null | grep -q libx264; then
        echo
        say "Your ffmpeg can't make H.264 (most presets need it). On Fedora, swap in RPM Fusion's:"
        echo "    sudo dnf install https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-\$(rpm -E %fedora).noarch.rpm"
        echo "    sudo dnf swap ffmpeg-free ffmpeg --allowerasing"
    fi
    ;;

Darwin)
    [ "$(uname -m)" = arm64 ] || fail "There's only an Apple-silicon (M1 or newer) build so far."
    say "Downloading Medipulator…"
    curl -fL --progress-bar "$URL/Medipulator-macos-arm64.dmg" -o "$tmp/m.dmg" ||
        fail "Couldn't download it. Is there a release yet? https://github.com/$REPO/releases"
    hdiutil attach -nobrowse -quiet -mountpoint "$tmp/vol" "$tmp/m.dmg"
    apps=/Applications
    [ -w "$apps" ] || { apps="$HOME/Applications"; mkdir -p "$apps"; }
    rm -rf "$apps/Medipulator.app"
    cp -R "$tmp/vol/Medipulator.app" "$apps/"
    hdiutil detach -quiet "$tmp/vol"
    # Not downloaded by a browser, but just in case: no "unidentified
    # developer" block on first opening.
    xattr -dr com.apple.quarantine "$apps/Medipulator.app" 2>/dev/null || true
    say "Installed in $apps. Open it from Launchpad or Spotlight."

    if ! command -v ffmpeg >/dev/null 2>&1 && [ ! -x /opt/homebrew/bin/ffmpeg ]; then
        echo
        say "Medipulator needs ffmpeg. With Homebrew (https://brew.sh):"
        echo "    brew install ffmpeg"
    fi
    ;;

*)
    fail "This installer is for Linux and macOS. On Windows, download Medipulator-windows.zip from https://github.com/$REPO/releases/latest"
    ;;
esac
