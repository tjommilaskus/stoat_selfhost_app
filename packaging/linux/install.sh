#!/usr/bin/env bash
# Installs a locally built binary for the current user. No root, no package manager.
set -euo pipefail
cd "$(dirname "$0")/../.."

cargo build --release
install -Dm755 target/release/stoatapp        "$HOME/.local/bin/stoatapp"
install -Dm644 packaging/linux/stoat.desktop  "$HOME/.local/share/applications/stoat.desktop"
install -Dm644 packaging/linux/stoat.png      "$HOME/.local/share/icons/hicolor/256x256/apps/stoat.png"
update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true

echo "installed to ~/.local/bin/stoatapp"
echo "ensure ~/.local/bin is on PATH"
