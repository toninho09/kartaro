#!/usr/bin/env bash
# Makes the screenshots of the landing page from docs/images. `make docs-shots` runs it at its end.
# The page tells which images it uses: `assets/img/<name>.webp` in index.html is a copy of
# docs/images/<name>.png. To add a screenshot to the page, write it in index.html.
set -euo pipefail
cd "$(dirname "$0")/.."
# Reads the image names in `landingpage/index.html` and makes the webp files.
command -v magick >/dev/null || { echo "landing-images: install ImageMagick to update landingpage/assets/img" >&2; exit 1; }
names=$(grep -o 'assets/img/[a-z-]*\.webp' landingpage/index.html | sed 's#.*/##; s#\.webp$##' | sort -u)
for name in $names; do
    [ -f "docs/images/$name.png" ] || { echo "landing-images: docs/images/$name.png does not exist" >&2; exit 1; }
    magick "docs/images/$name.png" -strip -quality 82 -define webp:method=6 "landingpage/assets/img/$name.webp"
done
echo "landing-images: ok"
