# Transmute — File Conversion Studio

A native Linux file-conversion app for images, audio, video, and documents.
The UI is built with **Rust + GPUI**; conversion logic lives in the pure-Rust
`transmute-core` crate and calls FFmpeg, ImageMagick, Pandoc, Real-ESRGAN (AI upscaling), and
optional PDF engines on the system.

## Supported conversions

| Category | Inputs | Targets |
|---|---|---|
| Images | PNG, JPG/JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, HEIC/SVG input | JPG, PNG, WebP, AVIF, GIF, BMP, TIFF, ICO; HEIC when ImageMagick advertises write support |
| Audio | MP3, WAV, FLAC, OGG, Opus, M4A, AAC, WMA, AIFF | Any other audio format in that list |
| Video | MP4, MKV, MOV, WebM, AVI, FLV, WMV, MPEG, TS, 3GP | MP4, MKV, MOV, WebM, AVI, GIF, or extract audio |
| Documents | Markdown, TXT, DOCX, ODT, HTML, EPUB, RTF, LaTeX | PDF, DOCX, ODT, HTML, Markdown, TXT, EPUB, RTF, LaTeX |

## AI upscaling

The **Upscale** tab (or `transmute --upscale image.png`) enlarges images with
[Real-ESRGAN](https://github.com/xinntao/Real-ESRGAN), the same neural network
family used by GNOME's Upscaler. It rebuilds detail rather than stretching
pixels, and runs on your GPU through Vulkan.

- **Models:** *Photo* (`realesrgan-x4plus`) and *Digital art* (`realesrgan-x4plus-anime`).
- **Scale:** 2×, 3× or 4×. The network works at 4×; 2× and 3× are Lanczos
  downsamples of that result, which is cleaner than a native 2× pass.
- **Output:** PNG, JPG or WebP. **Animated GIFs** are upscaled frame by frame
  and rebuilt as a GIF with the original frame timing.
- Any input format ImageMagick can read works (AVIF, HEIC, TIFF, BMP, …).
- Originals are never touched, and results are never overwritten.

The engine (~45 MB) is installed by `./scripts/install-backends.sh`, or by the
**Download AI engine** button on the Upscale tab. Override with
`TRANSMUTE_UPSCALER` (binary) and `TRANSMUTE_UPSCALER_MODELS` (models folder).
A GPU with a Vulkan driver is required (e.g. `vulkan-radeon`, `vulkan-intel`,
or the NVIDIA driver). Large images are processed in small tiles and retried
with smaller ones if the GPU stalls.

## GIF quality

Video→GIF uses a real two-pass palette pipeline:

1. Generate a full-frame 256-color palette with `palettegen:stats_mode=full`.
2. Apply it with `paletteuse:dither=sierra2_4a:diff_mode=rectangle` to reduce
   repeated-frame size while retaining color quality.

Defaults are source FPS capped at 30 and source width capped at 1280px; sources
are never upscaled. The queue exposes GIF FPS controls (`Source`, `15`, `24`,
`30`) and width controls (`Source/≤1280`, `480`, `960`, `1280`).

## Build and run

Rust stable and Linux Wayland/X11 build dependencies are required:

```bash
rustup default stable
cargo build --workspace
cargo run -p transmute-app -- tests/fixtures/sample.png
```

## Tests

```bash
cargo test --workspace
```

The core suite tests format rules, command construction, backend discovery,
SQLite history, naming, and real FFmpeg/portable-backend conversions.

## Portable backends

`transmute-core` searches, in priority order:

1. `TRANSMUTE_BACKEND_DIR`
2. `~/.local/share/transmute/backends/bin`
3. `vendor/bin`
4. `~/.local/bin`
5. `/usr/local/bin`
6. `/usr/bin`
7. `/bin`
8. `PATH`

Environment overrides remain available:

- `TRANSMUTE_FFMPEG`
- `TRANSMUTE_FFPROBE`
- `TRANSMUTE_MAGICK`
- `TRANSMUTE_PANDOC`
- `TRANSMUTE_PDF_ENGINE`
- `TRANSMUTE_BACKEND_DIR`
- `TRANSMUTE_DATA_DIR`
- `XDG_DATA_HOME`

Install portable FFmpeg/ImageMagick/Pandoc copies with:

```bash
./scripts/install-backends.sh
```

## Desktop AppImage

```bash
./scripts/build-rust-appimage.sh
./scripts/install-desktop.sh
```

The build script creates `Transmute-x86_64.AppImage`. The install script copies
it to `~/.local/bin/transmute` and installs a desktop entry with absolute
executable and icon paths, so launching it does not depend on the desktop
session's `PATH`. Log out/in if the launcher menu does not refresh immediately.

## Project layout

```text
Cargo.toml
crates/transmute-core/       # UI-independent conversion backend
crates/transmute-app/        # GPUI desktop UI
assets/                      # bundled fonts and app icon
scripts/install-backends.sh
scripts/build-rust-appimage.sh
packaging/transmute.desktop
tests/fixtures/              # reusable conversion fixtures
```

## Data

- History: `${TRANSMUTE_DATA_DIR:-${XDG_DATA_HOME:-~/.local/share}/transmute}/history.db`
- SQLite uses the same `history` table and status values as the legacy app.
- Cancelled jobs are not written to history.
- Existing output files are never overwritten; a suffix such as ` (1)` is used.
