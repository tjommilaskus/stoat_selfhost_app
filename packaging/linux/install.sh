#!/usr/bin/env bash
# Installs Stoat for the current user. No root, no package manager.
#
# Works from either layout, because the same script ships inside the release tarball and
# lives in the repo:
#   - unpacked tarball: the binary and assets sit next to this script
#   - repo checkout:    build first, then take them from target/ and packaging/
set -euo pipefail
cd "$(dirname "$0")"

if [ -x ./stoatapp ]; then
    BIN=./stoatapp
    DESKTOP=./stoat.desktop
    ICON=./stoat.png
else
    cd ../..
    cargo build --release
    BIN=target/release/stoatapp
    DESKTOP=packaging/linux/stoat.desktop
    ICON=packaging/linux/stoat.png
fi

# `install -D` is a GNU extension; mkdir first so this runs anywhere it is tested.
ICONDIR="$HOME/.local/share/icons/hicolor/256x256/apps"
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications" "$ICONDIR"
install -m755 "$BIN"     "$HOME/.local/bin/stoatapp"
install -m644 "$DESKTOP" "$HOME/.local/share/applications/stoat.desktop"
install -m644 "$ICON"    "$ICONDIR/stoat.png"
update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true

echo "installed to ~/.local/bin/stoatapp"
case ":$PATH:" in
    *":$HOME/.local/bin:"*) ;;
    *) echo "warning: ~/.local/bin is not on PATH — add it, or run the binary by full path" ;;
esac
