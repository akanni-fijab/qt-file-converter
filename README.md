# Transmute — File Conversion Studio

A polished Linux desktop app for converting **images, audio, video and documents** in one calm, focused workspace. Built with **Python + PyQt6**, powered by **ImageMagick**, **FFmpeg** and **Pandoc** (with Typst for PDF export).

![Transmute queue](docs/screenshots/02-queue.png)

## Highlights

- **Drag & drop anything** — drop files onto the dashed zone (or the window), or browse with `Ctrl+O`. A live queue shows a valid, per-file **target-format dropdown** for each source.
- **Batch conversion with real progress** — convert many files in one go. Video/audio progress comes from FFmpeg's `-progress` stream; other jobs show smooth indeterminate-style progress. Start, cancel and retry from one button (`Ctrl+Return`).
- **Safe by design** — every backend writes to a hidden staging file and the result is moved into place atomically on success. Existing files are **never overwritten** (`photo (1).webp`). Cancelled or failed jobs leave nothing behind.
- **Clear errors** — noisy CLI stderr is condensed into human-readable messages shown inline on the failed row, in an error banner with a **Retry** action, and as a toast notification.
- **Destination control** — by default each file is saved beside its source; pick any output folder with the native folder picker, see the active destination at a glance, and jump to it with **Open output folder**.
- **Persistent history** — every conversion (successes *and* failures) is stored in a local SQLite database with timestamp, file name, conversion, target format, destination and status. Survives restarts. Clear it whenever you like.
- **Cohesive dark UI** — `#121212` canvas, `#252526` cards, teal accent, bundled Inter / Plus Jakarta Sans / JetBrains Mono fonts and hand-tuned flat SVG icons. No icon-theme or desktop dependencies.
- **Engine status pills** — the header shows whether FFmpeg, ImageMagick and Pandoc are available, with version/path tooltips (and details about the PDF engine).

## Screenshots

| Empty workspace | Converting |
| --- | --- |
| ![Empty state](docs/screenshots/01-empty.png) | ![Progress](docs/screenshots/03-progress.png) |
| **All done** | **Failures are actionable** |
| ![Done](docs/screenshots/04-done.png) | ![Failure state](docs/screenshots/05-failure.png) |
| **History** | |
| ![History](docs/screenshots/06-history.png) | |

*(Screenshots are generated from the real app by `scripts/make_screenshots.py`.)*

## Installation

> The app displays as **Transmute**. It is distributed as `qt-file-converter` (Arch package / GitHub repository) and `QtFileConverter-x86_64.AppImage` (Linux AppImage).

### System dependencies

Transmute is a Python + PyQt6 front-end; the actual conversion work is done by three external command-line backends. The app detects them at startup (header pills show what was found) and only offers conversions the installed backends can perform.

| Dependency | Needed for | Arch Linux | Ubuntu/Debian |
| --- | --- | --- | --- |
| **FFmpeg** (+ ffprobe) | Audio & video conversion | `ffmpeg` | `ffmpeg` |
| **ImageMagick** (`magick`) | Image conversion | `imagemagick` | `imagemagick` |
| **Pandoc** | Document conversion (Markdown, DOCX, HTML, EPUB, …) | `pandoc` | `pandoc` |
| **Typst** (optional, recommended) | PDF export from documents; otherwise XeLaTeX/LuaLaTeX/pdfLaTeX/wkhtmltopdf/etc. are used when present | `typst` | see [Typst releases](https://github.com/typst/typst/releases), or run `./scripts/install-backends.sh` |
| **Python ≥ 3.10 + PyQt6** | Running from source / Arch package (bundled in the AppImage) | `python`, `python-pyqt6` | `python3`, `python3-venv` (PyQt6 is installed into the venv by `scripts/setup.sh`) |

### AppImage (any Linux distro)

The AppImage bundles Python, PyQt6, the app fonts and icons — no Python setup is required. FFmpeg, ImageMagick and Pandoc are still taken from your system (or from `~/.local/share/transmute/backends/`, see `scripts/install-backends.sh`), so install them first if your distro doesn't have them.

```bash
chmod +x QtFileConverter-x86_64.AppImage
./QtFileConverter-x86_64.AppImage

# Start straight from a file (e.g. from a file manager or terminal):
./QtFileConverter-x86_64.AppImage ~/Pictures/photo.png ~/notes.md
```

Rebuild the AppImage locally with PyInstaller + appimagetool (downloads `appimagetool` on first run):

```bash
./scripts/build-appimage.sh   # writes ./QtFileConverter-x86_64.AppImage
```

### Arch Linux (`makepkg -si`)

```bash
git clone https://github.com/akanni-fijab/qt-file-converter.git
cd qt-file-converter
makepkg -si        # builds and installs, pulling in python, python-pyqt6, ffmpeg, imagemagick, pandoc
qt-file-converter  # or launch "Transmute" from your application menu
```

The package installs the app to `/usr/share/qt-file-converter/`, a launcher at `/usr/bin/qt-file-converter`, the desktop entry at `/usr/share/applications/qt-file-converter.desktop`, and icons under `/usr/share/icons/hicolor/`. Typst is an optdepend for PDF export.

### Ubuntu / Debian (from source)

```bash
sudo apt update
sudo apt install -y python3 python3-venv ffmpeg imagemagick pandoc

git clone https://github.com/akanni-fijab/qt-file-converter.git
cd qt-file-converter
./scripts/setup.sh   # creates .venv (PyQt6), installs portable ImageMagick/Pandoc/Typst if missing, installs the desktop launcher
./run.sh
```

Manual equivalent (without the helper scripts):

```bash
python3 -m venv .venv
.venv/bin/python -m pip install -r requirements.txt   # or: uv pip install --python .venv/bin/python -r requirements.txt
./run.sh photo.png notes.md                           # optional: files to queue at startup
```

## Quick start

Requirements: Linux (x86_64 or arm64), Python ≥ 3.10, and **FFmpeg + ffprobe** available on the system (e.g. `sudo pacman -S ffmpeg`, `sudo apt install ffmpeg`, `sudo dnf install ffmpeg`).

```bash
cd /home/pink/Projects/transmute
./scripts/setup.sh
./run.sh
```

`setup.sh` is idempotent and does three things:

1. Creates `.venv` and installs **PyQt6** from `requirements.txt` (uses `uv` if present, otherwise `python3 -m venv` + `pip`).
2. Runs `scripts/install-backends.sh`, which downloads **portable, sudo-free** copies of ImageMagick 7.1.2-38, Pandoc 3.15 and Typst 0.15.1 into `~/.local/share/transmute/backends/` (archives are cached in `~/.cache/transmute/downloads/`). Already-installed backends are reused via a local download cache, so re-running is cheap.
3. Runs `scripts/install-desktop.sh`, installing a **desktop launcher** (`~/.local/share/applications/transmute.desktop`) and icons into `~/.local/share/icons/hicolor/`. Transmute then appears in your application menu and in "Open With" dialogs. You can also launch it with `gtk-launch transmute`.

On this machine setup has already been run and the launcher is installed.

### Running

```bash
./run.sh                      # launch the app
./run.sh photo.png notes.md   # launch with files already queued
./run.sh --help               # CLI help
./run.sh --version
```

Other ways:

- **Application menu → Transmute** (installed desktop entry).
- `GTK`/file managers: "Open With… → Transmute" for supported files (`%F` passes them on the command line).
- Optional: `uv pip install --python .venv/bin/python -e .` to get a `transmute` command inside the virtualenv.

### Manual setup (without the scripts)

```bash
python3 -m venv .venv
.venv/bin/pip install -r requirements.txt
./scripts/install-backends.sh        # or install magick/pandoc/typst/ffmpeg yourself
./run.sh
```

Transmute searches `~/.local/share/transmute/backends/bin`, `vendor/bin`, `~/.local/bin`, `/usr/local/bin`, `/usr/bin` and `PATH`, so system packages work too. If ImageMagick, Pandoc or Typst are already installed system-wide the local copies are simply preferred.

## Supported conversions

The target dropdown only offers formats that are valid for the selected file **and** writable by the installed backends (ImageMagick's coders are probed at startup).

| Category | Inputs | Targets |
| --- | --- | --- |
| **Images** (ImageMagick) | PNG, JPG/JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, HEIC, SVG | JPG, PNG, WebP, AVIF, GIF, BMP, TIFF, ICO (+ HEIC if the ImageMagick build can write it) |
| **Audio** (FFmpeg) | MP3, WAV, FLAC, OGG, Opus, M4A, AAC, WMA, AIFF | any other audio format in that list |
| **Video** (FFmpeg) | MP4, MKV, MOV, WebM, AVI, FLV, WMV, MPEG, TS/Transport Stream, 3GP | MP4, MKV, MOV, WebM, AVI, animated GIF, or extract the audio track to any audio format |
| **Documents** (Pandoc) | Markdown, TXT, DOCX, ODT, HTML, EPUB, RTF, LaTeX | PDF, DOCX, ODT, self-contained HTML, Markdown, TXT, EPUB, RTF, LaTeX (`PDF` is output-only) |

Default target picks: PNG → WebP, JPG → PNG, SVG → PNG, WAV → MP3, MP3 → WAV, MP4 → WebM, WebM → MP4, Markdown/DOCX/HTML → PDF.

Notes:

- **PDF export** uses Typst by default when present; otherwise XeLaTeX, LuaLaTeX, pdfLaTeX, Tectonic, wkhtmltopdf, WeasyPrint, Prince or ConTeXt (first one found). PDF is hidden from document targets when no PDF engine is available.
- **Video → GIF** uses a two-pass palette filter (`palettegen`/`paletteuse`) capped at 15 fps / 960 px for good-looking, reasonably sized results.
- **Images → JPG** flattens transparency onto white. Multi-frame GIF/TIFF/ICO inputs convert their first frame unless the target is GIF.
- **Documents → HTML** embeds resources into a single self-contained file (`--embed-resources`).
- **Use "Set all to…"** in the queue header to apply one target format to every compatible file at once; incompatible rows are left untouched.

## Using the app

- **Add files**: drag & drop onto the drop zone (or anywhere on the window when the drop zone is compact), click **Browse files / Add files**, or press `Ctrl+O`. Folders, unsupported files, PDFs as input, duplicates and files whose backend is missing are rejected with a clear toast explaining why.
- **Queue**: each row shows a category icon, file name, type/size, valid targets and a status chip (`READY`, `NN%`, `DONE`, `FAILED`). Remove a row with `×`; open the output folder of a finished row with the folder icon. Finished rows lock their dropdown until you change their target or the destination.
- **Destination**: defaults to each source file's own folder (when files come from several folders, each is listed). **Choose folder** opens the native directory picker starting from the first source file's folder (or the current custom folder). The reset button returns to the per-source default. Changing the destination or a target resets finished rows so they can be converted again.
- **Convert**: the button reads `Convert N files` (or `Retry N failed files`), becomes **Cancel conversion** while running, and `All converted` when there is nothing left. While a batch runs, queue editing and destination changes are locked; the History tab stays available. Cancelling leaves finished files and history intact, resets the interrupted row to `READY`, and starts no further jobs.
- **Open output folder**: appears under the Convert button as soon as at least one file has finished.
- **History**: stat cards for all/completed/failed records, and a table with status, file name + size, source → target format, date/time, destination, and an **Open** button for the output folder. `Clear history` asks for confirmation and never touches converted files.
- **Data locations**:
  - History: `~/.local/share/transmute/history.db` (SQLite, WAL; honours `XDG_DATA_HOME` and `TRANSMUTE_DATA_DIR`).
  - Backends: `~/.local/share/transmute/backends/` (override with `TRANSMUTE_BACKEND_DIR`).
  - Download cache: `~/.cache/transmute/downloads/`.

### Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+O` | Choose files to add |
| `Ctrl+Return` | Start conversion (when idle) |
| `Ctrl+C` (in the launching terminal) | Quit cleanly |

### Environment variables

| Variable | Purpose |
| --- | --- |
| `TRANSMUTE_DATA_DIR` | Directory for `history.db` (default `~/.local/share/transmute`) |
| `TRANSMUTE_BACKEND_DIR` | Extra directory searched first for backend binaries |
| `TRANSMUTE_FFMPEG`, `TRANSMUTE_FFPROBE`, `TRANSMUTE_MAGICK`, `TRANSMUTE_PANDOC` | Override a specific binary (path to executable or directory) |
| `TRANSMUTE_PDF_ENGINE` | Force a specific Pandoc PDF engine binary |

## How it works

```
main.py / transmute.app
        │
        ▼
MainWindow (PyQt6) ── Qt widgets, queue state machine, toasts, persistence view
        │
        ├── BackendSet (transmute/backends.py) ── detection, capability probing, argv builders
        │        ├── ImageMagick : images
        │        ├── FFmpeg      : audio + video (progress via -progress pipe:1)
        │        └── Pandoc      : documents (+ Typst or other PDF engine for PDF)
        │
        ├── ConversionRunner (transmute/converter.py) ── sequential QProcess jobs, temp files, cancel
        └── HistoryStore (transmute/history.py) ── SQLite history
```

- Commands are built as argument lists (`argv`) and passed to `QProcess` without a shell, so file names with spaces or shell characters are safe (verified with names like `Scan 2026-12-23.jpg`).
- For FFmpeg jobs the duration is probed with `ffprobe` and `out_time_us` lines drive progress. If duration is unknown (or for ImageMagick/Pandoc), a timer eases progress toward ~92 % and snaps to 100 % when the process succeeds.
- On success, stderr noise (progress lines, ANSI codes, generic "Conversion failed!") is filtered out; on failure `clean_error()` picks the meaningful cause and trims it for display.
- A cancel watchdog guarantees the UI never gets stuck even if a killed process fails to report back.
- History writes are best-effort: a storage error shows a toast but never breaks a conversion.

## Testing

The test-suite uses only the standard library (`unittest`) and runs offscreen:

```bash
QT_QPA_PLATFORM=offscreen .venv/bin/python -m unittest discover -s tests -t . -v
```

What is covered (81 tests, ~10 s):

- `tests/test_formats.py` — extension lookup, input/output-only rules, target lists, default targets, Pandoc reader/writer mappings.
- `tests/test_history.py` — SQLite recording, ordering, limits, counts, clearing, persistence across store instances, timestamps.
- `tests/test_backends.py` — capability-filtered targets, missing-backend reporting, non-clobbering output naming, temp paths, argv construction for every backend, PDF-engine handling, error cleanup.
- `tests/test_converter.py` — real batches through `ConversionRunner`, progress signals, temp-file cleanup, corrupt-input failure, missing source, failed-to-start backend, mid-batch cancellation with a fake slow backend, restart guards.
- `tests/test_gui.py` — full offscreen `MainWindow` workflows: validation toasts, per-row and batch target changes, custom/ default/multi-folder destinations, real conversions with collision handling, history persistence and Open buttons, failure → banner → retry, cancel/reset, history clearing confirmation, drag & drop events, and the quick "Open output folder" button.
- `tests/test_integration.py` — runs **every fixture × every available target (84 real conversions)** and validates exit codes plus file signatures (PNG/JPEG/WebP/AVIF/PDF/OOXML/EPUB/MP3/WAV/FLAC/Ogg/WebM/Matroska/ASF/AIFF…).

Additional verification performed:

- Launched and converted PNG → WebP, WAV → MP3 and MD → PDF on the real `xcb` platform under Xvfb, and separately on the `wayland` platform.
- `./scripts/setup.sh` and `./scripts/install-backends.sh` were run end-to-end (including a second idempotent run).
- `./run.sh --version`, `./run.sh --help`, and launching with file arguments were smoke-tested.

Test fixtures live in `tests/fixtures/` (a small generated image, SVG, WAV, MP3, 2-second MP4, Markdown, DOCX, HTML and TXT).

### Regenerating screenshots

```bash
.venv/bin/python scripts/make_screenshots.py     # writes docs/screenshots/*.png (offscreen, temp files only)
```

## Project structure

```
transmute/
├── main.py                     # entry point (python main.py)
├── run.sh                      # launcher used by the desktop file
├── requirements.txt            # PyQt6
├── pyproject.toml              # package metadata + console script
├── transmute/
│   ├── app.py                  # QApplication bootstrap: fonts, palette, QSS, icon, CLI args
│   ├── main_window.py          # MainWindow: header, tabs, queue, destination, convert, toasts
│   ├── widgets.py              # DropZone, FileRow, FormatComboBox, Toast, HistoryPage, helpers
│   ├── converter.py            # ConversionRunner (QProcess, progress, cancellation, temp cleanup)
│   ├── backends.py             # backend detection/probing and command builders
│   ├── formats.py              # format registry and target rules (Qt-free)
│   ├── history.py              # SQLite history store
│   ├── theme.py                # design tokens + application-wide QSS
│   ├── icons.py                # inline SVG icon set → QPixmap/QIcon
│   └── assets/                 # bundled fonts (OFL) + app icon
├── scripts/
│   ├── setup.sh                # venv + dependencies + backends + desktop launcher
│   ├── install-backends.sh     # portable ImageMagick, Pandoc, Typst (no sudo)
│   ├── install-desktop.sh      # .desktop entry + hicolor icons
│   ├── build-appimage.sh       # build QtFileConverter-x86_64.AppImage (PyInstaller + appimagetool)
│   └── make_screenshots.py     # regenerates docs/screenshots
├── PKGBUILD                    # Arch Linux package (qt-file-converter v1.0.0)
├── packaging/                  # .desktop templates + pre-rendered PNG icons
├── tests/                      # unit, converter, GUI and integration tests (+ fixtures)
└── docs/screenshots/           # screenshots used in this README
```

## Troubleshooting

- **Engine pills are amber / files rejected as "not installed"** — run `./scripts/install-backends.sh`; FFmpeg still needs to come from your system package manager. Hover a pill to see the exact version/path or install hint.
- **PDF is missing from document targets** — no Pandoc PDF engine was found. `install-backends.sh` installs Typst, or set `TRANSMUTE_PDF_ENGINE`.
- **Backend download fails** — check network access to GitHub, or install `imagemagick`, `pandoc`, `typst` with your package manager; Transmute finds them on `PATH`/`/usr/bin`.
- **The window doesn't open in a terminal with no display** — Qt needs a display server (X11 or Wayland). Use `QT_QPA_PLATFORM=offscreen` only for tests/screenshots.
- **HEIC files** — the bundled ImageMagick build reads HEIC but cannot write it, so HEIC appears as an input only. Other ImageMagick builds with `HEIC` write support automatically expose HEIC as a target.
- **Reset the app** — delete `~/.local/share/transmute/history.db` to clear history, or remove `~/.local/share/transmute/backends` and re-run `./scripts/install-backends.sh`.

## Licenses

Transmute's own code is licensed under the GNU General Public License v3.0 only (`GPL-3.0-only`, see `LICENSE`). Bundled fonts are under the SIL Open Font License 1.1 (`transmute/assets/fonts/OFL-*.txt`). ImageMagick, FFmpeg, Pandoc and Typst remain under their respective licenses; `scripts/install-backends.sh` installs unmodified copies from their official releases.
