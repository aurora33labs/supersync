#!/bin/sh
# Renders the README images (English and Spanish) from images.html with headless Chrome.
# Usage: docs/img/src/render.sh    (CHROME=/path/to/chrome to pick another browser)
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
CHROME="${CHROME:-$(command -v google-chrome || command -v chromium || echo "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")}"
profile="$(mktemp -d)"
trap 'rm -rf "$profile"' EXIT
for item in cover:640 how-it-works:680 versions:500; do
  scene="${item%:*}"; height="${item#*:}"
  for lang in en es; do
    out="$here/../$scene.png"
    [ "$lang" = es ] && out="$here/../$scene.es.png"
    "$CHROME" --headless=new --disable-gpu --hide-scrollbars --allow-file-access-from-files \
      --user-data-dir="$profile" --window-size=1600,$height --virtual-time-budget=2000 \
      --screenshot="$out" "file://$here/images.html?scene=$scene&lang=$lang" >/dev/null 2>&1
    echo "$out"
  done
done
