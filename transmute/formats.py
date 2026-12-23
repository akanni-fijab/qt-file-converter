"""Format registry and conversion rules for Transmute.

This module is deliberately free of Qt imports so the conversion rules can be
unit-tested in isolation and reused from scripts.
"""
from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
from typing import Iterable

IMAGE = "image"
AUDIO = "audio"
VIDEO = "video"
DOCUMENT = "document"

CATEGORY_LABELS = {
    IMAGE: "Image",
    AUDIO: "Audio",
    VIDEO: "Video",
    DOCUMENT: "Document",
}

CATEGORY_PLURALS = {
    IMAGE: "images",
    AUDIO: "audio files",
    VIDEO: "videos",
    DOCUMENT: "documents",
}


@dataclass(frozen=True)
class Format:
    id: str
    label: str
    category: str
    extensions: tuple[str, ...]
    can_input: bool = True
    can_output: bool = True
    output_ext: str | None = None

    @property
    def ext(self) -> str:
        return self.output_ext or self.id


def _f(
    id: str,
    label: str,
    category: str,
    *extensions: str,
    can_input: bool = True,
    can_output: bool = True,
    output_ext: str | None = None,
) -> Format:
    exts = extensions or (id,)
    return Format(id, label, category, tuple(e.lower().lstrip(".") for e in exts), can_input, can_output, output_ext)


# ---------------------------------------------------------------------------
# Registry
# ---------------------------------------------------------------------------

FORMATS: dict[str, Format] = {
    # Images ---------------------------------------------------------------
    "png": _f("png", "PNG", IMAGE),
    "jpg": _f("jpg", "JPG", IMAGE, "jpg", "jpeg", "jpe", "jfif"),
    "webp": _f("webp", "WebP", IMAGE),
    "gif": _f("gif", "GIF", IMAGE),
    "bmp": _f("bmp", "BMP", IMAGE),
    "tiff": _f("tiff", "TIFF", IMAGE, "tif", "tiff"),
    "ico": _f("ico", "ICO", IMAGE),
    "avif": _f("avif", "AVIF", IMAGE),
    "heic": _f("heic", "HEIC", IMAGE, "heic", "heif"),
    "svg": _f("svg", "SVG", IMAGE, can_output=False),
    # Audio ----------------------------------------------------------------
    "mp3": _f("mp3", "MP3", AUDIO),
    "wav": _f("wav", "WAV", AUDIO, "wav", "wave"),
    "flac": _f("flac", "FLAC", AUDIO),
    "ogg": _f("ogg", "OGG", AUDIO, "ogg", "oga"),
    "opus": _f("opus", "Opus", AUDIO),
    "m4a": _f("m4a", "M4A", AUDIO),
    "aac": _f("aac", "AAC", AUDIO),
    "wma": _f("wma", "WMA", AUDIO),
    "aiff": _f("aiff", "AIFF", AUDIO, "aiff", "aif", "aifc"),
    # Video ----------------------------------------------------------------
    "mp4": _f("mp4", "MP4", VIDEO, "mp4", "m4v"),
    "mkv": _f("mkv", "MKV", VIDEO, "mkv", "mk3d"),
    "mov": _f("mov", "MOV", VIDEO),
    "webm": _f("webm", "WebM", VIDEO),
    "avi": _f("avi", "AVI", VIDEO),
    "flv": _f("flv", "FLV", VIDEO, can_input=True, can_output=False),
    "wmv": _f("wmv", "WMV", VIDEO, can_input=True, can_output=False),
    "mpg": _f("mpg", "MPEG", VIDEO, "mpg", "mpeg", can_input=True, can_output=False),
    "ts": _f("ts", "TS", VIDEO, "ts", "mts", "m2ts", can_input=True, can_output=False),
    "3gp": _f("3gp", "3GP", VIDEO, can_input=True, can_output=False),
    # Documents ------------------------------------------------------------
    "pdf": _f("pdf", "PDF", DOCUMENT, can_input=False),
    "docx": _f("docx", "DOCX", DOCUMENT),
    "odt": _f("odt", "ODT", DOCUMENT),
    "html": _f("html", "HTML", DOCUMENT, "html", "htm", "xhtml"),
    "md": _f("md", "Markdown", DOCUMENT, "md", "markdown", "mdown", "mkd", output_ext="md"),
    "txt": _f("txt", "TXT", DOCUMENT, "txt", "text"),
    "epub": _f("epub", "EPUB", DOCUMENT),
    "rtf": _f("rtf", "RTF", DOCUMENT),
    "tex": _f("tex", "LaTeX", DOCUMENT, "tex", "latex", "ltx"),
}

# Base candidate targets, in the order they appear in dropdown menus.
_IMAGE_TARGETS = ["png", "jpg", "webp", "avif", "gif", "bmp", "tiff", "ico", "heic"]
_AUDIO_TARGETS = ["mp3", "wav", "flac", "ogg", "opus", "m4a", "aac", "wma", "aiff"]
_VIDEO_TARGETS = ["mp4", "mkv", "mov", "webm", "avi", "gif"]
_DOCUMENT_TARGETS = ["pdf", "docx", "odt", "html", "md", "txt", "epub", "rtf", "tex"]

_DEFAULT_TARGETS = {
    "png": "webp",
    "jpg": "png",
    "webp": "png",
    "gif": "png",
    "bmp": "png",
    "tiff": "png",
    "ico": "png",
    "avif": "png",
    "heic": "png",
    "svg": "png",
}

_EXTENSION_INDEX: dict[str, str] = {}
for _fmt in FORMATS.values():
    if _fmt.can_input:
        for _ext in _fmt.extensions:
            _EXTENSION_INDEX[_ext] = _fmt.id

# Common aliases that are not file extensions in their own right.
_EXTENSION_INDEX.setdefault("jpeg", "jpg")
_EXTENSION_INDEX.setdefault("tif", "tiff")
_EXTENSION_INDEX.setdefault("markdown", "md")


# ---------------------------------------------------------------------------
# Lookup helpers
# ---------------------------------------------------------------------------

def normalize_extension(ext: str) -> str:
    return ext.lower().lstrip(".")


def format_for_extension(ext: str) -> Format | None:
    fid = _EXTENSION_INDEX.get(normalize_extension(ext))
    return FORMATS.get(fid) if fid else None


def format_for_path(path: str | Path) -> Format | None:
    return format_for_extension(Path(path).suffix)


def get_format(format_id: str) -> Format:
    return FORMATS[format_id]


def supported_input_extensions() -> list[str]:
    return sorted(_EXTENSION_INDEX.keys())


def base_targets(source_id: str) -> list[str]:
    """Every target format that makes sense for a source, before checking
    which conversion backends are installed."""
    src = FORMATS.get(source_id)
    if src is None:
        return []

    if src.category == IMAGE:
        candidates = list(_IMAGE_TARGETS)
    elif src.category == AUDIO:
        candidates = list(_AUDIO_TARGETS)
    elif src.category == VIDEO:
        candidates = list(_VIDEO_TARGETS) + [t for t in _AUDIO_TARGETS if t not in _VIDEO_TARGETS]
    elif src.category == DOCUMENT:
        candidates = list(_DOCUMENT_TARGETS)
    else:
        return []

    seen: set[str] = set()
    result: list[str] = []
    for target in candidates:
        if target == source_id or target in seen:
            continue
        fmt = FORMATS.get(target)
        if fmt is None or not fmt.can_output:
            continue
        seen.add(target)
        result.append(target)
    return result


def preferred_target(source_id: str, available: Iterable[str]) -> str | None:
    """Pick a sensible default target given the targets currently available."""
    options = list(available)
    if not options:
        return None
    src = FORMATS[source_id]

    if src.category == IMAGE:
        wanted = _DEFAULT_TARGETS.get(source_id, "png")
        return wanted if wanted in options else options[0]

    if src.category == AUDIO:
        wanted = "wav" if source_id == "mp3" else "mp3"
        if wanted in options:
            return wanted
        return next((t for t in ("mp3", "wav", "flac", "ogg") if t in options), options[0])

    if src.category == VIDEO:
        # MP4 -> WebM and WebM -> MP4 are the most useful one-click defaults;
        # other containers default to MP4.
        if source_id == "mp4":
            wanted = "webm"
        elif source_id == "webm":
            wanted = "mp4"
        else:
            wanted = "mp4"
        if wanted in options:
            return wanted
        return next((t for t in ("mp4", "mkv", "mov", "avi") if t in options), options[0])

    # Documents
    if "pdf" in options:
        return "pdf"
    if source_id != "docx" and "docx" in options:
        return "docx"
    if source_id != "html" and "html" in options:
        return "html"
    return options[0]


def category_label(category: str) -> str:
    return CATEGORY_LABELS.get(category, category.title())


def target_category(source_id: str, target_id: str) -> str:
    """Category label for the output (GIF from a video is still an image)."""
    return FORMATS[target_id].category


def all_target_formats() -> list[Format]:
    return [f for f in FORMATS.values() if f.can_output]


def conversion_reader(source_id: str) -> str:
    """Pandoc reader name for a document format."""
    return {
        "md": "markdown",
        "txt": "markdown",
        "html": "html",
        "docx": "docx",
        "odt": "odt",
        "rtf": "rtf",
        "epub": "epub",
        "tex": "latex",
    }[source_id]


def conversion_writer(target_id: str) -> str:
    """Pandoc writer name. PDF is handled separately (written through a PDF engine)."""
    return {
        "docx": "docx",
        "odt": "odt",
        "html": "html5",
        "md": "gfm",
        "txt": "plain",
        "epub": "epub3",
        "rtf": "rtf",
        "tex": "latex",
        "pdf": "pdf",
    }[target_id]
