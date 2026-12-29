#!/bin/sh
# Prints what docs/CHANGELOG.md says of a version, or fails.
#
#   notes.sh <version>
set -eu
notes=$(awk -v title="## $1" '
  /^## / { found = ($0 == title || index($0, title " ") == 1); next }
  found' "$(dirname "$0")/../docs/CHANGELOG.md")
[ -n "$notes" ] || { echo "error: docs/CHANGELOG.md says nothing of $1" >&2; exit 1; }
printf '%s\n' "$notes" | sed '/./,$!d'
