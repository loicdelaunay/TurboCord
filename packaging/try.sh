#!/usr/bin/env bash
# Starts what people download, on Linux and macOS: does a window open, and stay?
#
#   try.sh <dist> <version> <x86_64|aarch64> <folder for the pictures>
#
# On Linux: needs Xvfb, xdotool, ImageMagick and a Vulkan driver.
set -euo pipefail

dist=$(cd "$1" && pwd) version=$2 arch=$3
mkdir -p "$4" && pictures=$(cd "$4" && pwd)
work=$(mktemp -d)
pid=
trap '[ -z "$pid" ] || kill "$pid" 2>/dev/null || true; rm -rf "$work"' EXIT

# try <name> <command…>
try() {
  local name=$1 seen=
  shift
  echo "== $name"
  [ "$("$@" --version | tee /dev/stderr)" = "TurboCord $version" ]
  TURBOCORD_DATA_DIR="$work/data-$name" "$@" > "$work/$name.log" 2>&1 &
  pid=$!
  for _ in $(seq 30); do
    sleep 1
    kill -0 "$pid" 2>/dev/null || break
    # macOS has no such tool: there, staying open is the only sign.
    if [ "$(uname)" = Darwin ] || xdotool search --name TurboCord > /dev/null 2>&1; then
      seen=$((${seen:-0} + 1))
    fi
    [ "${seen:-0}" -lt 15 ] || break
  done
  if [ "$(uname)" = Darwin ]; then
    screencapture -x "$pictures/$name.png" || echo "no picture of the screen"
  else
    import -window root "$pictures/$name.png"
    # A window that opens may still be black.
    if [ "$(identify -format %k "$pictures/$name.png")" -lt 100 ]; then
      echo "error: $name shows nothing" >&2
      exit 1
    fi
  fi
  cat "$work/$name.log"
  if [ "${seen:-0}" -lt 15 ] || ! kill -0 "$pid" 2>/dev/null; then
    echo "error: $name did not open a window, or did not stay" >&2
    exit 1
  fi
  kill "$pid"
  wait "$pid" || true
  pid=
}

if [ "$(uname)" = Darwin ]; then
  ditto -x -k "$dist/TurboCord-$version-macos-$arch.zip" "$work"
  codesign --verify --strict "$work/TurboCord.app"
  try "macos-$arch" "$work/TurboCord.app/Contents/MacOS/turbocord"
else
  export DISPLAY=:96
  Xvfb "$DISPLAY" -screen 0 1280x800x24 > /dev/null 2>&1 &
  screen=$!
  trap 'kill "$screen" $pid 2>/dev/null || true; rm -rf "$work"' EXIT
  tar -C "$work" -xzf "$dist/TurboCord-$version-linux-$arch.tar.gz"
  try archive "$work/TurboCord-$version-linux-$arch/turbocord"
  cp "$dist/TurboCord-$version-linux-$arch.AppImage" "$work/TurboCord.AppImage"
  chmod +x "$work/TurboCord.AppImage"
  # Build machines have no FUSE.
  export APPIMAGE_EXTRACT_AND_RUN=1
  try appimage "$work/TurboCord.AppImage"
fi
