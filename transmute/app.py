"""Application bootstrap: fonts, palette, theme and the main event loop."""
from __future__ import annotations

import signal
import sys
from pathlib import Path

from PyQt6.QtCore import Qt, QTimer
from PyQt6.QtGui import QColor, QFont, QFontDatabase, QPalette
from PyQt6.QtWidgets import QApplication

from . import __version__, icons, theme

FONT_DIR = Path(__file__).resolve().parent / "assets" / "fonts"


def load_fonts(app: QApplication) -> None:
    """Register the bundled OFL fonts so typography is identical everywhere."""
    loaded: set[str] = set()
    for filename in ("Inter.ttf", "PlusJakartaSans.ttf", "JetBrainsMono.ttf"):
        path = FONT_DIR / filename
        if not path.exists():
            continue
        font_id = QFontDatabase.addApplicationFont(str(path))
        if font_id >= 0:
            loaded.update(QFontDatabase.applicationFontFamilies(font_id))
    base = QFont("Inter" if "Inter" in loaded else app.font().family())
    base.setPointSizeF(10.0)
    app.setFont(base)


def apply_palette(app: QApplication) -> None:
    """A dark palette keeps native dialogs and fallback widgets consistent."""
    palette = QPalette()
    colors = {
        QPalette.ColorRole.Window: theme.BG,
        QPalette.ColorRole.WindowText: theme.TEXT,
        QPalette.ColorRole.Base: theme.INSET,
        QPalette.ColorRole.AlternateBase: theme.CARD,
        QPalette.ColorRole.Text: theme.TEXT,
        QPalette.ColorRole.Button: "#2E2E32",
        QPalette.ColorRole.ButtonText: theme.TEXT,
        QPalette.ColorRole.BrightText: "#FFFFFF",
        QPalette.ColorRole.ToolTipBase: theme.CARD,
        QPalette.ColorRole.ToolTipText: theme.TEXT,
        QPalette.ColorRole.Highlight: theme.ACCENT,
        QPalette.ColorRole.HighlightedText: theme.ACCENT_INK,
        QPalette.ColorRole.PlaceholderText: theme.FAINT,
        QPalette.ColorRole.Link: theme.ACCENT,
        QPalette.ColorRole.LinkVisited: theme.ACCENT_HOVER,
    }
    for role, color in colors.items():
        palette.setColor(QPalette.ColorGroup.All, role, QColor(color))
    palette.setColor(QPalette.ColorGroup.Disabled, QPalette.ColorRole.Text, QColor(theme.FAINT))
    palette.setColor(QPalette.ColorGroup.Disabled, QPalette.ColorRole.ButtonText, QColor(theme.FAINT))
    palette.setColor(QPalette.ColorGroup.Disabled, QPalette.ColorRole.WindowText, QColor(theme.FAINT))
    app.setPalette(palette)


def build_application(argv: list[str] | None = None) -> QApplication:
    QApplication.setHighDpiScaleFactorRoundingPolicy(Qt.HighDpiScaleFactorRoundingPolicy.PassThrough)
    app = QApplication(argv if argv is not None else sys.argv)
    app.setApplicationName("Transmute")
    app.setApplicationDisplayName("Transmute")
    app.setOrganizationName("Transmute")
    app.setApplicationVersion(__version__)
    app.setDesktopFileName("transmute")
    app.setStyle("Fusion")
    load_fonts(app)
    apply_palette(app)
    app.setStyleSheet(theme.load_stylesheet())
    app.setWindowIcon(icons.app_icon())
    return app


def _launch_files(args: list[str]) -> list[str]:
    """Existing file paths passed on the command line (or by a file manager)."""
    files: list[str] = []
    for arg in args:
        if not arg or arg.startswith("-"):
            continue
        try:
            path = Path(arg).expanduser()
            if path.exists():
                files.append(str(path.resolve()))
        except OSError:
            continue
    return files


def main(argv: list[str] | None = None) -> int:
    args = list(sys.argv if argv is None else argv)
    if "--version" in args:
        print(f"Transmute {__version__}")
        return 0
    if "--help" in args or "-h" in args:
        print(
            "Transmute — file conversion studio\n\n"
            "Usage: transmute [--version] [--help] [FILES…]\n\n"
            "Convert images, audio, video and documents with FFmpeg, ImageMagick and Pandoc.\n"
            "Files given on the command line are added to the queue at startup.\n"
            "Drop files onto the window or press Ctrl+O to get started.\n"
        )
        return 0

    launch_files = _launch_files(args[1:])
    app = build_application(args)

    # Import after QApplication exists so every widget gets the right style.
    from .main_window import MainWindow

    window = MainWindow()
    screen = app.primaryScreen()
    if screen is not None:
        available = screen.availableGeometry()
        frame = window.frameGeometry()
        frame.moveCenter(available.center())
        window.move(frame.topLeft())
    window.show()

    if launch_files:
        QTimer.singleShot(0, lambda: window._add_files(launch_files))

    # Let Ctrl+C in a terminal close the GUI cleanly.
    signal.signal(signal.SIGINT, lambda *_: app.quit())
    keepalive = QTimer()
    keepalive.start(400)
    keepalive.timeout.connect(lambda: None)

    return app.exec()


if __name__ == "__main__":
    raise SystemExit(main())
