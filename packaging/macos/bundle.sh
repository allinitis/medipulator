#!/bin/sh
# Builds Medipulator.app and a .dmg from a release build. Run on a Mac:
#   cargo build --release && packaging/macos/bundle.sh
# Unsigned: the first time, right-click → Open (or System Settings →
# Privacy & Security → Open Anyway). ffmpeg comes from Homebrew.
set -eu
cd "$(dirname "$0")/../.."
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
OUT=target/package
APP="$OUT/Medipulator.app"
rm -rf "$APP" && mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/medipulator "$APP/Contents/MacOS/"
cp packaging/icons/medipulator.icns "$APP/Contents/Resources/"
sed "s/VERSION/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
# An ad-hoc signature: needed to run on Apple silicon at all.
codesign --force --deep --sign - "$APP"
# A fixed name, so "the latest release" always has it at the same address.
DMG="$OUT/Medipulator-macos-$(uname -m).dmg"
rm -f "$DMG"
hdiutil create -volname Medipulator -srcfolder "$APP" -ov -format UDZO "$DMG"
echo "$DMG"
