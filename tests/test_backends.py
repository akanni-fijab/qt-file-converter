"""Unit tests for backend command construction, naming and error cleanup.

These tests use fake BackendSet objects (no external binaries required).
"""
from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from transmute import backends as bk

IM_WRITABLE = frozenset({"PNG", "JPG", "JPEG", "WEBP", "GIF", "BMP", "TIFF", "ICO", "AVIF"})


def info(key: str, name: str, available: bool = True) -> bk.BackendInfo:
    if not available:
        return bk.BackendInfo(key, name, error="not found")
    return bk.BackendInfo(key, name, path=Path(f"/opt/fake/{key}"), version="1.0", available=True)


def fake_backends(
    *,
    ffmpeg: bool = True,
    magick: bool = True,
    pandoc: bool = True,
    pdf_engine: bool = True,
    im_formats: frozenset[str] | None = IM_WRITABLE,
) -> bk.BackendSet:
    pdf = info("pdf_engine", "Typst", available=pdf_engine)
    if pdf_engine:
        pdf.path = Path("/opt/fake/typst")
    return bk.BackendSet(
        ffmpeg=info("ffmpeg", "FFmpeg", available=ffmpeg),
        ffprobe=info("ffprobe", "ffprobe", available=ffmpeg),
        magick=info("imagemagick", "ImageMagick", available=magick),
        pandoc=info("pandoc", "Pandoc", available=pandoc),
        pdf_engine=pdf,
        image_write_formats=im_formats,
    )


class BackendInfoTests(unittest.TestCase):
    def test_available_tooltip_shows_version_and_path(self) -> None:
        tooltip = info("ffmpeg", "FFmpeg").tooltip
        self.assertIn("FFmpeg 1.0", tooltip)
        self.assertIn("/opt/fake/ffmpeg", tooltip)

    def test_missing_tooltip_shows_install_hint(self) -> None:
        tooltip = info("pandoc", "Pandoc", available=False).tooltip
        self.assertIn("was not found", tooltip)
        self.assertIn("install-backends.sh", tooltip)

    def test_engines_lists_the_three_primary_backends(self) -> None:
        names = [e.key for e in fake_backends().engines]
        self.assertEqual(names, ["ffmpeg", "imagemagick", "pandoc"])


class TargetCapabilityTests(unittest.TestCase):
    def test_image_targets_are_filtered_by_imagemagick_capabilities(self) -> None:
        targets = fake_backends().targets_for("png")
        self.assertNotIn("png", targets)
        self.assertNotIn("heic", targets)  # read-only in the probe result
        self.assertNotIn("svg", targets)  # SVG is never written
        self.assertEqual(targets[0], "jpg")
        self.assertIn("webp", targets)
        self.assertIn("avif", targets)

    def test_heic_is_offered_when_imagemagick_can_write_it(self) -> None:
        backends = fake_backends(im_formats=IM_WRITABLE | {"HEIC"})
        self.assertIn("heic", backends.targets_for("jpg"))

    def test_unprobed_imagemagick_uses_conservative_defaults(self) -> None:
        backends = fake_backends(im_formats=None)
        targets = backends.targets_for("jpg")
        self.assertIn("png", targets)
        self.assertNotIn("heic", targets)

    def test_audio_and_video_targets_need_ffmpeg(self) -> None:
        backends = fake_backends(ffmpeg=False)
        self.assertEqual(backends.targets_for("wav"), [])
        self.assertEqual(backends.targets_for("mp4"), [])
        self.assertTrue(backends.targets_for("png"))  # images still work

    def test_pdf_is_removed_without_a_pdf_engine(self) -> None:
        with_pdf = fake_backends(pdf_engine=True).targets_for("md")
        without_pdf = fake_backends(pdf_engine=False).targets_for("md")
        self.assertEqual(with_pdf[0], "pdf")
        self.assertNotIn("pdf", without_pdf)
        self.assertIn("docx", without_pdf)

    def test_documents_need_pandoc(self) -> None:
        self.assertEqual(fake_backends(pandoc=False).targets_for("md"), [])

    def test_unknown_format_has_no_targets(self) -> None:
        self.assertEqual(fake_backends().targets_for("nope"), [])

    def test_missing_backend_for(self) -> None:
        backends = fake_backends(ffmpeg=False, magick=False, pandoc=False)
        self.assertEqual(backends.missing_backend_for("wav"), "FFmpeg")
        self.assertEqual(backends.missing_backend_for("mp4"), "FFmpeg")
        self.assertEqual(backends.missing_backend_for("png"), "ImageMagick")
        self.assertEqual(backends.missing_backend_for("md"), "Pandoc")
        self.assertIsNone(backends.missing_backend_for("nope"))
        self.assertIsNone(fake_backends().missing_backend_for("png"))


class OutputNamingTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_uses_source_stem_and_target_extension(self) -> None:
        self.assertEqual(bk.unique_output_path(self.tmp, "holiday", "webp"), self.tmp / "holiday.webp")
        self.assertEqual(bk.unique_output_path(self.tmp, "holiday", "jpg"), self.tmp / "holiday.jpg")
        self.assertEqual(bk.unique_output_path(self.tmp, "notes", "md"), self.tmp / "notes.md")

    def test_avoids_overwriting_existing_files(self) -> None:
        (self.tmp / "holiday.webp").write_bytes(b"existing")
        first = bk.unique_output_path(self.tmp, "holiday", "webp")
        self.assertEqual(first.name, "holiday (1).webp")
        first.write_bytes(b"new")
        second = bk.unique_output_path(self.tmp, "holiday", "webp")
        self.assertEqual(second.name, "holiday (2).webp")

    def test_reserved_paths_are_skipped_until_added(self) -> None:
        reserved: set[str] = set()
        first = bk.unique_output_path(self.tmp, "clip", "mp4", reserved)
        reserved.add(bk.path_key(first))
        second = bk.unique_output_path(self.tmp, "clip", "mp4", reserved)
        self.assertEqual(first.name, "clip.mp4")
        self.assertEqual(second.name, "clip (1).mp4")

    def test_empty_stem_falls_back_to_converted(self) -> None:
        self.assertEqual(bk.unique_output_path(self.tmp, "   ", "png").name, "converted.png")

    def test_temp_path_is_hidden_unique_and_keeps_extension(self) -> None:
        output = self.tmp / "result.webp"
        first = bk.make_temp_path(output)
        second = bk.make_temp_path(output)
        self.assertNotEqual(first, second)
        self.assertEqual(first.parent, output.parent)
        self.assertEqual(first.suffix, ".webp")
        self.assertTrue(first.name.startswith(".transmute-"))
        self.assertNotEqual(first.name, output.name)


class CommandConstructionTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.tmp = Path(self._tmp.name)
        self.backends = fake_backends()

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def job(self, source_name: str, source_fmt: str, target: str, out_name: str) -> bk.ConversionJob:
        source = self.tmp / source_name
        output = self.tmp / out_name
        return bk.ConversionJob(source=source, source_fmt=source_fmt, target=target, output=output, temp=bk.make_temp_path(output))

    def test_image_command(self) -> None:
        job = self.job("photo.png", "png", "webp", "photo.webp")
        spec = bk.build_command(job, self.backends)
        self.assertEqual(spec.backend_key, "imagemagick")
        self.assertEqual(spec.backend_name, "ImageMagick")
        self.assertEqual(spec.progress_mode, "synthetic")
        self.assertEqual(spec.argv[0], "/opt/fake/imagemagick")
        self.assertEqual(spec.argv[1], f"{job.source}[0]")
        self.assertIn("-auto-orient", spec.argv)
        self.assertIn("-quality", spec.argv)
        self.assertEqual(spec.argv[-1], str(job.temp))

    def test_jpg_flattens_transparency_and_gif_keeps_all_frames(self) -> None:
        jpg = bk.build_command(self.job("a.png", "png", "jpg", "a.jpg"), self.backends).argv
        self.assertIn("-background", jpg)
        self.assertIn("#ffffff", jpg)
        gif = bk.build_command(self.job("anim.gif", "gif", "gif", "anim-out.gif"), self.backends).argv
        self.assertEqual(gif[1], str(self.tmp / "anim.gif"))  # no [0] scene selector
        self.assertIn("-layers", gif)
        ico = bk.build_command(self.job("a.png", "png", "ico", "a.ico"), self.backends).argv
        self.assertIn("icon:auto-resize=256,128,64,48,32,16", ico)

    def test_audio_command_uses_ffmpeg_with_progress_pipe(self) -> None:
        job = self.job("sound.wav", "wav", "mp3", "sound.mp3")
        spec = bk.build_command(job, self.backends)
        self.assertEqual(spec.backend_key, "ffmpeg")
        self.assertEqual(spec.progress_mode, "ffmpeg")
        self.assertEqual(spec.argv[0], "/opt/fake/ffmpeg")
        self.assertIn("-progress", spec.argv)
        self.assertIn("pipe:1", spec.argv)
        self.assertIn("libmp3lame", spec.argv)
        self.assertIn("-vn", spec.argv)
        self.assertEqual(spec.argv[-1], str(job.temp))

    def test_video_commands_for_codecs(self) -> None:
        webm = bk.build_command(self.job("clip.mp4", "mp4", "webm", "clip.webm"), self.backends).argv
        self.assertIn("libvpx-vp9", webm)
        self.assertIn("libopus", webm)
        self.assertIn("-map", webm)
        self.assertIn("0:a:0?", webm)
        gif = bk.build_command(self.job("clip.mp4", "mp4", "gif", "clip.gif"), self.backends).argv
        self.assertIn("-an", gif)
        self.assertTrue(any("palettegen" in arg for arg in gif))
        mp4 = bk.build_command(self.job("clip.webm", "webm", "mp4", "clip.mp4"), self.backends).argv
        self.assertIn("libx264", mp4)
        self.assertIn("+faststart", mp4)

    def test_document_pdf_command(self) -> None:
        job = self.job("notes.md", "md", "pdf", "notes.pdf")
        spec = bk.build_command(job, self.backends)
        self.assertEqual(spec.backend_key, "pandoc")
        argv = spec.argv
        self.assertEqual(argv[0], "/opt/fake/pandoc")
        self.assertEqual(argv[1], str(job.source))
        self.assertIn("markdown", argv)
        self.assertIn(f"--resource-path={self.tmp}", argv)
        self.assertIn("--pdf-engine=/opt/fake/typst", argv)
        self.assertNotIn("--embed-resources", argv)
        self.assertEqual(argv[argv.index("-o") + 1], str(job.temp))

    def test_document_html_and_markdown_commands(self) -> None:
        html = bk.build_command(self.job("notes.md", "md", "html", "notes.html"), self.backends).argv
        self.assertIn("html5", html)
        self.assertIn("-s", html)
        self.assertIn("--embed-resources", html)
        md = bk.build_command(self.job("notes.docx", "docx", "md", "notes.md"), self.backends).argv
        self.assertIn("gfm", md)
        self.assertIn("--wrap=none", md)
        self.assertNotIn("--embed-resources", md)

    def test_pdf_without_engine_raises(self) -> None:
        backends = fake_backends(pdf_engine=False)
        with self.assertRaises(bk.BackendError):
            bk.build_command(self.job("notes.md", "md", "pdf", "notes.pdf"), backends)

    def test_missing_backend_raises(self) -> None:
        with self.assertRaises(bk.BackendError):
            bk.build_command(self.job("a.png", "png", "webp", "a.webp"), fake_backends(magick=False))
        with self.assertRaises(bk.BackendError):
            bk.build_command(self.job("a.wav", "wav", "mp3", "a.mp3"), fake_backends(ffmpeg=False))
        with self.assertRaises(bk.BackendError):
            bk.build_command(self.job("a.md", "md", "html", "a.html"), fake_backends(pandoc=False))

    def test_unknown_source_format_raises(self) -> None:
        with self.assertRaises(bk.BackendError):
            bk.build_command(self.job("a.bin", "bin", "png", "a.png"), self.backends)

    def test_unsupported_target_for_backend_raises(self) -> None:
        with self.assertRaises(bk.BackendError):
            bk.build_command(self.job("a.wav", "wav", "png", "a.png"), self.backends)

    def test_conversion_job_create(self) -> None:
        job = bk.ConversionJob.create(self.tmp / "song.wav", "mp3", self.tmp / "song.mp3")
        self.assertEqual(job.source_fmt, "wav")
        self.assertEqual(job.target, "mp3")
        self.assertEqual(job.output, self.tmp / "song.mp3")
        self.assertTrue(job.temp.name.startswith(".transmute-"))
        self.assertEqual(job.temp.suffix, ".mp3")

    def test_ffprobe_duration_without_binary_returns_none(self) -> None:
        self.assertIsNone(bk.ffprobe_duration(None, self.tmp / "missing.wav"))


class ErrorCleaningTests(unittest.TestCase):
    def test_ffmpeg_progress_noise_is_dropped(self) -> None:
        stderr = (
            "frame=   12 fps=0.0 q=28.0 size=0kB time=00:00:00.50 bitrate=N/A speed=1.0x\n"
            "out_time_us=500000\n"
            "progress=continue\n"
            "\x1b[AVideo: Invalid data found when processing input\x1b[0m\n"
        )
        message = bk.clean_error(stderr, 1, "FFmpeg")
        self.assertEqual(message, "Video: Invalid data found when processing input")

    def test_bytes_input_is_decoded(self) -> None:
        self.assertIn("boom", bk.clean_error(b"\xffbad thing: boom\n", 1, "Pandoc"))

    def test_empty_stderr_mentions_exit_status(self) -> None:
        self.assertEqual(bk.clean_error("", 3, "FFmpeg"), "FFmpeg exited with status 3.")
        self.assertEqual(bk.clean_error(None, 0, "Pandoc"), "Pandoc could not complete the conversion.")

    def test_long_messages_are_truncated(self) -> None:
        message = bk.clean_error("x" * 900, 1, "ImageMagick", max_chars=80)
        self.assertEqual(len(message), 80)
        self.assertTrue(message.endswith("…"))

    def test_repeated_component_lines_are_deduplicated(self) -> None:
        stderr = "[png @ 0x1] first hint\n[png @ 0x1] real error message\n"
        self.assertEqual(bk.clean_error(stderr, 1, "FFmpeg"), "[png @ 0x1] real error message")


if __name__ == "__main__":
    unittest.main()
