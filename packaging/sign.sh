#!/usr/bin/env bash
# Signs what a release holds, and lists its checksums.
#
#   sign.sh <version> <owner/repo> <trusted.pub> <notes.md> <folder>
#
# The secret key comes from TURBOCORD_SIGNING_KEY. `sign` and `turbocord-plugin` are compiled
# before that: see .github/workflows/release.yml.
set -euo pipefail

version=$1 repo=$2 trusted=$(realpath "$3") notes=$(realpath "$4") dist=$(realpath "$5")
cd "$(dirname "$(realpath "$0")")/.."
sign=${CARGO_TARGET_DIR:-target}/release/examples/sign

"$sign" app \
  --version "$version" --repo "$repo" --out "$dist" \
  --notes "$notes" --published "$(date -u +%Y-%m-%dT%H:%M:%SZ)" --trusted "$trusted" \
  --asset "linux-x86_64=$dist/TurboCord-$version-linux-x86_64.tar.gz" \
  --asset "linux-x86_64-appimage=$dist/TurboCord-$version-linux-x86_64.AppImage" \
  --asset "windows-x86_64=$dist/update-$version-windows-x86_64.tar.gz" \
  --asset "macos-aarch64=$dist/update-$version-macos-aarch64.tar.gz" \
  --asset "macos-x86_64=$dist/update-$version-macos-x86_64.tar.gz"
"$sign" verify --trusted "$trusted" "$dist/turbocord.json"

key=$(mktemp)
trap 'rm -f "$key"' EXIT
printf '%s\n' "$TURBOCORD_SIGNING_KEY" > "$key"
unset TURBOCORD_SIGNING_KEY
scripts/build-extensions.sh "$key" "v$version"
# `deleted-messages` is an example: the application does the same by itself.
cp extensions/typing-everywhere/dist/typing-everywhere.* "$dist/"
