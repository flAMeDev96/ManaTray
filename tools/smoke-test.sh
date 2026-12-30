#!/usr/bin/env bash
# Starts a built ManaTray with the panel open, waits a moment and checks that it
# is still running. Saves a picture of the screen. Used by the CI for macOS and
# Linux, where nobody can look at the app; needs a graphical session (Linux: Xvfb).
#
# Usage: bash tools/smoke-test.sh PROGRAM PICTURE.png
set -euo pipefail
program=$1
picture=$2

"$program" --show &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
# Longer than the 10 s ManaTray waits for a tray (see check_for_tray in app.rs).
sleep 20

if [[ $(uname -s) == Darwin ]]; then
    screencapture -x "$picture" || echo "No picture: screen recording is not allowed here."
else
    import -window root "$picture"
fi
if ! kill -0 "$pid" 2>/dev/null; then
    wait "$pid" || echo "ManaTray ended with exit code $?" >&2
    echo "ManaTray did not stay open." >&2
    exit 1
fi
echo "ManaTray is still running after 20 seconds."
