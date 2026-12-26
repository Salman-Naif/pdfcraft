#!/usr/bin/env bash
# Install the simulator build, open a PDF in it, and check that the page took it. Leaves
# screenshots and the log in smoke/.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
APP=ai.storyteller.pdfcraft
mkdir -p smoke
sim="$(xcrun simctl list devices available -j | python3 -c '
import json, sys
phones = [d for r, ds in sorted(json.load(sys.stdin)["devices"].items()) if "iOS" in r for d in ds if d["name"].startswith("iPhone")]
print(phones[-1]["udid"])')"
xcrun simctl boot "$sim" || true
xcrun simctl bootstatus "$sim" -b
started="$(date '+%Y-%m-%d %H:%M:%S')"
app_log() { xcrun simctl spawn "$sim" log show --start "$started" --info --predicate "subsystem == \"$APP\"" 2>/dev/null; }
trap 'app_log > smoke/ios-log.txt || true' EXIT
wait_for() {
  for _ in $(seq 40); do
    if app_log | grep -q "$1"; then return 0; fi
    sleep 3
  done
  echo "error: \"$1\" never appeared" >&2
  app_log | tail -50 >&2
  xcrun simctl io "$sim" screenshot smoke/ios-failure.png || true
  return 1
}
xcrun simctl install "$sim" mobile/ios/build/Build/Products/Debug-iphonesimulator/PdfCraft.app
xcrun simctl launch "$sim" "$APP"
wait_for "page ready"
sleep 5
xcrun simctl io "$sim" screenshot smoke/ios-home.png

# The simulator reads the Mac's files; the debug build takes one from its arguments.
xcrun simctl launch --terminate-running-process "$sim" "$APP" -openFile "$PWD/crates/ui-egui/tests/data/form.pdf"
wait_for "served incoming file"
sleep 8
xcrun simctl io "$sim" screenshot smoke/ios-document.png
if app_log | grep -i 'process gone'; then exit 1; fi
echo "ok"
