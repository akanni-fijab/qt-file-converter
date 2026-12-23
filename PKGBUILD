# Maintainer: Al Hassan Fijabi <alhassanfijabi@proton.me>
pkgname=qt-file-converter
pkgver=1.0.0
pkgrel=1
pkgdesc="Transmute — a polished Linux desktop app for converting images, audio, video and documents"
arch=('any')
url="https://github.com/akanni-fijab/qt-file-converter"
license=('GPL-3.0-only')
depends=('python' 'python-pyqt6' 'ffmpeg' 'imagemagick' 'pandoc')
optdepends=('typst: PDF export for documents (otherwise XeLaTeX/LuaLaTeX/pdfLaTeX etc. are used)')
source=("${pkgname}-${pkgver}.tar.gz::https://github.com/akanni-fijab/qt-file-converter/archive/refs/tags/v${pkgver}.tar.gz")
sha256sums=('SKIP')

package() {
  cd "${srcdir}/${pkgname}-${pkgver}"

  # Application payload
  install -d "${pkgdir}/usr/share/qt-file-converter"
  cp -r transmute main.py "${pkgdir}/usr/share/qt-file-converter/"
  # Drop bytecode caches if any snuck into the source tree
  find "${pkgdir}/usr/share/qt-file-converter" -name '__pycache__' -type d -prune -exec rm -rf {} +

  # Launcher
  install -d "${pkgdir}/usr/bin"
  printf '#!/bin/sh\nexec python3 /usr/share/qt-file-converter/main.py "$@"\n' \
    > "${pkgdir}/usr/bin/${pkgname}"
  chmod 755 "${pkgdir}/usr/bin/${pkgname}"

  # Desktop entry and icons
  install -Dm644 packaging/qt-file-converter.desktop \
    "${pkgdir}/usr/share/applications/qt-file-converter.desktop"
  local size
  for size in 16 24 32 48 64 128 256 512; do
    install -Dm644 "packaging/icons/transmute-${size}.png" \
      "${pkgdir}/usr/share/icons/hicolor/${size}x${size}/apps/${pkgname}.png"
  done

  # License
  install -Dm644 LICENSE "${pkgdir}/usr/share/licenses/${pkgname}/LICENSE"
}
