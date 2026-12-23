#!/usr/bin/env python3
"""Regenerate the documentation screenshots in docs/screenshots/.

Runs the real backends offscreen against temporary copies of the test fixtures,
so no files outside the temporary directory are touched. Usage:

    .venv/bin/python scripts/make_screenshots.py
"""
from __future__ import annotations

import os
import shutil
import sys
import tempfile
import time
from pathlib import Path

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from transmute.app import build_application  # noqa: E402
from transmute.history import HistoryStore  # noqa: E402
from transmute.main_window import MainWindow  # noqa: E402

FIXTURES = ROOT / "tests" / "fixtures"
OUT_DIR = ROOT / "docs" / "screenshots"


def settle(app, seconds: float = 0.15) -> None:
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        app.processEvents()
        time.sleep(0.01)


def wait_for(app, predicate, timeout: float = 60.0) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        app.processEvents()
        if predicate():
            app.processEvents()
            return True
        time.sleep(0.01)
    app.processEvents()
    return bool(predicate())


def clear_toasts(app, window: MainWindow) -> None:
    for toast in list(window._toasts):
        toast._dismiss()
    settle(app, 0.15)


def capture(window: MainWindow, name: str) -> None:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    path = OUT_DIR / name
    window.grab().save(str(path))
    print(f"saved {path.relative_to(ROOT)}")


def main() -> int:
    app = build_application(["transmute-screenshots"])
    tmp = Path(tempfile.mkdtemp(prefix="transmute-shots-"))
    try:
        src_a = tmp / "Photo Library"
        src_b = tmp / "Field Notes"
        broken_dir = tmp / "Incoming"
        out_dir = tmp / "Converted"
        for folder in (src_a, src_b, broken_dir, out_dir):
            folder.mkdir(parents=True)
        for name in ("sample.png", "sample.jpg", "sample.wav", "sample.mp4"):
            shutil.copy2(FIXTURES / name, src_a / name)
        for name in ("sample.md", "sample.docx"):
            shutil.copy2(FIXTURES / name, src_b / name)
        shutil.copy2(FIXTURES / "sample.jpg", broken_dir / "Scan 2026-12-23.jpg")
        (broken_dir / "damaged-scan.png").write_bytes(b"this is not a valid png file")
        shutil.copy2(FIXTURES / "sample.wav", broken_dir / "voice-memo.wav")
        shutil.copy2(FIXTURES / "sample.md", broken_dir / "release-notes.md")

        window = MainWindow(history_store=HistoryStore(tmp / "history.db"))
        window.resize(1320, 860)
        window.show()
        settle(app, 0.3)
        capture(window, "01-empty.png")

        # Queue with mixed sources in two source folders (default destination).
        window._add_files(
            [
                str(src_a / "sample.png"),
                str(src_a / "sample.jpg"),
                str(src_a / "sample.wav"),
                str(src_a / "sample.mp4"),
                str(src_b / "sample.md"),
                str(src_b / "sample.docx"),
            ]
        )
        settle(app, 0.25)
        clear_toasts(app, window)
        capture(window, "02-queue.png")

        # Convert into a custom folder and capture real-time progress.
        window._custom_output_dir = out_dir
        window._refresh_counts_and_destination()
        window._refresh_idle_ui()
        settle(app, 0.2)
        window._on_convert_clicked()
        progress_shot = False
        deadline = time.monotonic() + 90
        while window._running and time.monotonic() < deadline:
            app.processEvents()
            mp4_running = any(item.status == "converting" and item.path.suffix == ".mp4" for item in window._items)
            if not progress_shot and mp4_running and window.progress_bar.value() >= 510:
                capture(window, "03-progress.png")
                progress_shot = True
            time.sleep(0.005)
        app.processEvents()
        if not progress_shot:
            print("warning: progress screenshot condition was not reached")
        settle(app, 0.25)
        capture(window, "04-done.png")
        clear_toasts(app, window)

        # Second batch: one corrupt image fails, the rest succeed, then retry it.
        window._clear_queue()
        window._reset_output_dir()
        settle(app, 0.15)
        window._add_files(
            [
                str(broken_dir / "damaged-scan.png"),
                str(broken_dir / "Scan 2026-12-23.jpg"),
                str(broken_dir / "voice-memo.wav"),
                str(broken_dir / "release-notes.md"),
            ]
        )
        settle(app, 0.2)
        window._custom_output_dir = out_dir
        window._refresh_counts_and_destination()
        window._refresh_idle_ui()
        settle(app, 0.15)
        window._on_convert_clicked()
        wait_for(app, lambda: not window._running, 90)
        settle(app, 0.25)
        capture(window, "05-failure.png")
        clear_toasts(app, window)

        # History page with both successful and failed records.
        window._select_tab(1)
        settle(app, 0.3)
        capture(window, "06-history.png")

        window.close()
        settle(app, 0.1)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
