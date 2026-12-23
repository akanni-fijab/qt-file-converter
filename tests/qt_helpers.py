"""Shared Qt helpers for the test-suite (forces the offscreen platform)."""
from __future__ import annotations

import os
import time
from pathlib import Path

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

TESTS_DIR = Path(__file__).resolve().parent
FIXTURES = TESTS_DIR / "fixtures"
ROOT = TESTS_DIR.parent


def get_app():
    """Return the single QApplication, building it with Transmute's theme."""
    from PyQt6.QtWidgets import QApplication

    from transmute.app import build_application

    app = QApplication.instance()
    if app is None:
        app = build_application(["transmute-tests"])
    return app


def wait_until(app, predicate, timeout: float = 40.0, interval: float = 0.01) -> bool:
    """Pump the Qt event loop until ``predicate()`` is true or time runs out."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        app.processEvents()
        if predicate():
            app.processEvents()
            return True
        time.sleep(interval)
    app.processEvents()
    return bool(predicate())


def pump(app, seconds: float = 0.05) -> None:
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        app.processEvents()
        time.sleep(0.005)
