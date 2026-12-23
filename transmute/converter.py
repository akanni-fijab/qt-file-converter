"""Asynchronous, sequential conversion runner built on QProcess.

Each backend writes to a hidden temporary file next to the destination and the
file is renamed into place only after the backend reports success. That keeps
partial files out of the user's folders and makes cancellation safe.
"""
from __future__ import annotations

import os
from dataclasses import dataclass
from pathlib import Path

from PyQt6.QtCore import QElapsedTimer, QObject, QProcess, QTimer, pyqtSignal

from . import backends as bk


@dataclass
class ScheduledJob:
    uid: int
    job: bk.ConversionJob


class ConversionRunner(QObject):
    jobStarted = pyqtSignal(int)
    jobProgress = pyqtSignal(int, float)
    # uid, success, output_path, error, duration_ms, cancelled
    jobFinished = pyqtSignal(int, bool, str, str, int, bool)
    # succeeded, failed, cancelled_count, was_cancelled
    batchFinished = pyqtSignal(int, int, int, bool)

    def __init__(self, backends: bk.BackendSet, parent: QObject | None = None) -> None:
        super().__init__(parent)
        self.backends = backends
        self._jobs: list[ScheduledJob] = []
        self._index = -1
        self._process: QProcess | None = None
        self._timer = QTimer(self)
        self._timer.setInterval(90)
        self._timer.timeout.connect(self._on_tick)
        # Safety net: if a killed process never reports finished (rare, e.g.
        # while it is still starting), finalize the batch anyway.
        self._cancel_watchdog = QTimer(self)
        self._cancel_watchdog.setSingleShot(True)
        self._cancel_watchdog.setInterval(2500)
        self._cancel_watchdog.timeout.connect(self._on_cancel_watchdog)
        self._generation = 0
        self._stderr = bytearray()
        self._stdout_buffer = b""
        self._spec: bk.CommandSpec | None = None
        self._current: ScheduledJob | None = None
        self._duration: float | None = None
        self._fraction = 0.0
        self._last_emitted = -1.0
        self._elapsed = QElapsedTimer()
        self._finalized = False
        self._was_cancelled = False
        self._succeeded = 0
        self._failed = 0
        self._active = False

    # -- public API --------------------------------------------------------
    @property
    def is_running(self) -> bool:
        return self._active

    def start(self, jobs: list[ScheduledJob]) -> None:
        if self._active:
            raise RuntimeError("A conversion batch is already running.")
        if not jobs:
            return
        self._jobs = list(jobs)
        self._index = -1
        self._succeeded = 0
        self._failed = 0
        self._was_cancelled = False
        self._active = True
        self._generation += 1
        self._next_job()

    def cancel(self) -> None:
        if not self._active:
            return
        self._was_cancelled = True
        process = self._process
        if process is not None and not self._finalized and process.state() != QProcess.ProcessState.NotRunning:
            # kill() makes QProcess emit finished() with a crash exit status,
            # which funnels through the normal cancellation cleanup path.
            process.kill()
            self._cancel_watchdog.start()
        elif not self._finalized:
            # We were between two jobs (or before start); finish immediately.
            self._finalize_cancel_without_process()

    def _schedule_next(self) -> None:
        """Queue the next job, ignoring the callback if a new batch started."""
        generation = self._generation
        QTimer.singleShot(0, lambda: self._advance(generation))

    def _advance(self, generation: int) -> None:
        if generation != self._generation or not self._active:
            return
        self._next_job()

    # -- batch internals ---------------------------------------------------
    def _next_job(self) -> None:
        if not self._active:
            return
        if self._was_cancelled:
            remaining = len(self._jobs) - (self._index + 1)
            self._finish_batch(cancelled_count=max(0, remaining), was_cancelled=True)
            return
        self._index += 1
        if self._index >= len(self._jobs):
            self._finish_batch(0, False)
            return

        scheduled = self._jobs[self._index]
        self._current = scheduled
        self._stderr = bytearray()
        self._stdout_buffer = b""
        self._fraction = 0.0
        self._last_emitted = -1.0
        self._finalized = False
        self._duration = None
        job = scheduled.job

        self.jobStarted.emit(scheduled.uid)

        if not job.source.exists():
            self._finish_failed_without_process(scheduled.uid, "Source file no longer exists.")
            return
        if not job.source.is_file():
            self._finish_failed_without_process(scheduled.uid, "Source path is not a file.")
            return
        try:
            job.output.parent.mkdir(parents=True, exist_ok=True)
            spec = bk.build_command(job, self.backends)
        except bk.BackendError as exc:
            self._finish_failed_without_process(scheduled.uid, str(exc))
            return
        except OSError as exc:
            self._finish_failed_without_process(scheduled.uid, f"Could not prepare destination: {exc}")
            return

        self._spec = spec
        progress_mode = spec.progress_mode
        if progress_mode == "ffmpeg":
            ffprobe = self.backends.ffprobe.path if self.backends.ffprobe.available else None
            self._duration = bk.ffprobe_duration(ffprobe, job.source)
            if self._duration is None:
                progress_mode = "synthetic"

        self._elapsed.start()
        process = QProcess(self)
        self._process = process
        process.setProgram(spec.argv[0])
        process.setArguments(spec.argv[1:])
        try:
            process.setWorkingDirectory(str(job.source.parent))
        except OSError:
            pass
        process.started.connect(self._on_process_started)
        process.readyReadStandardOutput.connect(self._on_stdout)
        process.readyReadStandardError.connect(self._on_stderr)
        process.finished.connect(self._on_process_finished)
        process.errorOccurred.connect(self._on_process_error)
        self.jobProgress.emit(scheduled.uid, 0.0)
        process.start()

    def _finish_failed_without_process(self, uid: int, error: str) -> None:
        self._failed += 1
        self.jobFinished.emit(uid, False, "", error, 0, False)
        if self._was_cancelled:
            remaining = len(self._jobs) - (self._index + 1)
            self._finish_batch(cancelled_count=max(0, remaining), was_cancelled=True)
        else:
            self._schedule_next()

    def _finish_batch(self, cancelled_count: int = 0, was_cancelled: bool = False) -> None:
        succeeded, failed = self._succeeded, self._failed
        self._timer.stop()
        self._cancel_watchdog.stop()
        self._active = False
        self._jobs = []
        self._current = None
        self._spec = None
        self._process = None
        self.batchFinished.emit(succeeded, failed, cancelled_count, was_cancelled)

    def _finalize_cancel_without_process(self) -> None:
        """Cancellation landed while no finished child process was recorded."""
        remaining = max(0, len(self._jobs) - self._index - 1)
        current_running = self._current is not None and self._finalized is False and self._index >= 0
        # Mark finalized first so any late QProcess signal is ignored.
        self._finalized = True
        process = self._process
        self._process = None
        if process is not None:
            try:
                process.kill()
            except Exception:
                pass
            process.deleteLater()
        self._timer.stop()
        self._cancel_watchdog.stop()
        # If a job had already been announced but had not finished, count it as
        # cancelled too and reset it in the UI.
        if current_running and self._current is not None:
            uid = self._current.uid
            self.jobFinished.emit(uid, False, "", "Cancelled by user", 0, True)
            remaining += 1
        self._finish_batch(cancelled_count=remaining, was_cancelled=True)

    def _on_cancel_watchdog(self) -> None:
        if self._active and not self._finalized:
            # Clean up any staging file the killed backend may have left behind.
            if self._current is not None:
                self._cleanup_temp(self._current.job.temp)
            self._finalize_cancel_without_process()

    # -- QProcess slots ----------------------------------------------------
    def _on_process_started(self) -> None:
        if self._spec is not None and self._duration is None:
            self._timer.start()
        elif self._spec is not None and self._spec.progress_mode == "synthetic":
            self._timer.start()

    def _on_stdout(self) -> None:
        process = self._process
        if process is None or self._finalized:
            return
        self._stdout_buffer += bytes(process.readAllStandardOutput())
        if self._duration is None:
            return
        while b"\n" in self._stdout_buffer:
            line, self._stdout_buffer = self._stdout_buffer.split(b"\n", 1)
            text = line.decode("utf-8", errors="replace").strip()
            if "=" not in text:
                continue
            key, _, value = text.partition("=")
            key = key.strip()
            value = value.strip()
            if key in ("out_time_us", "out_time_ms"):
                try:
                    microseconds = int(value)
                except ValueError:
                    continue
                if microseconds < 0:
                    continue
                seconds = microseconds / 1_000_000.0
                fraction = max(0.0, min(0.985, seconds / self._duration))
                self._emit_progress(fraction)
            elif key == "progress" and value == "end":
                self._emit_progress(0.995)

    def _on_stderr(self) -> None:
        process = self._process
        if process is None or self._finalized:
            return
        self._stderr.extend(bytes(process.readAllStandardError()))

    def _on_tick(self) -> None:
        if self._finalized:
            return
        # Ease toward 92% while a backend gives us no numeric progress.
        self._fraction += (0.92 - self._fraction) * 0.09 + 0.004
        self._emit_progress(min(self._fraction, 0.93))

    def _emit_progress(self, fraction: float) -> None:
        if self._current is None or self._finalized:
            return
        fraction = max(0.0, min(1.0, fraction))
        self._fraction = fraction
        if abs(fraction - self._last_emitted) < 0.002 and fraction < 1.0:
            return
        self._last_emitted = fraction
        self.jobProgress.emit(self._current.uid, fraction)

    def _on_process_error(self, error: QProcess.ProcessError) -> None:
        if error == QProcess.ProcessError.FailedToStart and not self._finalized:
            backend_name = self._spec.backend_name if self._spec else "Converter"
            detail = ""
            if self._process is not None:
                detail = self._process.errorString()
            self._finalized = True
            self._timer.stop()
            self._failed += 1
            uid = self._current.uid if self._current else -1
            if self._process is not None:
                self._process.deleteLater()
                self._process = None
            if uid >= 0:
                self.jobFinished.emit(uid, False, "", f"Could not start {backend_name}: {detail}", 0, False)
            self._schedule_next()

    def _on_process_finished(self, exit_code: int, exit_status: QProcess.ExitStatus) -> None:
        if self._finalized:
            return
        self._finalized = True
        self._timer.stop()
        process = self._process
        if process is not None:
            # Drain anything still buffered in the pipe.
            self._stderr.extend(bytes(process.readAllStandardError()))
            self._stdout_buffer += bytes(process.readAllStandardOutput())
            process.deleteLater()
            self._process = None
        if self._current is None or self._spec is None:
            return

        scheduled = self._current
        job = scheduled.job
        spec = self._spec
        elapsed_ms = int(self._elapsed.elapsed()) if self._elapsed.isValid() else 0
        cancelled = self._was_cancelled

        if cancelled:
            self._cleanup_temp(job.temp)
            self.jobFinished.emit(scheduled.uid, False, "", "Cancelled by user", elapsed_ms, True)
            remaining = len(self._jobs) - (self._index + 1)
            self._finish_batch(cancelled_count=remaining + 1, was_cancelled=True)
            return

        success = exit_status == QProcess.ExitStatus.NormalExit and exit_code == 0
        error = ""
        if success:
            try:
                if not job.temp.exists():
                    success = False
                    error = f"{spec.backend_name} finished without creating an output file."
                elif job.temp.stat().st_size == 0:
                    success = False
                    error = f"{spec.backend_name} produced an empty file."
                else:
                    os.replace(job.temp, job.output)
            except OSError as exc:
                success = False
                error = f"Could not save the converted file: {exc}"
        else:
            error = bk.clean_error(bytes(self._stderr), exit_code, spec.backend_name)
            # Prefer a slightly more specific hint when stderr was silent.
            if exit_status != QProcess.ExitStatus.NormalExit and not self._stderr.strip():
                error = f"{spec.backend_name} stopped unexpectedly."

        if success:
            self._succeeded += 1
            self.jobFinished.emit(scheduled.uid, True, str(job.output), "", elapsed_ms, False)
        else:
            self._cleanup_temp(job.temp)
            self._failed += 1
            self.jobFinished.emit(scheduled.uid, False, "", error, elapsed_ms, False)

        self._current = None
        self._schedule_next()

    @staticmethod
    def _cleanup_temp(path: Path) -> None:
        try:
            path.unlink(missing_ok=True)
        except OSError:
            pass
