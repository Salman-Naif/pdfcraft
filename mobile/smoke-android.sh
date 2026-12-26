#!/usr/bin/env bash
# Install the debug app on the running emulator, open a PDF as another app would, and check that
# the page took it. Leaves screenshots and the log in smoke/.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
APP=ai.storyteller.pdfcraft
mkdir -p smoke
trap 'adb logcat -d > smoke/logcat.txt || true' EXIT

adb install -r mobile/android/app/build/outputs/apk/debug/app-debug.apk
adb logcat -c
wait_for() {
  for _ in $(seq 60); do
    if adb logcat -d -s PdfCraft | grep -q "$1"; then return 0; fi
    sleep 2
  done
  echo "error: \"$1\" never appeared" >&2
  adb logcat -d -s PdfCraft AndroidRuntime chromium | tail -50 >&2
  return 1
}
adb shell am start -W -n "$APP/.MainActivity"
wait_for "page ready"
sleep 5
adb exec-out screencap -p > smoke/android-home.png

# A PDF in Downloads, opened through the media store like a file manager does.
adb push crates/ui-egui/tests/data/form.pdf /sdcard/Download/form.pdf
adb shell am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file:///sdcard/Download/form.pdf >/dev/null
sleep 5
id="$(adb shell content query --uri content://media/external/file --projection _id:_display_name | grep 'form.pdf' | sed -E 's/.*_id=([0-9]+).*/\1/' | head -1)"
[ -n "$id" ] || { echo "error: the media store doesn't list form.pdf" >&2; exit 1; }
adb shell am start -W -a android.intent.action.VIEW -t application/pdf -d "content://media/external/file/$id" \
  --grant-read-uri-permission -n "$APP/.MainActivity"
wait_for "served incoming file"
sleep 8
adb exec-out screencap -p > smoke/android-document.png
adb shell pidof "$APP" >/dev/null || { echo "error: the app is gone" >&2; exit 1; }
if adb logcat -d -s PdfCraft | grep -i 'panicked\|process gone'; then exit 1; fi
echo "ok"
