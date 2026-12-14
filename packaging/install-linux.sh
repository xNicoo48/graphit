#!/bin/sh
# Installs Graphit for the current user (no root needed).
set -eu
cd "$(dirname "$0")"
BIN="$HOME/.local/bin"
APPS="$HOME/.local/share/applications"
ICONS="$HOME/.local/share/icons/hicolor/512x512/apps"
mkdir -p "$BIN" "$APPS" "$ICONS"
install -m 755 graphit "$BIN/graphit"
install -m 644 graphit.png "$ICONS/graphit.png"
sed "s|^Exec=graphit|Exec=$BIN/graphit|" graphit.desktop > "$APPS/graphit.desktop"
echo "Graphit is installed and shows up in the app menu."
