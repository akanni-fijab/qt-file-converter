#!/usr/bin/env bash
# Install portable copies of ImageMagick, Pandoc, Typst and Real-ESRGAN into
#   ~/.local/share/transmute/backends
# without root privileges. Transmute searches that folder automatically.
#
# FFmpeg and ffprobe are not bundled here; install them with your system
# package manager (e.g. `sudo pacman -S ffmpeg` or `sudo apt install ffmpeg`).
set -euo pipefail

IM_VERSION="7.1.2-38"
PANDOC_VERSION="3.15"
TYPST_VERSION="0.15.1"
BASE_URL="https://github.com"

ROOT="${TRANSMUTE_BACKEND_ROOT:-${HOME}/.local/share/transmute/backends}"
OPT="${ROOT}/opt"
BIN="${ROOT}/bin"
CACHE="${XDG_CACHE_HOME:-${HOME}/.cache}/transmute/downloads"

die() { echo "error: $*" >&2; exit 1; }
info() { echo "==> $*"; }

command -v tar >/dev/null 2>&1 || die "tar is required."
mkdir -p "${OPT}" "${BIN}" "${CACHE}"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/transmute-backends.XXXXXX")"
trap 'rm -rf "${TMP}"' EXIT

# -- Detect architecture ----------------------------------------------------
MACHINE="$(uname -m)"
case "${MACHINE}" in
    x86_64|amd64)
        IM_ARCH="linux-x64"
        PANDOC_ARCH="amd64"
        TYPST_ARCH="x86_64-unknown-linux-musl"
        ;;
    aarch64|arm64)
        IM_ARCH="linux-arm64"
        PANDOC_ARCH="arm64"
        TYPST_ARCH="aarch64-unknown-linux-musl"
        ;;
    *)
        die "unsupported CPU architecture '${MACHINE}'. Install ImageMagick, Pandoc, Typst and FFmpeg with your package manager instead."
        ;;
esac

download() {
    # download <url> <archive-name>  -> leaves the file in ${CACHE}/<archive-name>
    local url="$1" name="$2" dest="${CACHE}/$2"
    if [[ -s "${dest}" ]]; then
        echo "    using cached ${name}"
        return 0
    fi
    echo "    downloading ${url}"
    if command -v curl >/dev/null 2>&1; then
        curl -fL --retry 3 --retry-delay 2 --connect-timeout 20 -o "${dest}.part" "${url}" \
            || die "download failed: ${url}"
    elif command -v wget >/dev/null 2>&1; then
        wget -q --show-progress -O "${dest}.part" "${url}" || die "download failed: ${url}"
    else
        die "curl or wget is required to download backends."
    fi
    mv -f "${dest}.part" "${dest}"
}

first_dir() {
    find "$1" -mindepth 1 -maxdepth 1 -type d | head -n 1
}

# -- ImageMagick ------------------------------------------------------------
IM_NAME="ImageMagick-${IM_VERSION}-portable-Q16-${IM_ARCH}"
IM_URL="${BASE_URL}/ImageMagick/ImageMagick/releases/download/${IM_VERSION}/${IM_NAME}.tar.xz"
info "ImageMagick ${IM_VERSION}"
download "${IM_URL}" "${IM_NAME}.tar.xz"
mkdir -p "${TMP}/im"
tar -xJf "${CACHE}/${IM_NAME}.tar.xz" -C "${TMP}/im"
IM_TOP="$(first_dir "${TMP}/im")"
[[ -n "${IM_TOP}" && -x "${IM_TOP}/bin/magick" ]] || die "unexpected ImageMagick archive layout."
rm -rf "${OPT}/imagemagick"
mv "${IM_TOP}" "${OPT}/imagemagick"
ln -sfn "${OPT}/imagemagick/bin/magick" "${BIN}/magick"

# -- Pandoc -----------------------------------------------------------------
PANDOC_NAME="pandoc-${PANDOC_VERSION}"
PANDOC_URL="${BASE_URL}/jgm/pandoc/releases/download/${PANDOC_VERSION}/${PANDOC_NAME}-linux-${PANDOC_ARCH}.tar.gz"
info "Pandoc ${PANDOC_VERSION}"
download "${PANDOC_URL}" "${PANDOC_NAME}-linux-${PANDOC_ARCH}.tar.gz"
mkdir -p "${TMP}/pandoc"
tar -xzf "${CACHE}/${PANDOC_NAME}-linux-${PANDOC_ARCH}.tar.gz" -C "${TMP}/pandoc"
PANDOC_TOP="${TMP}/pandoc/${PANDOC_NAME}"
[[ -x "${PANDOC_TOP}/bin/pandoc" ]] || die "unexpected Pandoc archive layout."
rm -rf "${OPT}/pandoc"
mkdir -p "${OPT}/pandoc"
mv "${PANDOC_TOP}/bin" "${OPT}/pandoc/bin"
if [[ -d "${PANDOC_TOP}/share" ]]; then
    mv "${PANDOC_TOP}/share" "${OPT}/pandoc/share"
fi
ln -sfn "${OPT}/pandoc/bin/pandoc" "${BIN}/pandoc"

# -- Typst (used as Pandoc's PDF engine) ------------------------------------
TYPST_NAME="typst-${TYPST_ARCH}"
TYPST_URL="${BASE_URL}/typst/typst/releases/download/v${TYPST_VERSION}/${TYPST_NAME}.tar.xz"
info "Typst ${TYPST_VERSION}"
download "${TYPST_URL}" "${TYPST_NAME}.tar.xz"
mkdir -p "${TMP}/typst"
tar -xJf "${CACHE}/${TYPST_NAME}.tar.xz" -C "${TMP}/typst"
TYPST_TOP="$(first_dir "${TMP}/typst")"
[[ -n "${TYPST_TOP}" && -x "${TYPST_TOP}/typst" ]] || die "unexpected Typst archive layout."
rm -rf "${OPT}/typst"
mv "${TYPST_TOP}" "${OPT}/typst"
ln -sfn "${OPT}/typst/typst" "${BIN}/typst"

# -- Real-ESRGAN (AI image upscaling, needs a Vulkan GPU driver) --------------
if [[ "${MACHINE}" == "x86_64" || "${MACHINE}" == "amd64" ]]; then
    RESRGAN_NAME="realesrgan-ncnn-vulkan-20220424-ubuntu"
    RESRGAN_URL="${BASE_URL}/xinntao/Real-ESRGAN/releases/download/v0.2.5.0/${RESRGAN_NAME}.zip"
    info "Real-ESRGAN (AI upscaler)"
    command -v unzip > /dev/null 2>&1 || command -v bsdtar > /dev/null 2>&1 || die "unzip or bsdtar is required for Real-ESRGAN."
    download "${RESRGAN_URL}" "${RESRGAN_NAME}.zip"
    mkdir -p "${TMP}/resrgan"
    if command -v unzip > /dev/null 2>&1; then
        unzip -q -o "${CACHE}/${RESRGAN_NAME}.zip" -d "${TMP}/resrgan"
    else
        bsdtar -xf "${CACHE}/${RESRGAN_NAME}.zip" -C "${TMP}/resrgan"
    fi
    [[ -f "${TMP}/resrgan/realesrgan-ncnn-vulkan" && -d "${TMP}/resrgan/models" ]] || die "unexpected Real-ESRGAN archive layout."
    rm -rf "${OPT}/realesrgan"
    mkdir -p "${OPT}/realesrgan"
    mv "${TMP}/resrgan/realesrgan-ncnn-vulkan" "${OPT}/realesrgan/realesrgan-ncnn-vulkan"
    mv "${TMP}/resrgan/models" "${OPT}/realesrgan/models"
    chmod +x "${OPT}/realesrgan/realesrgan-ncnn-vulkan"
    ln -sfn "${OPT}/realesrgan/realesrgan-ncnn-vulkan" "${BIN}/realesrgan-ncnn-vulkan"
else
    echo "Skipping Real-ESRGAN: no prebuilt binary for ${MACHINE}. AI upscaling will be unavailable."
fi

# -- Verify -----------------------------------------------------------------
info "Verifying installed backends"
"${BIN}/magick" -version | head -n 1
"${BIN}/pandoc" --version | head -n 1
"${BIN}/typst" --version | head -n 1

echo
echo "Backends installed in ${ROOT}"
command -v magick >/dev/null 2>&1 || echo "Note: ${BIN} is not on your PATH; Transmute finds it automatically."
if ! command -v ffmpeg >/dev/null 2>&1; then
    echo "FFmpeg was not found on PATH. Install it with your package manager, e.g.:"
    echo "  sudo pacman -S ffmpeg    # Arch"
    echo "  sudo apt install ffmpeg  # Debian / Ubuntu"
    echo "  sudo dnf install ffmpeg  # Fedora"
fi
