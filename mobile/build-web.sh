#!/usr/bin/env bash
# Build what the Android and iOS projects bundle: the web app in dist/web, with the licences it
# needs, and the iOS project's icon and version.
#
# Needs: trunk (cargo install trunk --locked) and the wasm32-unknown-unknown target. Set
# CRAFT_FONTS_DIR to a craft-fonts checkout for Arabic, Japanese, Chinese, … (see the README).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../packaging/env.sh"

if [ "${1:-}" != "--skip-build" ]; then
  command -v trunk >/dev/null || { echo "error: trunk not found (cargo install trunk --locked)" >&2; exit 1; }
  [ -n "${CRAFT_FONTS_DIR:-}" ] || warn "CRAFT_FONTS_DIR is not set: Arabic, Chinese, Japanese and similar text will show as boxes"
  (cd "$ROOT/apps/pdfcraft-web" && trunk build --release)
fi
SITE="$ROOT/dist/web"
[ -f "$SITE/index.html" ] || { echo "error: $SITE/index.html missing; run without --skip-build" >&2; exit 1; }
mkdir -p "$SITE/licences"
copy_docs "$SITE/licences"

IOS="$ROOT/mobile/ios"
IFS=. read -r major minor patch <<<"$VERSION"
printf 'MARKETING_VERSION = %s\nCURRENT_PROJECT_VERSION = %d\n' "$VERSION" $((major * 1000000 + minor * 1000 + patch)) >"$IOS/Version.xcconfig"
ICON="$IOS/PdfCraft/Assets.xcassets/AppIcon.appiconset/icon.png"
cp "$ROOT/assets/app-icon/pdfcraft-1024.png" "$ICON"
if command -v sips >/dev/null; then
  # The App Store refuses icons with an alpha channel; JPEG has none.
  flat="$(mktemp -d)/icon.jpg"
  sips -s format jpeg -s formatOptions 100 "$ICON" --out "$flat" >/dev/null
  sips -s format png "$flat" --out "$ICON" >/dev/null
fi
echo "ready: $SITE"
