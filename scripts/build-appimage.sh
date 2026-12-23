#!/usr/bin/env bash
# Build a standalone QtFileConverter-x86_64.AppImage with PyInstaller + appimagetool.
#
# The AppImage bundles Python, PyQt6, the app's fonts and icons. The conversion
# backends (FFmpeg, ImageMagick, Pandoc) are still resolved from the host system
# (see transmute/backends.py) — install them with your package manager, or run
# scripts/install-backends.sh for portable copies.
#
# Usage: ./scripts/build-appimage.sh
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${DIR}"

PY="${DIR}/.venv/bin/python"
if [[ ! -x "${PY}" ]]; then
    echo "==> Creating virtualenv in ${DIR}/.venv"
    if command -v uv >/dev/null 2>&1; then
        uv venv "${DIR}/.venv" --python python3
    else
        python3 -m venv "${DIR}/.venv"
    fi
fi

echo "==> Installing PyQt6 + PyInstaller into .venv"
if command -v uv >/dev/null 2>&1; then
    uv pip install --python "${PY}" -r "${DIR}/requirements.txt" pyinstaller
else
    "${PY}" -m pip install -r "${DIR}/requirements.txt" pyinstaller
fi

echo "==> Running PyInstaller (onedir)"
rm -rf "${DIR}/build/dist" "${DIR}/build/pyinstaller"
# Linux --add-data separator is ':'; dest is relative to the bundle root
# (_MEIPASS), so fonts/icons land at transmute/assets/... inside the bundle.
# The source must be absolute because --specpath changes the base directory.
"${PY}" -m PyInstaller --noconfirm --clean --onedir \
    --name QtFileConverter \
    --distpath "${DIR}/build/dist" \
    --workpath "${DIR}/build/pyinstaller" \
    --specpath "${DIR}/build" \
    --add-data "${DIR}/transmute/assets:transmute/assets" \
    main.py

echo "==> Assembling AppDir"
APPDIR="${DIR}/build/AppDir"
rm -rf "${APPDIR}"
mkdir -p "${APPDIR}/usr/bin" \
         "${APPDIR}/usr/share/applications" \
         "${APPDIR}/usr/share/icons/hicolor/256x256/apps"
cp -r "${DIR}/build/dist/QtFileConverter" "${APPDIR}/usr/bin/QtFileConverter"

# Desktop entry at the AppDir root (Exec points at the bundled binary) and in
# usr/share/applications, plus a root icon matching Icon= in the desktop file.
sed 's|^Exec=qt-file-converter|Exec=QtFileConverter|' \
    "${DIR}/packaging/qt-file-converter.desktop" > "${APPDIR}/qt-file-converter.desktop"
cp "${DIR}/packaging/qt-file-converter.desktop" \
   "${APPDIR}/usr/share/applications/qt-file-converter.desktop"
cp "${DIR}/packaging/icons/transmute-256.png" "${APPDIR}/qt-file-converter.png"
cp "${DIR}/packaging/icons/transmute-256.png" \
   "${APPDIR}/usr/share/icons/hicolor/256x256/apps/qt-file-converter.png"
ln -sf qt-file-converter.png "${APPDIR}/.DirIcon"

cat > "${APPDIR}/AppRun" <<'EOF'
#!/bin/sh
APPDIR="$(dirname "$(readlink -f "$0")")"
exec "${APPDIR}/usr/bin/QtFileConverter/QtFileConverter" "$@"
EOF
chmod +x "${APPDIR}/AppRun"

echo "==> Downloading appimagetool (if needed)"
TOOLS="${DIR}/build/tools"
mkdir -p "${TOOLS}"
APPIMAGETOOL="${TOOLS}/appimagetool-x86_64.AppImage"
if [[ ! -x "${APPIMAGETOOL}" ]]; then
    curl -fL --retry 3 -o "${APPIMAGETOOL}" \
        "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage"
    chmod +x "${APPIMAGETOOL}"
fi

echo "==> Building QtFileConverter-x86_64.AppImage"
ARCH=x86_64 "${APPIMAGETOOL}" --appimage-extract-and-run \
    "${APPDIR}" "${DIR}/QtFileConverter-x86_64.AppImage"
chmod +x "${DIR}/QtFileConverter-x86_64.AppImage"
ls -lh "${DIR}/QtFileConverter-x86_64.AppImage"
echo "Done: ${DIR}/QtFileConverter-x86_64.AppImage"
