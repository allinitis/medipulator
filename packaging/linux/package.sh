#!/bin/sh
# A tarball of a release build: unpack anywhere, then ./medipulator install
# puts it in the app grid and Nautilus's menu. ffmpeg comes from the system.
set -eu
cd "$(dirname "$0")/../.."
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# A fixed name, so "the latest release" always has it at the same address.
NAME="medipulator-linux-$(uname -m)"
OUT=target/package
rm -rf "$OUT/$NAME" && mkdir -p "$OUT/$NAME"
cp target/release/medipulator "$OUT/$NAME/"
cat > "$OUT/$NAME/README.txt" <<TXT
Medipulator $VERSION

  ./medipulator install     adds it to the app grid and Nautilus's menu
  ./medipulator FILES…      opens them

Needs ffmpeg (dnf/apt install ffmpeg). Subtitles and transcripts download
their speech model (660 MB) the first time they're used.
TXT
tar -C "$OUT" -czf "$OUT/$NAME.tar.gz" "$NAME"
echo "$OUT/$NAME.tar.gz"
