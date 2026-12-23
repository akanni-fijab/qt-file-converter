"""End-to-end conversion matrix: every source fixture × every available target.

Runs the real CLI backends (ImageMagick, FFmpeg, Pandoc + Typst) and checks
both exit codes and output signatures. Skipped when backends are missing.
"""
from __future__ import annotations

import os
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

from transmute import backends as bk
from transmute import formats as fmt
from tests.qt_helpers import FIXTURES

SOURCES = [
    "sample.png",
    "sample.jpg",
    "sample.svg",
    "sample.wav",
    "sample.mp3",
    "sample.mp4",
    "sample.md",
    "sample.docx",
    "sample.html",
    "sample.txt",
]

def _zip(b: bytes) -> bool:
    return b.startswith(b"PK\x03\x04")


SIGNATURES = {
    "png": lambda b: b.startswith(b"\x89PNG\r\n\x1a\n"),
    "jpg": lambda b: b.startswith(b"\xff\xd8\xff"),
    "webp": lambda b: b[:4] == b"RIFF" and b[8:12] == b"WEBP",
    "gif": lambda b: b[:6] in (b"GIF87a", b"GIF89a"),
    "bmp": lambda b: b[:2] == b"BM",
    "tiff": lambda b: b[:4] in (b"II*\x00", b"MM\x00*"),
    "ico": lambda b: b[:4] == b"\x00\x00\x01\x00",
    "avif": lambda b: b[4:8] == b"ftyp" and b"avif" in b[8:40],
    "mp3": lambda b: b.startswith(b"ID3") or b[:2] in (b"\xff\xfb", b"\xff\xf3", b"\xff\xf2", b"\xff\xfa"),
    "wav": lambda b: b[:4] == b"RIFF" and b[8:12] == b"WAVE",
    "flac": lambda b: b[:4] == b"fLaC",
    "ogg": lambda b: b[:4] == b"OggS",
    "opus": lambda b: b[:4] == b"OggS",
    "m4a": lambda b: b[4:8] == b"ftyp",
    "aac": lambda b: b[:2] in (b"\xff\xf1", b"\xff\xf9", b"\xff\xf0", b"\xff\xf8"),
    "wma": lambda b: b[:16] == bytes.fromhex("3026b2758e66cf11a6d900aa0062ce6c"),
    "aiff": lambda b: b[:4] == b"FORM" and b[8:12] == b"AIFF",
    "mp4": lambda b: b[4:8] == b"ftyp",
    "mkv": lambda b: b[:4] == b"\x1a\x45\xdf\xa3",
    "mov": lambda b: b[4:8] in (b"ftyp", b"moov", b"mdat", b"wide", b"free"),
    "webm": lambda b: b[:4] == b"\x1a\x45\xdf\xa3",
    "avi": lambda b: b[:4] == b"RIFF" and b[8:12] == b"AVI ",
    "pdf": lambda b: b.startswith(b"%PDF-"),
    "docx": _zip,
    "odt": _zip,
    "epub": _zip,
    "html": lambda b: b"<html" in b[:800].lower() or b"<!doctype html" in b[:800].lower(),
    "md": lambda b: len(b.strip()) > 0,
    "txt": lambda b: len(b.strip()) > 0,
    # Pandoc's RTF writer starts directly with the document group ("{\pard ...").
    "rtf": lambda b: b.startswith(b"{\\rtf") or b.startswith(b"{\\pard"),
    "tex": lambda b: b"\\documentclass" in b or b"\\begin{document}" in b or b"\\section" in b,
}


class ConversionMatrixTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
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
        cls._tmp = tempfile.TemporaryDirectory()
        cls.tmp = Path(cls._tmp.name)

    @classmethod
    def tearDownClass(cls) -> None:
        cls._tmp.cleanup()

    def test_every_source_x_every_target(self) -> None:
        total = 0
        started = time.monotonic()
        for name in SOURCES:
            source = (FIXTURES / name).resolve()
            source_format = fmt.format_for_path(source)
            self.assertIsNotNone(source_format, name)
            targets = self.backends.targets_for(source_format.id)
            self.assertTrue(targets, f"no targets for {name}")
            for target in targets:
                total += 1
                with self.subTest(source=name, target=target):
                    output = self.tmp / f"{source.stem}__to__{target}.{fmt.FORMATS[target].ext}"
                    job = bk.ConversionJob(
                        source=source,
                        source_fmt=source_format.id,
                        target=target,
                        output=output,
                        temp=bk.make_temp_path(output),
                    )
                    spec = bk.build_command(job, self.backends)
                    self.assertNotIn(str(job.output), spec.argv)
                    self.assertIn(str(job.temp), spec.argv)
                    proc = subprocess.run(
                        spec.argv,
                        capture_output=True,
                        text=True,
                        timeout=180,
                        cwd=str(source.parent),
                        stdin=subprocess.DEVNULL,
                    )
                    diagnostic = f"{name} -> {target}: {bk.clean_error(proc.stderr, proc.returncode, spec.backend_name)}"
                    self.assertEqual(proc.returncode, 0, diagnostic)
                    self.assertTrue(job.temp.exists(), diagnostic)
                    size = job.temp.stat().st_size
                    self.assertGreater(size, 0, diagnostic)
                    data = job.temp.read_bytes()
                    os.replace(job.temp, output)
                    check = SIGNATURES.get(target)
                    self.assertIsNotNone(check, f"no signature check for {target}")
                    self.assertTrue(check(data), f"unexpected {target} signature for {name}: {data[:16]!r}")
        elapsed = time.monotonic() - started
        self.assertGreaterEqual(total, 80)
        self.assertEqual(list(self.tmp.glob(".transmute-*")), [])
        print(f"\n  [integration] {total} conversions verified in {elapsed:.1f}s")

    def test_ffprobe_detects_fixture_duration(self) -> None:
        duration = bk.ffprobe_duration(self.backends.ffprobe.path, FIXTURES / "sample.mp4")
        self.assertIsNotNone(duration)
        self.assertAlmostEqual(duration, 2.0, delta=0.4)


if __name__ == "__main__":
    unittest.main()
