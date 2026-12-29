#!/usr/bin/env bash
# Makes the Linux archive and the AppImage out of a built executable.
#
#   package.sh <turbocord> <version> <output folder>
#
# Needs curl and internet access once, for the AppImage tool.
set -euo pipefail

binary=$(realpath "$1") version=$2
mkdir -p "$3" && out=$(realpath "$3")
packaging=$(dirname "$(dirname "$(realpath "$0")")")
id=io.github.loicdelaunay.TurboCord
name="TurboCord-$version-linux-x86_64"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

archive="$work/$name"
mkdir -p "$archive"
install -m755 "$binary" "$archive/turbocord"
install -m644 "$packaging/linux/$id.desktop" "$packaging/../LICENSE" "$packaging/THIRD-PARTY.txt" "$archive/"
install -m644 "$packaging/icon.svg" "$archive/$id.svg"
tar -C "$work" --owner=0 --group=0 -czf "$out/$name.tar.gz" "$name"

# Both tools are pinned: they end up in what users run.
fetch() {
  curl -sSfL --retry 3 -o "$work/$2" "https://github.com/AppImage/$1"
  echo "$3  $work/$2" | sha256sum --check --quiet
}
fetch appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage appimagetool \
  ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
fetch type2-runtime/releases/download/20251108/runtime-x86_64 runtime \
  2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

app="$work/AppDir"
mkdir -p "$app/usr/bin" "$app/usr/share/applications" "$app/usr/share/icons/hicolor/scalable/apps" "$app/usr/share/doc/turbocord"
install -m755 "$binary" "$app/usr/bin/turbocord"
install -m644 "$packaging/linux/$id.desktop" "$app/usr/share/applications/"
install -m644 "$packaging/icon.svg" "$app/usr/share/icons/hicolor/scalable/apps/$id.svg"
install -m644 "$packaging/../LICENSE" "$packaging/THIRD-PARTY.txt" "$app/usr/share/doc/turbocord/"
ln -s usr/bin/turbocord "$app/AppRun"
ln -s "usr/share/applications/$id.desktop" "$app/$id.desktop"
install -m644 "$packaging/icon.png" "$app/$id.png"
ln -s "$id.png" "$app/.DirIcon"

chmod +x "$work/appimagetool"
# Extracting avoids the need for FUSE, which build machines do not have.
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 \
  "$work/appimagetool" --no-appstream --runtime-file "$work/runtime" "$app" "$out/$name.AppImage"
