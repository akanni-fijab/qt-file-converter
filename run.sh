#!/usr/bin/env bash
# Launch Transmute using the project's virtualenv.
set -euo pipefail
DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PY="${DIR}/.venv/bin/python"
if [[ ! -x "${PY}" ]]; then
    echo "Transmute's virtualenv is missing. Run ./scripts/setup.sh first." >&2
    exit 1
fi
exec "${PY}" "${DIR}/main.py" "$@"
