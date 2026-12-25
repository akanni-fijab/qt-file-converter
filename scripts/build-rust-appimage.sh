#!/usr/bin/env bash
# Build a native GPUI Transmute AppImage and desktop integration assets.
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$DIR"

export PATH="$HOME/.cargo/bin:$PATH"
echo "==> Building release binary"
cargo build --release -p transmute-app

APPDIR="$DIR/build/rust-AppDir"
rm -rf "$APPDIR"
mkdir -p \
  "$APPDIR/usr/bin" \
  "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps"

cp "$DIR/target/release/transmute" "$APPDIR/usr/bin/transmute"
cp "$DIR/transmute/assets/app-icon.svg" "$APPDIR/transmute.svg"
cp "$DIR/transmute/assets/app-icon.svg" "$APPDIR/usr/share/icons/hicolor/256x256/apps/transmute.svg"
if command -v magick >/dev/null 2>&1; then
  magick -background none "$APPDIR/transmute.svg" -resize 256x256 "$APPDIR/transmute.png"
elif command -v rsvg-convert >/dev/null 2>&1; then
  rsvg-convert -w 256 -h 256 "$APPDIR/transmute.svg" -o "$APPDIR/transmute.png"
else
  cp "$DIR/packaging/icons/transmute-256.png" "$APPDIR/transmute.png"
fi

sed 's|^Exec=@EXEC@|Exec=transmute|' "$DIR/packaging/transmute.desktop" \
  > "$APPDIR/transmute.desktop"
cp "$APPDIR/transmute.desktop" "$APPDIR/usr/share/applications/transmute.desktop"
ln -sf transmute.png "$APPDIR/.DirIcon"

cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
APPDIR="$(dirname "$(readlink -f "$0")")"
exec "$APPDIR/usr/bin/transmute" "$@"
EOF
chmod +x "$APPDIR/AppRun"

TOOLS="$DIR/build/tools"
mkdir -p "$TOOLS"
APPIMAGETOOL="$TOOLS/appimagetool-x86_64.AppImage"
if [[ ! -x "$APPIMAGETOOL" ]]; then
  curl -fL --retry 3 -o "$APPIMAGETOOL" \
    "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage"
  chmod +x "$APPIMAGETOOL"
fi

echo "==> Building Transmute-x86_64.AppImage"
ARCH=x86_64 "$APPIMAGETOOL" --appimage-extract-and-run \
  "$APPDIR" "$DIR/Transmute-x86_64.AppImage"
chmod +x "$DIR/Transmute-x86_64.AppImage"
ls -lh "$DIR/Transmute-x86_64.AppImage"
