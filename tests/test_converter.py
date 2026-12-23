"""Tests for the asynchronous ConversionRunner (with real and fake backends)."""
from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from transmute import backends as bk
from tests.qt_helpers import FIXTURES, get_app, pump, wait_until


def real_backends_or_none() -> bk.BackendSet | None:
    backends = bk.detect_backends()
    if not (backends.ffmpeg.available and backends.magick.available and backends.pandoc.available):
        return None
    return backends


class RunnerRecorder:
    """Collects every signal emitted by ConversionRunner."""

    def __init__(self, runner) -> None:
        self.started: list[int] = []
        self.progress: list[tuple[int, float]] = []
        self.finished: list[tuple] = []
        self.batches: list[tuple] = []
        runner.jobStarted.connect(lambda uid: self.started.append(uid))
        runner.jobProgress.connect(lambda uid, frac: self.progress.append((uid, frac)))
        runner.jobFinished.connect(lambda *args: self.finished.append(args))
        runner.batchFinished.connect(lambda *args: self.batches.append(args))

    @property
    def done(self) -> bool:
        return bool(self.batches)


def make_job(source: Path, target: str, out_dir: Path, out_name: str | None = None) -> bk.ConversionJob:
    ext = {"jpg": "jpg"}.get(target, target)
    output = out_dir / (out_name or f"{source.stem}.{ext}")
    source_format = bk.fmt.format_for_path(source)
    return bk.ConversionJob(
        source=source,
        source_fmt=source_format.id if source_format else "",
        target=target,
        output=output,
        temp=bk.make_temp_path(output),
    )


class ConversionRunnerTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.app = get_app()
        cls.backends = real_backends_or_none()

    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)
        self.out = self.tmp / "out"
        self.out.mkdir()

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def require_real(self) -> bk.BackendSet:
        if self.backends is None:
            self.skipTest("FFmpeg / ImageMagick / Pandoc are not all installed")
        return self.backends

    # -- success paths -----------------------------------------------------
    def test_sequential_batch_succeeds_and_cleans_temp_files(self) -> None:
        from transmute.converter import ConversionRunner, ScheduledJob

        backends = self.require_real()
        runner = ConversionRunner(backends)
        recorder = RunnerRecorder(runner)

        wav_job = make_job(FIXTURES / "sample.wav", "mp3", self.out)
        png_job = make_job(FIXTURES / "sample.png", "jpg", self.out, "picture.jpg")
        runner.start([ScheduledJob(11, wav_job), ScheduledJob(22, png_job)])

        self.assertTrue(wait_until(self.app, lambda: recorder.done, 60))
        self.assertFalse(runner.is_running)
        self.assertEqual(recorder.batches, [(2, 0, 0, False)])
        self.assertEqual(recorder.started, [11, 22])
        self.assertEqual([f[0] for f in recorder.finished], [11, 22])
        for uid, success, output, error, duration, cancelled in recorder.finished:
            self.assertTrue(success, f"{uid}: {error}")
            self.assertEqual(error, "")
            self.assertFalse(cancelled)
            self.assertGreaterEqual(duration, 0)
            self.assertEqual(Path(output), self.out / ("sample.mp3" if uid == 11 else "picture.jpg"))
            self.assertGreater(Path(output).stat().st_size, 0)
        # Real progress from ffmpeg's -progress stream reaches the UI.
        self.assertTrue(any(uid == 11 and 0 < frac <= 1 for uid, frac in recorder.progress))
        # No staging files remain next to the outputs.
        self.assertEqual(list(self.out.glob(".transmute-*")), [])

    def test_batch_with_multiple_fast_image_conversions(self) -> None:
        from transmute.converter import ConversionRunner, ScheduledJob

        backends = self.require_real()
        runner = ConversionRunner(backends)
        recorder = RunnerRecorder(runner)
        jobs = [
            ScheduledJob(1, make_job(FIXTURES / "sample.png", "webp", self.out, "one.webp")),
            ScheduledJob(2, make_job(FIXTURES / "sample.jpg", "png", self.out, "two.png")),
            ScheduledJob(3, make_job(FIXTURES / "sample.svg", "png", self.out, "three.png")),
        ]
        runner.start(jobs)
        self.assertTrue(wait_until(self.app, lambda: recorder.done, 60))
        self.assertEqual(recorder.batches, [(3, 0, 0, False)])
        self.assertEqual(len(recorder.finished), 3)
        for name in ("one.webp", "two.png", "three.png"):
            self.assertGreater((self.out / name).stat().st_size, 0, name)

    # -- failure paths -----------------------------------------------------
    def test_corrupt_image_fails_without_leaving_artifacts(self) -> None:
        from transmute.converter import ConversionRunner, ScheduledJob

        backends = self.require_real()
        broken = self.tmp / "broken.png"
        broken.write_bytes(b"this is definitely not a png file")
        runner = ConversionRunner(backends)
        recorder = RunnerRecorder(runner)
        job = make_job(broken, "jpg", self.out)
        runner.start([ScheduledJob(7, job)])

        self.assertTrue(wait_until(self.app, lambda: recorder.done, 60))
        self.assertEqual(len(recorder.finished), 1)
        uid, success, output, error, _duration, cancelled = recorder.finished[0]
        self.assertEqual(uid, 7)
        self.assertFalse(success)
        self.assertFalse(cancelled)
        self.assertEqual(output, "")
        self.assertTrue(error)
        self.assertLess(len(error), 600)
        self.assertEqual(recorder.batches, [(0, 1, 0, False)])
        self.assertFalse(job.output.exists())
        self.assertFalse(job.temp.exists())
        self.assertEqual(list(self.out.glob(".transmute-*")), [])

    def test_missing_source_is_reported(self) -> None:
        from transmute.converter import ConversionRunner, ScheduledJob

        backends = self.require_real()
        runner = ConversionRunner(backends)
        recorder = RunnerRecorder(runner)
        job = make_job(FIXTURES / "sample.wav", "mp3", self.out)
        job.source = self.tmp / "gone.wav"
        runner.start([ScheduledJob(3, job)])

        self.assertTrue(wait_until(self.app, lambda: recorder.done, 20))
        uid, success, output, error, duration, cancelled = recorder.finished[0]
        self.assertEqual(uid, 3)
        self.assertFalse(success)
        self.assertIn("no longer exists", error)
        self.assertFalse(cancelled)
        self.assertEqual(recorder.batches, [(0, 1, 0, False)])

    def test_failed_to_start_backend_is_reported(self) -> None:
        from transmute.converter import ConversionRunner, ScheduledJob

        backends = self.require_real()
        backends = bk.BackendSet(
            ffmpeg=bk.BackendInfo("ffmpeg", "FFmpeg", path=self.tmp / "no-such-ffmpeg", version="x", available=True),
            ffprobe=backends.ffprobe,
            magick=backends.magick,
            pandoc=backends.pandoc,
            pdf_engine=backends.pdf_engine,
            image_write_formats=backends.image_write_formats,
        )
        runner = ConversionRunner(backends)
        recorder = RunnerRecorder(runner)
        job = make_job(FIXTURES / "sample.wav", "mp3", self.out)
        runner.start([ScheduledJob(5, job)])

        self.assertTrue(wait_until(self.app, lambda: recorder.done, 20))
        uid, success, output, error, duration, cancelled = recorder.finished[0]
        self.assertEqual(uid, 5)
        self.assertFalse(success)
        self.assertIn("Could not start FFmpeg", error)
        self.assertEqual(recorder.batches, [(0, 1, 0, False)])
        self.assertFalse(job.temp.exists())

    # -- cancellation ------------------------------------------------------
    def make_slow_backends(self) -> bk.BackendSet:
        script = self.tmp / "slow-ffmpeg"
        script.write_text("#!/usr/bin/env bash\nsleep 30\n")
        script.chmod(0o755)
        return bk.BackendSet(
            ffmpeg=bk.BackendInfo("ffmpeg", "FFmpeg", path=script, version="fake", available=True),
            ffprobe=bk.BackendInfo("ffprobe", "ffprobe", error="not found"),
            magick=bk.BackendInfo("imagemagick", "ImageMagick", error="not found"),
            pandoc=bk.BackendInfo("pandoc", "Pandoc", error="not found"),
            pdf_engine=bk.BackendInfo("pdf_engine", "PDF engine", error="none"),
            image_write_formats=None,
        )

    def test_cancel_mid_job_marks_only_current_job_cancelled(self) -> None:
        from transmute.converter import ConversionRunner, ScheduledJob

        runner = ConversionRunner(self.make_slow_backends())
        recorder = RunnerRecorder(runner)
        first = make_job(FIXTURES / "sample.wav", "mp3", self.out, "first.mp3")
        second = make_job(FIXTURES / "sample.wav", "mp3", self.out, "second.mp3")
        runner.start([ScheduledJob(1, first), ScheduledJob(2, second)])

        self.assertTrue(wait_until(self.app, lambda: recorder.started == [1], 10))
        pump(self.app, 0.3)
        self.assertTrue(runner.is_running)
        self.assertTrue(any(uid == 1 and frac > 0 for uid, frac in recorder.progress))
        runner.cancel()

        self.assertTrue(wait_until(self.app, lambda: recorder.done, 10))
        self.assertFalse(runner.is_running)
        self.assertEqual(len(recorder.batches), 1)
        succeeded, failed, cancelled_count, was_cancelled = recorder.batches[0]
        self.assertEqual((succeeded, failed, was_cancelled), (0, 0, True))
        self.assertEqual(cancelled_count, 2)
        # Only the running job emits a cancelled jobFinished; the next job never starts.
        self.assertEqual(recorder.started, [1])
        self.assertEqual(len(recorder.finished), 1)
        uid, success, output, error, _duration, cancelled = recorder.finished[0]
        self.assertEqual(uid, 1)
        self.assertFalse(success)
        self.assertTrue(cancelled)
        self.assertEqual(recorder.finished[0][2], "")
        self.assertFalse(first.output.exists())
        self.assertFalse(first.temp.exists())
        self.assertFalse(second.temp.exists())

    def test_cancel_when_idle_is_a_no_op(self) -> None:
        from transmute.converter import ConversionRunner

        runner = ConversionRunner(self.make_slow_backends())
        recorder = RunnerRecorder(runner)
        runner.cancel()
        pump(self.app, 0.1)
        self.assertEqual(recorder.batches, [])
        self.assertFalse(runner.is_running)

    def test_second_start_while_running_raises(self) -> None:
        from transmute.converter import ConversionRunner, ScheduledJob

        runner = ConversionRunner(self.make_slow_backends())
        recorder = RunnerRecorder(runner)
        job = make_job(FIXTURES / "sample.wav", "mp3", self.out)
        runner.start([ScheduledJob(1, job)])
        try:
            with self.assertRaises(RuntimeError):
                runner.start([ScheduledJob(2, job)])
            runner.cancel()
            self.assertTrue(wait_until(self.app, lambda: recorder.done, 10))
        finally:
            if runner.is_running:
                runner.cancel()
                wait_until(self.app, lambda: recorder.done, 10)


if __name__ == "__main__":
    unittest.main()
