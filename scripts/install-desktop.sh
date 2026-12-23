#!/usr/bin/env bash
# Install a desktop launcher + icons for the current user so Transmute appears
# in the application menu and can be chosen in "Open With" dialogs.
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APPS="${XDG_DATA_HOME:-${HOME}/.local/share}/applications"
ICONS="${XDG_DATA_HOME:-${HOME}/.local/share}/icons/hicolor"

mkdir -p "${APPS}"
chmod +x "${DIR}/run.sh" "${DIR}/main.py" 2>/dev/null || true

# Fill in the absolute launcher path (and escape characters special to sed).
RUN_ESCAPED="$(printf '%s' "${DIR}/run.sh" | sed -e 's/[\\&|]/\\&/g')"
sed "s|@EXEC@|${RUN_ESCAPED}|g" "${DIR}/packaging/transmute.desktop" > "${APPS}/transmute.desktop"
chmod 644 "${APPS}/transmute.desktop"

for size in 16 24 32 48 64 128 256 512; do
    src="${DIR}/packaging/icons/transmute-${size}.png"
    if [[ -f "${src}" ]]; then
        install -Dm644 "${src}" "${ICONS}/${size}x${size}/apps/transmute.png"
    fi
done
install -Dm644 "${DIR}/transmute/assets/app-icon.svg" "${ICONS}/scalable/apps/transmute.svg"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "${APPS}" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t "${ICONS}" >/dev/null 2>&1 || true
fi
if command -v desktop-file-validate >/dev/null 2>&1; then
    desktop-file-validate "${APPS}/transmute.desktop" || true
fi

echo "==> Installed desktop launcher: ${APPS}/transmute.desktop"
echo "    Launch it from your application menu or with: gtk-launch transmute"
