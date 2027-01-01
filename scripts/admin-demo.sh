#!/usr/bin/env bash
# Makes the demo of the admin panel, a folder of plain files that any web server can serve:
#   bash scripts/admin-demo.sh [<folder>]      (default: <target>/docs-site/admin-demo)
#
# It is the panel's own page from crates/admin/web with crates/admin/demo before it, which
# answers in the page what a server would. The Docs workflow puts it in the documentation
# site.
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-${CARGO_TARGET_DIR:-target}/docs-site/admin-demo}"

rm -rf "$out"
mkdir -p "$out/demo" "$out/fonts"
cp -r crates/admin/web/. "$out/"
cp crates/admin/demo/* "$out/demo/"
cp docs/theme/fonts/WixMadeforText.woff2 "$out/fonts/text.woff2"
cp docs/theme/fonts/RobotoMono.woff2 "$out/fonts/mono.woff2"
cp branding/placewright.svg "$out/logo.svg"
cp fixtures/places/19-car-driving/icon.png "$out/icon.png"

# The demo's own script comes before the page's, and its line before the panel.
sed -i.before \
    -e 's|^<script type="module" src="page.js"></script>$|<link rel="stylesheet" href="demo/demo.css">\n<script type="module" src="demo/start.js"></script>\n&|' \
    -e 's|^<div id="page"></div>$|<div class="demo-note"><span><b>This is a demo.</b> Try anything: the game is made up, and only you see what you do.</span><button type="button" id="start-over">Start over</button><a href="../admin-panel.html">How to get it</a></div>\n&|' \
    "$out/index.html"
rm "$out/index.html.before"
for part in demo/start.js start-over; do
    grep -q "$part" "$out/index.html" || { echo "admin-demo: index.html has no place for $part" >&2; exit 1; }
done
echo "$out"
