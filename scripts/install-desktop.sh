#!/usr/bin/env bash
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APPIMAGE="${1:-$DIR/Transmute-x86_64.AppImage}"
if [[ ! -x "$APPIMAGE" ]]; then
  echo "AppImage not found or not executable: $APPIMAGE" >&2
  echo "Build it with ./scripts/build-rust-appimage.sh first." >&2
  exit 1
fi

BIN_DIR="$HOME/.local/bin"
APP_DIR="$HOME/.local/share/applications"
ICON_DIR="$HOME/.local/share/icons/hicolor/256x256/apps"
mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR"
install -m755 "$APPIMAGE" "$BIN_DIR/transmute"
install -m644 "$DIR/assets/app-icon.png" "$ICON_DIR/transmute.png"
sed -e "s|^Exec=@EXEC@.*|Exec=$BIN_DIR/transmute %F|" \
    -e "s|^Icon=.*|Icon=$ICON_DIR/transmute.png|" \
    "$DIR/packaging/transmute.desktop" > "$APP_DIR/transmute.desktop"
update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
printf 'Installed Transmute desktop launcher: %s\n' "$APP_DIR/transmute.desktop"
