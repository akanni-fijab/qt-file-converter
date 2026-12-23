"""SQLite-backed conversion history, persisted across sessions."""
from __future__ import annotations

import os
import sqlite3
from dataclasses import dataclass
from datetime import datetime
from pathlib import Path

SUCCESS = "success"
FAILED = "failed"


def default_data_dir() -> Path:
    env = os.environ.get("TRANSMUTE_DATA_DIR")
    if env:
        return Path(env).expanduser()
    xdg = os.environ.get("XDG_DATA_HOME")
    base = Path(xdg).expanduser() if xdg else Path.home() / ".local" / "share"
    return base / "transmute"


def default_database_path() -> Path:
    return default_data_dir() / "history.db"


@dataclass
class HistoryEntry:
    id: int
    created_at: str
    source_path: str
    source_name: str
    source_format: str
    target_format: str
    output_path: str
    output_name: str
    status: str
    error: str = ""
    duration_ms: int = 0
    output_size: int = 0

    @property
    def created_dt(self) -> datetime | None:
        try:
            return datetime.fromisoformat(self.created_at)
        except (TypeError, ValueError):
            return None

    @property
    def timestamp_label(self) -> str:
        dt = self.created_dt
        if dt is None:
            return self.created_at
        return dt.strftime("%d %b %Y · %H:%M:%S")

    @property
    def output_folder(self) -> Path:
        if self.output_path:
            return Path(self.output_path).parent
        if self.source_path:
            return Path(self.source_path).parent
        return Path.home()


class HistoryStore:
    """Small data-access layer around a local SQLite database."""

    def __init__(self, db_path: str | Path | None = None) -> None:
        self.db_path = Path(db_path).expanduser() if db_path else default_database_path()
        self.db_path.parent.mkdir(parents=True, exist_ok=True)
        self._init_schema()

    # -- connection helpers ------------------------------------------------
    def _connect(self) -> sqlite3.Connection:
        conn = sqlite3.connect(str(self.db_path), timeout=10)
        conn.row_factory = sqlite3.Row
        return conn

    def _init_schema(self) -> None:
        conn = self._connect()
        try:
            conn.execute("PRAGMA journal_mode=WAL")
            conn.execute(
                """
                CREATE TABLE IF NOT EXISTS history (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    created_at TEXT NOT NULL,
                    source_path TEXT NOT NULL,
                    source_name TEXT NOT NULL,
                    source_format TEXT NOT NULL,
                    target_format TEXT NOT NULL,
                    output_path TEXT NOT NULL,
                    output_name TEXT NOT NULL,
                    status TEXT NOT NULL CHECK (status IN ('success', 'failed')),
                    error TEXT NOT NULL DEFAULT '',
                    duration_ms INTEGER NOT NULL DEFAULT 0,
                    output_size INTEGER NOT NULL DEFAULT 0
                )
                """
            )
            conn.execute("CREATE INDEX IF NOT EXISTS idx_history_created ON history (id DESC)")
            conn.commit()
        finally:
            conn.close()

    # -- writes ------------------------------------------------------------
    def record(
        self,
        *,
        source_path: str | Path,
        source_format: str,
        target_format: str,
        output_path: str | Path,
        status: str,
        error: str = "",
        duration_ms: int = 0,
        output_size: int = 0,
        created_at: str | None = None,
    ) -> int:
        if status not in (SUCCESS, FAILED):
            raise ValueError(f"Invalid history status: {status!r}")
        source = Path(source_path)
        output = Path(output_path) if output_path else Path("")
        when = created_at or datetime.now().astimezone().isoformat(timespec="seconds")
        conn = self._connect()
        try:
            cursor = conn.execute(
                """
                INSERT INTO history (
                    created_at, source_path, source_name, source_format, target_format,
                    output_path, output_name, status, error, duration_ms, output_size
                ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                """,
                (
                    when,
                    str(source),
                    source.name,
                    source_format,
                    target_format,
                    str(output) if output_path else "",
                    output.name if output_path else "",
                    status,
                    error or "",
                    int(duration_ms or 0),
                    int(output_size or 0),
                ),
            )
            conn.commit()
            return int(cursor.lastrowid)
        finally:
            conn.close()

    def clear(self) -> None:
        conn = self._connect()
        try:
            conn.execute("DELETE FROM history")
            conn.commit()
        finally:
            conn.close()

    # -- reads -------------------------------------------------------------
    def list_entries(self, limit: int = 500, status: str | None = None) -> list[HistoryEntry]:
        conn = self._connect()
        try:
            if status:
                rows = conn.execute(
                    "SELECT * FROM history WHERE status = ? ORDER BY id DESC LIMIT ?",
                    (status, limit),
                ).fetchall()
            else:
                rows = conn.execute(
                    "SELECT * FROM history ORDER BY id DESC LIMIT ?",
                    (limit,),
                ).fetchall()
        finally:
            conn.close()
        return [
            HistoryEntry(
                id=row["id"],
                created_at=row["created_at"],
                source_path=row["source_path"],
                source_name=row["source_name"],
                source_format=row["source_format"],
                target_format=row["target_format"],
                output_path=row["output_path"],
                output_name=row["output_name"],
                status=row["status"],
                error=row["error"],
                duration_ms=row["duration_ms"],
                output_size=row["output_size"],
            )
            for row in rows
        ]

    def counts(self) -> dict[str, int]:
        conn = self._connect()
        try:
            rows = conn.execute(
                "SELECT status, COUNT(*) AS n FROM history GROUP BY status"
            ).fetchall()
        finally:
            conn.close()
        result = {SUCCESS: 0, FAILED: 0, "total": 0}
        for row in rows:
            result[row["status"]] = int(row["n"])
        result["total"] = result[SUCCESS] + result[FAILED]
        return result

    def count(self) -> int:
        return self.counts()["total"]
