#!/usr/bin/env bash
# Makes TurboCord.app out of a built executable. Runs on macOS only.
#
#   package.sh <turbocord> <version> <aarch64|x86_64> <output folder>
#
# Writes the .zip people download and the .tar.gz the app updates itself with.
set -euo pipefail

binary=$1 version=$2 arch=$3
mkdir -p "$4" && out=$(cd "$4" && pwd)
packaging=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# These only exist since macOS 14.2: a program that asks the system for them does not start before.
# See crates/audio/src/system/old_macos.rs.
if nm -u "$binary" | grep '_AudioHardware[A-Za-z]*ProcessTap'; then
  echo "error: the program would not start on macOS ${MACOSX_DEPLOYMENT_TARGET:-11.0}" >&2
  exit 1
fi

# Nor without these, which it only uses to share pictures: see crates/app/build.rs.
if otool -L "$binary" | grep -E '(ScreenCaptureKit|VideoToolbox|AVFoundation)\.framework' | grep -v 'weak)'; then
  echo "error: the program would not start where these are missing or older" >&2
  exit 1
fi

contents="$work/TurboCord.app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
install -m755 "$binary" "$contents/MacOS/turbocord"
cp "$packaging/icon.icns" "$packaging/../LICENSE" "$packaging/THIRD-PARTY.txt" "$contents/Resources/"
cp -R "$packaging/macos/fr.lproj" "$contents/Resources/"
# The numbers macOS accepts have no pre-release part.
sed -e "s/@VERSION@/${version%%-*}/" -e "s/@MINIMUM@/${MACOSX_DEPLOYMENT_TARGET:-11.0}/" \
  "$packaging/macos/Info.plist" > "$contents/Info.plist"
plutil -lint "$contents/Info.plist" "$contents/Resources/fr.lproj/InfoPlist.strings"

# Ad hoc: Apple Silicon refuses unsigned code. It says nothing about the author,
# so the first launch still needs a confirmation. See docs/RELEASING.md.
codesign --force --sign - --timestamp=none --entitlements "$packaging/macos/entitlements.plist" \
  "$work/TurboCord.app"
codesign --verify --strict "$work/TurboCord.app"

ditto -c -k --keepParent "$work/TurboCord.app" "$out/TurboCord-$version-macos-$arch.zip"
# Without this, tar adds `._` files that break the signature.
COPYFILE_DISABLE=1 tar -C "$work" -czf "$out/update-$version-macos-$arch.tar.gz" TurboCord.app
