#!/usr/bin/env bash
# Assembles target/release/Stoat.app from an already-built binary.
#
# A real bundle is not cosmetic on macOS: it is what makes NSMicrophoneUsageDescription
# apply (voice is killed without it) and what gives notifications a bundle identifier
# instead of the "use_default" placeholder that pops an application picker.
set -euo pipefail
cd "$(dirname "$0")/../.."

APP="target/release/Stoat.app"
cargo build --release

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/stoatapp        "$APP/Contents/MacOS/stoatapp"
cp packaging/macos/Info.plist     "$APP/Contents/Info.plist"
cp packaging/macos/Stoat.icns     "$APP/Contents/Resources/Stoat.icns"

# Ad-hoc signature. Unsigned bundles are refused outright on Apple Silicon; this is
# enough to run locally, but not enough to hand to someone else without them
# right-clicking -> Open (or `xattr -dr com.apple.quarantine Stoat.app`).
codesign --force --deep --sign - "$APP"

echo "built $APP"
codesign --verify --verbose=1 "$APP" 2>&1 | sed 's/^/  /'
