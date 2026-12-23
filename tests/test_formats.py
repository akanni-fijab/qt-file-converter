"""Unit tests for the format registry (no Qt required)."""
from __future__ import annotations

import unittest

from transmute import formats as fmt


class FormatLookupTests(unittest.TestCase):
    def test_extension_lookup_is_case_insensitive(self) -> None:
        self.assertEqual(fmt.format_for_path("Photo.PNG").id, "png")
        self.assertEqual(fmt.format_for_path("photo.JPEG").id, "jpg")
        self.assertEqual(fmt.format_for_path("notes.Md").id, "md")
        self.assertEqual(fmt.format_for_path("clip.mkv").id, "mkv")
        self.assertEqual(fmt.format_for_path("sound.aif").id, "aiff")
        self.assertEqual(fmt.format_for_path("page.htm").id, "html")

    def test_unknown_extensions_have_no_format(self) -> None:
        self.assertIsNone(fmt.format_for_path("archive.zip"))
        self.assertIsNone(fmt.format_for_path("README"))
        self.assertIsNone(fmt.format_for_extension(".xyz"))

    def test_pdf_is_output_only(self) -> None:
        self.assertIsNone(fmt.format_for_path("report.pdf"))
        self.assertFalse(fmt.FORMATS["pdf"].can_input)
        self.assertTrue(fmt.FORMATS["pdf"].can_output)

    def test_svg_and_legacy_video_containers_are_input_only(self) -> None:
        for fid in ("svg", "flv", "wmv", "mpg", "ts", "3gp"):
            self.assertTrue(fmt.FORMATS[fid].can_input, fid)
            self.assertFalse(fmt.FORMATS[fid].can_output, fid)

    def test_output_extensions_are_sane(self) -> None:
        self.assertEqual(fmt.FORMATS["jpg"].ext, "jpg")
        self.assertEqual(fmt.FORMATS["tiff"].ext, "tiff")
        self.assertEqual(fmt.FORMATS["md"].ext, "md")
        self.assertEqual(fmt.FORMATS["aiff"].ext, "aiff")

    def test_supported_extensions_cover_every_input_format(self) -> None:
        supported = set(fmt.supported_input_extensions())
        self.assertIn("jpeg", supported)
        self.assertIn("markdown", supported)
        self.assertNotIn("pdf", supported)
        for f in fmt.FORMATS.values():
            if f.can_input:
                for ext in f.extensions:
                    self.assertIn(ext, supported)


class TargetRuleTests(unittest.TestCase):
    def test_no_format_ever_targets_itself(self) -> None:
        for fid in fmt.FORMATS:
            self.assertNotIn(fid, fmt.base_targets(fid), fid)

    def test_every_target_is_an_output_format(self) -> None:
        for fid in fmt.FORMATS:
            for target in fmt.base_targets(fid):
                self.assertIn(target, fmt.FORMATS)
                self.assertTrue(fmt.FORMATS[target].can_output, f"{fid} -> {target}")

    def test_webm_can_convert_both_ways(self) -> None:
        self.assertIn("webm", fmt.base_targets("mp4"))
        self.assertIn("mp4", fmt.base_targets("webm"))
        self.assertNotIn("webm", fmt.base_targets("webm"))

    def test_video_can_extract_audio(self) -> None:
        targets = fmt.base_targets("mp4")
        for audio in ("mp3", "wav", "flac", "ogg", "opus", "m4a", "aac", "wma", "aiff"):
            self.assertIn(audio, targets)

    def test_gif_is_available_for_images_and_video_but_not_gif(self) -> None:
        self.assertIn("gif", fmt.base_targets("png"))
        self.assertIn("gif", fmt.base_targets("mp4"))
        self.assertNotIn("gif", fmt.base_targets("gif"))

    def test_documents_offer_the_full_writer_set(self) -> None:
        targets = fmt.base_targets("md")
        for expected in ("pdf", "docx", "odt", "html", "txt", "epub", "rtf", "tex"):
            self.assertIn(expected, targets)
        self.assertNotIn("md", targets)

    def test_target_categories(self) -> None:
        self.assertIn("gif", fmt.base_targets("mp4"))
        self.assertEqual(fmt.FORMATS["gif"].category, fmt.IMAGE)
        self.assertEqual(fmt.target_category("mp4", "mp3"), fmt.AUDIO)


class PreferredTargetTests(unittest.TestCase):
    def test_image_defaults(self) -> None:
        self.assertEqual(fmt.preferred_target("png", fmt.base_targets("png")), "webp")
        self.assertEqual(fmt.preferred_target("jpg", fmt.base_targets("jpg")), "png")
        self.assertEqual(fmt.preferred_target("svg", fmt.base_targets("svg")), "png")
        # Falls back to the first available option when the favourite is absent.
        self.assertEqual(fmt.preferred_target("png", ["gif", "bmp"]), "gif")

    def test_audio_defaults(self) -> None:
        self.assertEqual(fmt.preferred_target("wav", fmt.base_targets("wav")), "mp3")
        self.assertEqual(fmt.preferred_target("mp3", fmt.base_targets("mp3")), "wav")
        self.assertEqual(fmt.preferred_target("flac", fmt.base_targets("flac")), "mp3")

    def test_video_defaults(self) -> None:
        self.assertEqual(fmt.preferred_target("mp4", fmt.base_targets("mp4")), "webm")
        self.assertEqual(fmt.preferred_target("webm", fmt.base_targets("webm")), "mp4")
        self.assertEqual(fmt.preferred_target("mkv", fmt.base_targets("mkv")), "mp4")
        # Without WebM the next container fallback is MKV (mp4 itself is excluded).
        self.assertEqual(
            fmt.preferred_target("mp4", [t for t in fmt.base_targets("mp4") if t != "webm"]),
            "mkv",
        )

    def test_document_defaults(self) -> None:
        self.assertEqual(fmt.preferred_target("md", fmt.base_targets("md")), "pdf")
        self.assertEqual(
            fmt.preferred_target("md", [t for t in fmt.base_targets("md") if t != "pdf"]),
            "docx",
        )
        self.assertEqual(fmt.preferred_target("docx", ["pdf", "md"]), "pdf")
        self.assertEqual(fmt.preferred_target("md", ["html", "txt"]), "html")
        self.assertEqual(fmt.preferred_target("html", ["html", "txt"]), "html")
        self.assertIsNone(fmt.preferred_target("png", []))


class PandocMappingTests(unittest.TestCase):
    def test_readers_and_writers_exist_for_all_documents(self) -> None:
        for f in fmt.FORMATS.values():
            if f.category != fmt.DOCUMENT:
                continue
            if f.can_input:
                self.assertTrue(fmt.conversion_reader(f.id), f.id)
            if f.can_output:
                self.assertTrue(fmt.conversion_writer(f.id), f.id)

    def test_known_mappings(self) -> None:
        self.assertEqual(fmt.conversion_reader("md"), "markdown")
        self.assertEqual(fmt.conversion_reader("tex"), "latex")
        self.assertEqual(fmt.conversion_writer("html"), "html5")
        self.assertEqual(fmt.conversion_writer("md"), "gfm")
        self.assertEqual(fmt.conversion_writer("txt"), "plain")
        self.assertEqual(fmt.conversion_writer("epub"), "epub3")


if __name__ == "__main__":
    unittest.main()
