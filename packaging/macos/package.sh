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

contents="$work/TurboCord.app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
install -m755 "$binary" "$contents/MacOS/turbocord"
cp "$packaging/icon.icns" "$contents/Resources/icon.icns"
# The numbers macOS accepts have no pre-release part.
sed -e "s/@VERSION@/${version%%-*}/" -e "s/@MINIMUM@/${MACOSX_DEPLOYMENT_TARGET:-11.0}/" \
  "$packaging/macos/Info.plist" > "$contents/Info.plist"
plutil -lint "$contents/Info.plist"

# Ad hoc: Apple Silicon refuses unsigned code. It says nothing about the author,
# so the first launch still needs a confirmation. See docs/RELEASING.md.
codesign --force --sign - --timestamp=none "$work/TurboCord.app"
codesign --verify --strict "$work/TurboCord.app"

ditto -c -k --keepParent "$work/TurboCord.app" "$out/TurboCord-$version-macos-$arch.zip"
# Without this, tar adds `._` files that break the signature.
COPYFILE_DISABLE=1 tar -C "$work" -czf "$out/update-$version-macos-$arch.tar.gz" TurboCord.app
