"""Unit tests for the SQLite history store."""
from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from transmute.history import FAILED, SUCCESS, HistoryStore


class HistoryStoreTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)
        self.db = self.tmp / "nested" / "history.db"
        self.store = HistoryStore(self.db)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def record(
        self,
        name: str = "photo.png",
        target: str = "webp",
        status: str = SUCCESS,
        **overrides,
    ) -> int:
        output = self.tmp / f"{Path(name).stem}.{target}" if status == SUCCESS else ""
        params = dict(
            source_path=self.tmp / name,
            source_format=Path(name).suffix.lstrip(".") or "png",
            target_format=target,
            output_path=output,
            status=status,
            error="",
            duration_ms=120,
            output_size=2048 if status == SUCCESS else 0,
        )
        params.update(overrides)
        return self.store.record(**params)

    def test_database_and_parent_folder_are_created(self) -> None:
        self.assertTrue(self.db.exists())

    def test_empty_store(self) -> None:
        self.assertEqual(self.store.counts(), {"success": 0, "failed": 0, "total": 0})
        self.assertEqual(self.store.list_entries(), [])
        self.assertEqual(self.store.count(), 0)

    def test_record_success_and_read_back(self) -> None:
        entry_id = self.record()
        self.assertGreater(entry_id, 0)
        entries = self.store.list_entries()
        self.assertEqual(len(entries), 1)
        entry = entries[0]
        self.assertEqual(entry.id, entry_id)
        self.assertEqual(entry.source_name, "photo.png")
        self.assertEqual(entry.source_format, "png")
        self.assertEqual(entry.target_format, "webp")
        self.assertEqual(entry.status, SUCCESS)
        self.assertEqual(entry.output_name, "photo.webp")
        self.assertEqual(entry.output_folder, self.tmp)
        self.assertEqual(entry.output_size, 2048)
        self.assertEqual(entry.duration_ms, 120)
        self.assertIsNotNone(entry.created_dt)
        self.assertRegex(entry.timestamp_label, r"\d{2} [A-Z][a-z]{2} \d{4} · \d{2}:\d{2}:\d{2}")

    def test_record_failure(self) -> None:
        self.record(name="broken.png", status=FAILED, error="no decode delegate")
        entry = self.store.list_entries(status=FAILED)[0]
        self.assertEqual(entry.status, FAILED)
        self.assertEqual(entry.error, "no decode delegate")
        self.assertEqual(entry.output_path, "")
        self.assertEqual(entry.output_name, "")
        # Failed entries still point at the source folder when there is no output.
        self.assertEqual(entry.output_folder, self.tmp)

    def test_invalid_status_is_rejected(self) -> None:
        with self.assertRaises(ValueError):
            self.record(status="cancelled")

    def test_newest_entries_come_first_and_limit_applies(self) -> None:
        for i in range(5):
            self.record(name=f"file{i}.png")
        entries = self.store.list_entries()
        self.assertEqual([e.source_name for e in entries], [f"file{i}.png" for i in reversed(range(5))])
        self.assertEqual(len(self.store.list_entries(limit=2)), 2)
        self.assertEqual([e.source_name for e in self.store.list_entries(limit=2)], ["file4.png", "file3.png"])

    def test_counts_by_status(self) -> None:
        self.record(status=SUCCESS)
        self.record(name="two.png", status=SUCCESS)
        self.record(name="bad.png", status=FAILED, error="boom")
        self.assertEqual(self.store.counts(), {"success": 2, "failed": 1, "total": 3})
        self.assertEqual(self.store.count(), 3)
        self.assertEqual(len(self.store.list_entries(status=SUCCESS)), 2)
        self.assertEqual(len(self.store.list_entries(status=FAILED)), 1)

    def test_clear_removes_everything(self) -> None:
        self.record()
        self.record(name="bad.png", status=FAILED, error="boom")
        self.store.clear()
        self.assertEqual(self.store.counts(), {"success": 0, "failed": 0, "total": 0})
        self.assertEqual(self.store.list_entries(), [])

    def test_persistence_across_store_instances(self) -> None:
        self.record(name="keep.png", target="jpg")
        reopened = HistoryStore(self.db)
        entries = reopened.list_entries()
        self.assertEqual(len(entries), 1)
        self.assertEqual(entries[0].output_name, "keep.jpg")
        self.assertEqual(reopened.counts()["total"], 1)

    def test_explicit_timestamp_is_preserved(self) -> None:
        self.record(created_at="2024-03-05T09:07:03+00:00")
        entry = self.store.list_entries()[0]
        self.assertEqual(entry.created_at, "2024-03-05T09:07:03+00:00")
        self.assertEqual(entry.created_dt.strftime("%H:%M:%S"), "09:07:03")


if __name__ == "__main__":
    unittest.main()
