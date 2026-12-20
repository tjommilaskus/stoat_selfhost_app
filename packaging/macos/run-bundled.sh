#!/usr/bin/env bash
# Cargo runner on macOS (see .cargo/config.toml): `cargo run` starts the app from inside a
# minimal Stoat.app next to the binary instead of as a bare executable.
#
# GPUI registers for system notifications at startup, and UserNotifications throws
# ("bundleProxyForCurrentProcess is nil") when the process has no bundle, killing the app
# before its first frame. The bundle's Info.plist also carries the microphone usage string
# voice needs. Test binaries and anything else run untouched.
set -euo pipefail
bin="$1"; shift
[ "$(basename "$bin")" = stoatapp ] || exec "$bin" "$@"

root="$(cd "$(dirname "$0")/../.." && pwd)"
app="$(dirname "$bin")/Stoat.app"
mkdir -p "$app/Contents/MacOS"
cp "$root/packaging/macos/Info.plist" "$app/Contents/Info.plist"
cp "$bin" "$app/Contents/MacOS/stoatapp"
exec "$app/Contents/MacOS/stoatapp" "$@"
