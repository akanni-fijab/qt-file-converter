#!/usr/bin/env bash
# One-command setup for Transmute:
#   1. creates .venv and installs PyQt6, then
#   2. installs portable ImageMagick, Pandoc and Typst (no sudo needed), and
#   3. installs the desktop launcher and icons for the current user.
#
# Usage: ./scripts/setup.sh [--skip-backends] [--skip-desktop]
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${DIR}"

SKIP_BACKENDS=0
SKIP_DESKTOP=0
for arg in "$@"; do
    case "${arg}" in
        --skip-backends) SKIP_BACKENDS=1 ;;
        --skip-desktop) SKIP_DESKTOP=1 ;;
        -h|--help)
            echo "Usage: ./scripts/setup.sh [--skip-backends] [--skip-desktop]"
            exit 0
            ;;
        *) echo "Unknown option: ${arg}" >&2; exit 2 ;;
    esac
done

PY="${DIR}/.venv/bin/python"
if [[ ! -x "${PY}" ]]; then
    echo "==> Creating virtualenv in ${DIR}/.venv"
    if command -v uv >/dev/null 2>&1; then
        uv venv "${DIR}/.venv" --python python3
    else
        python3 -m venv "${DIR}/.venv"
    fi
fi

echo "==> Installing Python dependencies"
if command -v uv >/dev/null 2>&1; then
    uv pip install --python "${PY}" -r "${DIR}/requirements.txt"
else
    "${PY}" -m pip install --quiet --upgrade pip
    "${PY}" -m pip install -r "${DIR}/requirements.txt"
fi

if [[ "${SKIP_BACKENDS}" -eq 0 ]]; then
    "${DIR}/scripts/install-backends.sh"
fi

if [[ "${SKIP_DESKTOP}" -eq 0 ]]; then
    "${DIR}/scripts/install-desktop.sh"
fi

echo
echo "Setup complete. Launch Transmute with:"
echo "    ./run.sh"
