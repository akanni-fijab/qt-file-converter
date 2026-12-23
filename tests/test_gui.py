"""GUI-level tests: drive MainWindow offscreen through real user workflows."""
from __future__ import annotations

import shutil
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from PyQt6.QtCore import QMimeData, QPointF, Qt, QUrl
from PyQt6.QtGui import QDragEnterEvent, QDropEvent
from PyQt6.QtWidgets import QFrame, QLabel, QMessageBox, QPushButton

from transmute import backends as bk
from transmute.history import FAILED, SUCCESS, HistoryStore
from transmute.main_window import MainWindow
from tests.qt_helpers import FIXTURES, get_app, pump, wait_until


class GuiTestCase(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.app = get_app()
        cls.backends = bk.detect_backends()
        missing = [
            name
            for name, tool in (
                ("FFmpeg", cls.backends.ffmpeg),
                ("ImageMagick", cls.backends.magick),
                ("Pandoc", cls.backends.pandoc),
                ("PDF engine", cls.backends.pdf_engine),
            )
            if not tool.available
        ]
        if missing:
            raise unittest.SkipTest("missing backends: " + ", ".join(missing))

    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)
        self.src = self.tmp / "source"
        self.src2 = self.tmp / "other"
        self.out = self.tmp / "output"
        self.src.mkdir()
        self.src2.mkdir()
        self.out.mkdir()
        for name in ("sample.png", "sample.jpg", "sample.wav", "sample.mp3", "sample.md", "sample.docx"):
            shutil.copy2(FIXTURES / name, self.src / name)
        self.db_path = self.tmp / "history.db"
        self.store = HistoryStore(self.db_path)
        self.window = self.make_window(self.backends)

    def make_window(self, backends: bk.BackendSet) -> MainWindow:
        window = MainWindow(backends=backends, history_store=self.store)
        window.resize(1320, 860)
        window.show()
        pump(self.app, 0.05)
        return window

    def tearDown(self) -> None:
        window = getattr(self, "window", None)
        if window is not None:
            window._runner.cancel()
            window.close()
            window.deleteLater()
            pump(self.app, 0.03)
        self._tmp.cleanup()

    # -- helpers -----------------------------------------------------------
    def add(self, *names: str) -> None:
        self.window._add_files([str(self.src / name) for name in names])
        pump(self.app, 0.02)

    def set_custom_output(self, folder: Path) -> None:
        self.window._custom_output_dir = folder
        self.window._refresh_counts_and_destination()
        self.window._refresh_idle_ui()
        pump(self.app, 0.02)

    def run_conversion(self, timeout: float = 90.0) -> None:
        self.window._on_convert_clicked()
        self.assertTrue(wait_until(self.app, lambda: not self.window._running, timeout), "conversion timed out")
        pump(self.app, 0.05)

    def toast(self, index: int = -1):
        return self.window._toasts[index]

    def toast_text(self, toast, label_name: str) -> str:
        label = toast.findChild(QLabel, label_name)
        return label.text() if label is not None else ""

    # -- tests -------------------------------------------------------------
    def test_initial_state_is_clean(self) -> None:
        w = self.window
        self.assertEqual(w._items, [])
        self.assertFalse(w.queue_card.isVisible())
        self.assertFalse(w.drop_zone._compact)
        self.assertFalse(w.convert_button.isEnabled())
        self.assertEqual(w.convert_button.text(), "Add files to convert")
        self.assertEqual(w.percent_label.text(), "0%")
        self.assertEqual(w.progress_bar.value(), 0)
        self.assertEqual(w.summary_title.text(), "Ready when you are")
        self.assertEqual(w.summary_meta.text(), "Add files to get started")
        self.assertEqual(w.progress_status.full_text(), "Waiting for files")
        self.assertEqual(w.dest_path_label.text(), "Source folder (default)")
        self.assertTrue(w.dest_path_label.property("placeholder"))
        self.assertEqual(w.dest_badge.text(), "SOURCE")
        self.assertFalse(w.reset_folder_button.isEnabled())
        self.assertFalse(w.error_banner.isVisible())
        self.assertFalse(w.open_output_button.isVisible())
        self.assertEqual(w.history_nav.text(), "History")
        self.assertEqual(w.history_page.stack.currentIndex(), 1)  # empty state
        self.assertEqual(len(w.findChildren(QFrame, "enginePill")), 3)
        self.assertEqual(w.progress_bar.property("state"), "idle")

    def test_add_files_validation_defaults_and_feedback(self) -> None:
        w = self.window
        (self.src / "folder").mkdir()
        (self.src / "unsupported.xyz").write_text("nope")
        (self.src / "fake.pdf").write_bytes(b"%PDF-1.4\n")
        w._add_files(
            [
                str(self.src / "sample.png"),
                str(self.src / "sample.wav"),
                str(self.src / "sample.md"),
                str(self.src / "missing.png"),
                str(self.src / "folder"),
                str(self.src / "unsupported.xyz"),
                str(self.src / "fake.pdf"),
                str(self.src / "sample.png"),  # duplicate
            ]
        )
        pump(self.app, 0.03)

        self.assertEqual([i.path.name for i in w._items], ["sample.png", "sample.wav", "sample.md"])
        self.assertEqual([i.target for i in w._items], ["webp", "mp3", "pdf"])
        self.assertEqual(w.queue_count_chip.text(), "3 FILES")
        self.assertTrue(w.queue_card.isVisible())
        self.assertTrue(w.drop_zone._compact)
        self.assertEqual(w.drop_zone.height(), 92)
        self.assertTrue(w.convert_button.isEnabled())
        self.assertEqual(w.convert_button.text(), "Convert 3 files")
        self.assertEqual(w.summary_title.text(), "Ready to convert")
        self.assertTrue(w.summary_meta.text().startswith("3 files"))
        self.assertEqual(w.dest_path_label.text(), str(self.src))
        self.assertFalse(w.dest_path_label.property("placeholder"))
        self.assertFalse(w.reset_folder_button.isEnabled())
        self.assertTrue(w.batch_button.isEnabled())
        self.assertTrue(w.clear_button.isEnabled())
        self.assertEqual(w.rows_layout.count(), 3)

        toast = self.toast()
        self.assertEqual(toast.property("kind"), "error")
        self.assertEqual(self.toast_text(toast, "toastTitle"), "Couldn't add 4 files")
        details = self.toast_text(toast, "toastMessage")
        self.assertIn("missing.png", details)
        self.assertIn("folders aren't supported", details)
        self.assertIn("isn't a supported input format", details)
        self.assertIn("and 1 more", details)

        # PDF rejection gets its own explicit explanation.
        w._add_files([str(self.src / "fake.pdf")])
        pump(self.app, 0.03)
        last = self.toast()
        self.assertEqual(last.property("kind"), "error")
        self.assertIn("PDF is output-only", self.toast_text(last, "toastMessage"))
        self.assertEqual(len(w._items), 3)

        # Duplicates alone produce a friendly info toast, not an error.
        w._add_files([str(self.src / "sample.png")])
        pump(self.app, 0.03)
        dup = self.toast()
        self.assertEqual(dup.property("kind"), "info")
        self.assertEqual(self.toast_text(dup, "toastTitle"), "Already in queue")
        self.assertEqual(len(w._items), 3)

    def test_target_selection_and_batch_apply(self) -> None:
        w = self.window
        self.add("sample.png", "sample.jpg", "sample.wav", "sample.md")
        png, jpg, wav, doc = w._items

        png.row.combo.setCurrentIndex(png.row.combo.findData("avif"))
        doc.row.combo.setCurrentIndex(doc.row.combo.findData("txt"))
        pump(self.app, 0.02)
        self.assertEqual(png.target, "avif")
        self.assertEqual(doc.target, "txt")

        w._apply_batch_target("pdf")
        pump(self.app, 0.02)
        self.assertEqual(doc.target, "pdf")
        self.assertEqual(doc.row.current_target(), "pdf")
        self.assertEqual(png.target, "avif")
        self.assertEqual(wav.target, "mp3")
        self.assertEqual(png.row.current_target(), "avif")
        toast = self.toast()
        self.assertEqual(toast.property("kind"), "success")
        self.assertIn("1 compatible file", self.toast_text(toast, "toastMessage"))
        self.assertIn("3 files left unchanged", self.toast_text(toast, "toastMessage"))

        w._apply_batch_target("png")
        pump(self.app, 0.02)
        self.assertEqual(jpg.target, "png")
        self.assertEqual(png.target, "avif")  # PNG cannot become PNG
        self.assertEqual(self.toast().property("kind"), "info")

        # Unknown target ids are ignored safely.
        before = [i.target for i in w._items]
        w._apply_batch_target("not-a-format")
        self.assertEqual([i.target for i in w._items], before)

        # Removing a row updates counts and destination text.
        w._remove_item(wav.uid)
        pump(self.app, 0.05)
        self.assertEqual(len(w._items), 3)
        self.assertEqual(w.queue_count_chip.text(), "3 FILES")
        self.assertEqual(w.convert_button.text(), "Convert 3 files")

        w._clear_queue()
        pump(self.app, 0.05)
        self.assertEqual(w._items, [])
        self.assertFalse(w.queue_card.isVisible())
        self.assertFalse(w.drop_zone._compact)
        self.assertFalse(w.convert_button.isEnabled())
        self.assertEqual(w.dest_path_label.text(), "Source folder (default)")

    def test_successful_conversion_history_and_destination(self) -> None:
        w = self.window
        self.add("sample.png", "sample.wav")
        self.set_custom_output(self.out)
        self.assertEqual(w.dest_path_label.text(), str(self.out))
        self.assertEqual(w.dest_badge.text(), "CUSTOM")
        self.assertTrue(w.reset_folder_button.isEnabled())

        # An existing output must never be overwritten.
        existing = self.out / "sample.webp"
        existing.write_bytes(b"old-content")
        self.run_conversion()

        png, wav = w._items
        self.assertEqual((png.status, wav.status), ("done", "done"))
        self.assertEqual(existing.read_bytes(), b"old-content")
        self.assertEqual(png.output_path, self.out / "sample (1).webp")
        self.assertEqual(wav.output_path, self.out / "sample.mp3")
        self.assertTrue(png.output_path.exists() and png.output_path.stat().st_size > 0)
        self.assertTrue(wav.output_path.exists() and wav.output_path.stat().st_size > 0)
        self.assertEqual(png.row.property("state"), "done")
        self.assertEqual(png.row.chip.text(), "DONE")
        self.assertFalse(png.row.combo.isEnabled())
        self.assertEqual(list(self.out.glob(".transmute-*")), [])

        self.assertEqual(w.summary_title.text(), "All done")
        self.assertEqual(w.percent_label.text(), "100%")
        self.assertEqual(w.progress_bar.value(), 1000)
        self.assertEqual(w.progress_bar.property("state"), "done")
        self.assertEqual(w.progress_detail.text(), "2 / 2")
        self.assertEqual(w.convert_button.text(), "All converted")
        self.assertFalse(w.convert_button.isEnabled())
        self.assertTrue(w.drop_zone._browse_button.isEnabled())
        self.assertTrue(w.batch_button.isEnabled())
        self.assertTrue(w.clear_button.isEnabled())
        self.assertFalse(w.error_banner.isVisible())
        self.assertTrue(w.open_output_button.isVisible())
        self.assertIn(str(self.out), w.open_output_button.toolTip())

        toast = self.toast()
        self.assertEqual(toast.property("kind"), "success")
        self.assertEqual(self.toast_text(toast, "toastTitle"), "Conversion complete")
        self.assertIn("2 files converted", self.toast_text(toast, "toastMessage"))

        # History: persisted storage + the visible page.
        self.assertEqual(w.store.counts(), {"success": 2, "failed": 0, "total": 2})
        self.assertEqual(w.history_nav.text(), "History  ·  2")
        reopened = HistoryStore(self.db_path)
        entries = reopened.list_entries()
        self.assertEqual([e.target_format for e in entries], ["mp3", "webp"])
        self.assertEqual(entries[0].output_name, "sample.mp3")
        self.assertEqual(entries[1].output_name, "sample (1).webp")
        self.assertEqual(w.history_page.table.rowCount(), 2)
        self.assertEqual(w.history_page.stack.currentIndex(), 0)
        self.assertEqual(w.history_page.stat_total.value_label.text(), "2")
        self.assertEqual(w.history_page.stat_success.value_label.text(), "2")
        self.assertEqual(w.history_page.stat_failed.value_label.text(), "0")

        # Switching tabs and using the history "Open" button.
        w._select_tab(1)
        pump(self.app, 0.03)
        self.assertEqual(w.stack.currentIndex(), 1)
        self.assertTrue(w.history_nav.isChecked())
        self.assertEqual(w.history_nav.text(), "History  ·  2")
        with mock.patch("transmute.main_window.QDesktopServices") as desktop:
            desktop.openUrl.return_value = True
            # Quick "Open output folder" button in the Convert card.
            w.open_output_button.click()
            pump(self.app, 0.02)
            desktop.openUrl.assert_called_once_with(QUrl.fromLocalFile(str(self.out)))
            desktop.openUrl.reset_mock()
            open_button = w.history_page.table.cellWidget(0, 5).findChild(QPushButton)
            self.assertIsNotNone(open_button)
            self.assertTrue(open_button.isEnabled())
            open_button.click()
            pump(self.app, 0.02)
            desktop.openUrl.assert_called_once_with(QUrl.fromLocalFile(str(self.out)))
            # Missing folders are reported instead of launching a file manager.
            w._open_folder(str(self.out / "vanished"))
            pump(self.app, 0.02)
            self.assertEqual(desktop.openUrl.call_count, 1)
            self.assertEqual(self.toast().property("kind"), "error")
            self.assertEqual(self.toast_text(self.toast(), "toastTitle"), "Folder not found")
        w._select_tab(0)
        pump(self.app, 0.03)
        self.assertEqual(w.stack.currentIndex(), 0)

        # Changing destination invalidates finished rows.
        w._reset_output_dir()
        pump(self.app, 0.03)
        self.assertEqual(w._custom_output_dir, None)
        self.assertEqual(self.toast().property("kind"), "error")  # unchanged; no toast on reset
        self.assertEqual([i.status for i in w._items], ["ready", "ready"])
        self.assertEqual(w.dest_badge.text(), "SOURCE")
        self.assertEqual(w.dest_path_label.text(), str(self.src))
        self.assertEqual(w.convert_button.text(), "Convert 2 files")
        self.assertTrue(w.convert_button.isEnabled())
        self.assertEqual(w.progress_bar.value(), 0)
        self.assertEqual(w.percent_label.text(), "0%")
        self.assertEqual(w.summary_title.text(), "Ready to convert")
        self.assertFalse(w.open_output_button.isVisible())

    def test_failure_is_reported_then_retry_succeeds(self) -> None:
        w = self.window
        broken = self.src / "broken.png"
        broken.write_bytes(b"definitely not an image")
        self.add("broken.png", "sample.wav")
        self.set_custom_output(self.out)
        self.run_conversion()

        failed_item, audio_item = w._items
        self.assertEqual(failed_item.status, "failed")
        self.assertEqual(audio_item.status, "done")
        self.assertTrue(failed_item.error)
        self.assertEqual(failed_item.row.property("state"), "failed")
        self.assertEqual(failed_item.row.chip.text(), "FAILED")
        self.assertTrue(failed_item.row.error_label.isVisible())
        self.assertFalse(failed_item.row.error_label.full_text() == "")
        self.assertTrue(failed_item.row.combo.isEnabled())
        self.assertFalse((self.out / "broken.webp").exists())
        self.assertEqual(list(self.out.glob(".transmute-*")), [])

        self.assertEqual(w.summary_title.text(), "1 of 2 converted")
        self.assertEqual(w.progress_bar.property("state"), "error")
        self.assertEqual(w.progress_bar.value(), 1000)
        self.assertEqual(w.percent_label.text(), "100%")
        self.assertTrue(w.error_banner.isVisible())
        self.assertEqual(w.error_title.text(), "1 file couldn't be converted")
        self.assertIn("broken.png", w.error_detail.text())
        self.assertEqual(w.convert_button.text(), "Retry 1 failed file")
        self.assertTrue(w.convert_button.isEnabled())
        self.assertTrue(w.open_output_button.isVisible())  # one file did finish
        self.assertEqual(w.store.counts(), {"success": 1, "failed": 1, "total": 2})
        failed_entries = w.store.list_entries(status=FAILED)
        self.assertEqual(len(failed_entries), 1)
        self.assertEqual(failed_entries[0].source_name, "broken.png")
        self.assertEqual(failed_entries[0].target_format, "webp")
        self.assertTrue(failed_entries[0].error)
        toast = self.toast()
        self.assertEqual(toast.property("kind"), "error")
        self.assertEqual(self.toast_text(toast, "toastTitle"), "Some files couldn't be converted")
        self.assertIn("broken.png", self.toast_text(toast, "toastMessage"))

        # Repair the source file and retry: only the failed row runs again.
        shutil.copy2(FIXTURES / "sample.png", broken)
        self.run_conversion()
        self.assertEqual(failed_item.status, "done")
        self.assertTrue((self.out / "broken.webp").exists())
        self.assertTrue((self.out / "broken.webp").stat().st_size > 0)
        self.assertEqual(audio_item.output_path, self.out / "sample.mp3")
        self.assertEqual(w.summary_title.text(), "All done")
        self.assertEqual(w.percent_label.text(), "100%")
        self.assertFalse(w.error_banner.isVisible())
        self.assertEqual(w.convert_button.text(), "All converted")
        self.assertFalse(w.convert_button.isEnabled())
        self.assertEqual(w.store.counts(), {"success": 2, "failed": 1, "total": 3})
        self.assertEqual(w.store.list_entries()[0].status, SUCCESS)
        self.assertEqual(w.store.list_entries()[0].source_name, "broken.png")

    def test_cancel_conversion_resets_queue_without_history(self) -> None:
        w = self.window
        # Keep the window from the default setUp but swap in a BackendSet whose
        # FFmpeg sleeps forever so cancellation is deterministic.
        script = self.tmp / "slow-ffmpeg"
        script.write_text("#!/usr/bin/env bash\nsleep 30\n")
        script.chmod(0o755)
        fake = bk.BackendSet(
            ffmpeg=bk.BackendInfo("ffmpeg", "FFmpeg", path=script, version="fake", available=True),
            ffprobe=bk.BackendInfo("ffprobe", "ffprobe", error="not found"),
            magick=bk.BackendInfo("imagemagick", "ImageMagick", error="not found"),
            pandoc=bk.BackendInfo("pandoc", "Pandoc", error="not found"),
            pdf_engine=bk.BackendInfo("pdf_engine", "PDF engine", error="none"),
            image_write_formats=None,
        )
        w.backends = fake
        w._runner.backends = fake

        self.add("sample.wav")
        self.set_custom_output(self.out)
        item = w._items[0]
        self.assertEqual(item.target, "mp3")
        w._on_convert_clicked()
        self.assertTrue(wait_until(self.app, lambda: item.status == "converting", 10))
        pump(self.app, 0.25)

        # While running the UI is locked and the button becomes Cancel.
        self.assertTrue(w._running)
        self.assertEqual(w.convert_button.property("variant"), "danger")
        self.assertEqual(w.convert_button.text(), "Cancel conversion")
        self.assertTrue(w.convert_button.isEnabled())
        self.assertFalse(w.drop_zone._browse_button.isEnabled())
        self.assertFalse(w.choose_folder_button.isEnabled())
        self.assertFalse(w.batch_button.isEnabled())
        self.assertFalse(w.clear_button.isEnabled())
        self.assertFalse(item.row.combo.isEnabled())
        self.assertFalse(item.row.action_button.isEnabled())
        self.assertFalse(w.open_output_button.isVisible())
        self.assertEqual(w.summary_title.text(), "Converting…")
        self.assertGreater(w.progress_bar.value(), 0)
        self.assertEqual(item.row.property("state"), "converting")
        self.assertTrue(item.row.chip.text().endswith("%"))

        # Drops/adding are refused while a batch runs.
        w._add_files([str(self.src / "sample.png")])
        pump(self.app, 0.02)
        self.assertEqual(len(w._items), 1)
        self.assertEqual(self.toast().property("kind"), "info")
        self.assertEqual(self.toast_text(self.toast(), "toastTitle"), "Conversion in progress")

        w._on_convert_clicked()  # cancel
        self.assertTrue(wait_until(self.app, lambda: not w._running, 15))
        pump(self.app, 0.05)

        self.assertEqual(item.status, "ready")
        self.assertEqual(item.progress, 0.0)
        self.assertEqual(item.output_path, None)
        self.assertEqual(item.row.property("state"), "ready")
        self.assertEqual(item.row.chip.text(), "READY")
        self.assertTrue(item.row.combo.isEnabled())
        self.assertTrue(item.row.action_button.isEnabled())
        self.assertFalse((self.out / "sample.mp3").exists())
        self.assertEqual(list(self.out.glob(".transmute-*")), [])

        self.assertEqual(w.summary_title.text(), "Conversion cancelled")
        self.assertEqual(w.progress_bar.value(), 0)
        self.assertEqual(w.percent_label.text(), "0%")
        self.assertFalse(w.open_output_button.isVisible())
        self.assertEqual(w.convert_button.text(), "Convert 1 file")
        self.assertEqual(w.convert_button.property("variant"), "primary")
        self.assertTrue(w.convert_button.isEnabled())
        self.assertTrue(w.drop_zone._browse_button.isEnabled())
        self.assertTrue(w.choose_folder_button.isEnabled())
        self.assertTrue(w.batch_button.isEnabled())
        self.assertTrue(w.clear_button.isEnabled())
        self.assertEqual(w.store.counts(), {"success": 0, "failed": 0, "total": 0})
        self.assertEqual(w.history_nav.text(), "History")
        self.assertFalse(w.error_banner.isVisible())
        cancelled_toast = self.toast()
        self.assertEqual(cancelled_toast.property("kind"), "info")
        self.assertEqual(self.toast_text(cancelled_toast, "toastTitle"), "Conversion cancelled")

        # The queue is still usable: a normal backend finishes the job.
        w.backends = self.backends
        w._runner.backends = self.backends
        self.run_conversion()
        self.assertEqual(item.status, "done")
        self.assertTrue((self.out / "sample.mp3").exists())

    def test_destination_defaults_multi_folder_and_picker(self) -> None:
        w = self.window
        shutil.copy2(FIXTURES / "sample.png", self.src2 / "other.png")
        w._add_files([str(self.src / "sample.png"), str(self.src2 / "other.png")])
        pump(self.app, 0.03)

        self.assertEqual(w.dest_badge.text(), "SOURCE")
        self.assertIn("Each source file's folder", w.dest_path_label.text())
        self.assertIn(str(self.src), w.dest_path_label.text())
        self.assertIn(str(self.src2), w.dest_path_label.text())
        self.assertIn("2 source folders", w.dest_helper.text())
        self.assertIn(str(self.src), w.dest_path_label.toolTip())
        self.assertFalse(w.reset_folder_button.isEnabled())

        # Mark a row as done to prove changing destination invalidates it.
        first = w._items[0]
        first.status = "done"
        first.output_path = self.out / "sample.webp"
        first.row.set_state("done", output_path=first.output_path)

        with mock.patch(
            "transmute.main_window.QFileDialog.getExistingDirectory", return_value=str(self.out)
        ) as picker:
            w.choose_folder_button.click()
            pump(self.app, 0.03)
            picker.assert_called_once()
        self.assertEqual(w._custom_output_dir, self.out)
        self.assertEqual(w.dest_path_label.text(), str(self.out))
        self.assertEqual(w.dest_badge.text(), "CUSTOM")
        self.assertEqual(first.status, "ready")
        self.assertTrue(w.reset_folder_button.isEnabled())
        toast = self.toast()
        self.assertEqual(toast.property("kind"), "info")
        self.assertEqual(self.toast_text(toast, "toastTitle"), "Destination updated")

        w.reset_folder_button.click()
        pump(self.app, 0.03)
        self.assertIsNone(w._custom_output_dir)
        self.assertEqual(w.dest_badge.text(), "SOURCE")
        self.assertFalse(w.reset_folder_button.isEnabled())

        # Cancelling the picker leaves the destination untouched.
        with mock.patch("transmute.main_window.QFileDialog.getExistingDirectory", return_value=""):
            w.choose_folder_button.click()
            pump(self.app, 0.02)
        self.assertIsNone(w._custom_output_dir)

    def test_clear_history_requires_confirmation(self) -> None:
        w = self.window
        self.add("sample.png")
        self.set_custom_output(self.out)
        self.run_conversion()
        self.assertEqual(w.store.count(), 1)
        w._select_tab(1)
        pump(self.app, 0.03)
        self.assertEqual(w.history_page.table.rowCount(), 1)
        self.assertTrue(w.history_page.clear_button.isEnabled())

        with mock.patch(
            "transmute.main_window.QMessageBox.question", return_value=QMessageBox.StandardButton.No
        ) as question:
            w.history_page.clear_button.click()
            pump(self.app, 0.03)
            question.assert_called_once()
        self.assertEqual(w.store.count(), 1)
        self.assertEqual(w.history_page.table.rowCount(), 1)

        with mock.patch(
            "transmute.main_window.QMessageBox.question", return_value=QMessageBox.StandardButton.Yes
        ):
            w.history_page.clear_button.click()
            pump(self.app, 0.03)
        self.assertEqual(w.store.count(), 0)
        self.assertEqual(w.store.counts(), {"success": 0, "failed": 0, "total": 0})
        self.assertEqual(w.history_page.table.rowCount(), 0)
        self.assertEqual(w.history_page.stack.currentIndex(), 1)  # empty state
        self.assertFalse(w.history_page.clear_button.isEnabled())
        self.assertEqual(w.history_nav.text(), "History")
        toast = self.toast()
        self.assertEqual(toast.property("kind"), "info")
        self.assertEqual(self.toast_text(toast, "toastTitle"), "History cleared")

        # The empty-state button takes the user back to the converter.
        empty_button = w.history_page.empty_state.findChild(QPushButton)
        self.assertIsNotNone(empty_button)
        empty_button.click()
        pump(self.app, 0.03)
        self.assertEqual(w.stack.currentIndex(), 0)
        self.assertTrue(w.convert_nav.isChecked())

    def test_drop_zone_accepts_local_file_drops(self) -> None:
        w = self.window
        zone = w.drop_zone
        self.assertFalse(zone.property("dragActive"))

        mime = QMimeData()
        mime.setUrls([QUrl.fromLocalFile(str(self.src / "sample.png")), QUrl.fromLocalFile(str(self.src / "sample.wav"))])
        enter = QDragEnterEvent(
            QPointF(20, 20).toPoint(),
            Qt.DropAction.CopyAction,
            mime,
            Qt.MouseButton.LeftButton,
            Qt.KeyboardModifier.NoModifier,
        )
        zone.dragEnterEvent(enter)
        self.assertTrue(enter.isAccepted())
        self.assertTrue(zone.property("dragActive"))

        drop = QDropEvent(
            QPointF(20, 20),
            Qt.DropAction.CopyAction,
            mime,
            Qt.MouseButton.LeftButton,
            Qt.KeyboardModifier.NoModifier,
        )
        zone.dropEvent(drop)
        pump(self.app, 0.03)
        self.assertTrue(drop.isAccepted())
        self.assertFalse(zone.property("dragActive"))
        self.assertEqual([i.path.name for i in w._items], ["sample.png", "sample.wav"])

        # Non-file payloads (plain text) are ignored.
        text_mime = QMimeData()
        text_mime.setText("hello")
        rejected = QDragEnterEvent(
            QPointF(5, 5).toPoint(),
            Qt.DropAction.CopyAction,
            text_mime,
            Qt.MouseButton.LeftButton,
            Qt.KeyboardModifier.NoModifier,
        )
        zone.dragEnterEvent(rejected)
        self.assertFalse(rejected.isAccepted())


if __name__ == "__main__":
    unittest.main()
