"""Detection and command construction for Transmute's CLI backends.

Backends used:
  * FFmpeg + ffprobe  -> audio and video
  * ImageMagick       -> images
  * Pandoc (+ Typst or another PDF engine) -> documents
"""
from __future__ import annotations

import os
import re
import shutil
import subprocess
import uuid
from dataclasses import dataclass, field
from pathlib import Path

from . import formats as fmt

APP_ROOT = Path(__file__).resolve().parent.parent
ANSI_RE = re.compile(r"\x1b\[[0-9;?]*[ -/]*[@-~]")


# ---------------------------------------------------------------------------
# Data model
# ---------------------------------------------------------------------------

@dataclass
class BackendInfo:
    key: str
    name: str
    path: Path | None = None
    version: str = ""
    available: bool = False
    error: str = ""

    @property
    def display_version(self) -> str:
        if self.name and self.version:
            return f"{self.name} {self.version}"
        return self.name

    @property
    def tooltip(self) -> str:
        if self.available and self.path:
            return f"{self.display_version}\n{self.path}"
        install_hint = {
            "ffmpeg": "FFmpeg (e.g. sudo pacman -S ffmpeg, sudo apt install ffmpeg)",
            "imagemagick": "ImageMagick (e.g. sudo pacman -S imagemagick, sudo apt install imagemagick)",
            "pandoc": "Pandoc (e.g. sudo pacman -S pandoc, sudo apt install pandoc)",
        }.get(self.key, self.name)
        return f"{self.name} was not found.\nInstall {install_hint}\nor run ./scripts/install-backends.sh."


@dataclass
class BackendSet:
    ffmpeg: BackendInfo
    ffprobe: BackendInfo
    magick: BackendInfo
    pandoc: BackendInfo
    pdf_engine: BackendInfo
    # Uppercase ImageMagick coder names that are writable, or None when the
    # build could not be probed (in that case conservative defaults are used).
    image_write_formats: frozenset[str] | None = None

    @property
    def engines(self) -> list[BackendInfo]:
        return [self.ffmpeg, self.magick, self.pandoc]

    def image_can_write(self, target_id: str) -> bool:
        if self.image_write_formats is None:
            # Conservative fallback: everything except HEIC, which many builds
            # can read but not write.
            return target_id != "heic"
        target = fmt.FORMATS[target_id]
        candidates = {target.id.upper(), *(ext.upper() for ext in target.extensions)}
        return any(name in self.image_write_formats for name in candidates)

    def targets_for(self, source_id: str) -> list[str]:
        """Valid target formats for a source given the installed backends."""
        source = fmt.FORMATS.get(source_id)
        if source is None:
            return []
        base = fmt.base_targets(source_id)
        if source.category == fmt.IMAGE:
            if not self.magick.available:
                return []
            return [t for t in base if self.image_can_write(t)]
        if source.category in (fmt.AUDIO, fmt.VIDEO):
            if not self.ffmpeg.available:
                return []
            return base
        if source.category == fmt.DOCUMENT:
            if not self.pandoc.available:
                return []
            if not self.pdf_engine.available:
                base = [t for t in base if t != "pdf"]
            return base
        return []

    def missing_backend_for(self, source_id: str) -> str | None:
        source = fmt.FORMATS.get(source_id)
        if source is None:
            return None
        if source.category == fmt.IMAGE and not self.magick.available:
            return "ImageMagick"
        if source.category in (fmt.AUDIO, fmt.VIDEO) and not self.ffmpeg.available:
            return "FFmpeg"
        if source.category == fmt.DOCUMENT and not self.pandoc.available:
            return "Pandoc"
        return None


@dataclass
class ConversionJob:
    source: Path
    source_fmt: str
    target: str
    output: Path
    temp: Path

    @classmethod
    def create(cls, source: str | Path, target: str, output: str | Path) -> "ConversionJob":
        source_path = Path(source)
        output_path = Path(output)
        return cls(
            source=source_path,
            source_fmt=fmt.format_for_path(source_path).id if fmt.format_for_path(source_path) else "",
            target=target,
            output=output_path,
            temp=make_temp_path(output_path),
        )


@dataclass
class CommandSpec:
    argv: list[str]
    backend_key: str
    backend_name: str
    progress_mode: str = "synthetic"  # "ffmpeg" or "synthetic"


class BackendError(RuntimeError):
    pass


# ---------------------------------------------------------------------------
# Locating binaries
# ---------------------------------------------------------------------------

def backend_search_dirs() -> list[Path]:
    dirs: list[Path] = []
    env_dir = os.environ.get("TRANSMUTE_BACKEND_DIR")
    if env_dir:
        dirs.append(Path(env_dir).expanduser())
    dirs.extend(
        [
            Path.home() / ".local" / "share" / "transmute" / "backends" / "bin",
            APP_ROOT / "vendor" / "bin",
            Path.home() / ".local" / "bin",
            Path("/usr/local/bin"),
            Path("/usr/bin"),
            Path("/bin"),
        ]
    )
    seen: set[str] = set()
    unique: list[Path] = []
    for d in dirs:
        key = str(d)
        if key not in seen:
            seen.add(key)
            unique.append(d)
    path_entries = [str(d) for d in unique if d.is_dir()]
    if os.environ.get("PATH"):
        path_entries.append(os.environ["PATH"])
    return [Path(p) for p in path_entries]


def _is_executable_file(path: Path) -> bool:
    return path.is_file() and os.access(path, os.X_OK)


def find_binary(name: str, env_var: str | None = None, extra: list[str] | None = None) -> Path | None:
    if env_var:
        override = os.environ.get(env_var)
        if override:
            candidate = Path(override).expanduser()
            if candidate.is_dir():
                candidate = candidate / name
            if _is_executable_file(candidate):
                return candidate.resolve()
    names = [name, *(extra or [])]
    search = os.pathsep.join(str(d) for d in backend_search_dirs())
    for candidate_name in names:
        if os.path.sep in candidate_name:
            candidate = Path(candidate_name).expanduser()
            if _is_executable_file(candidate):
                return candidate.resolve()
            continue
        found = shutil.which(candidate_name, path=search)
        if found:
            return Path(found).resolve()
    return None


def _first_version_line(binary: Path, args: list[str], timeout: float = 8.0) -> str:
    try:
        proc = subprocess.run(
            [str(binary), *args],
            capture_output=True,
            text=True,
            errors="replace",
            timeout=timeout,
            stdin=subprocess.DEVNULL,
        )
    except (OSError, subprocess.SubprocessError) as exc:
        raise BackendError(str(exc)) from exc
    output = (proc.stdout or "") + "\n" + (proc.stderr or "")
    for line in output.splitlines():
        line = ANSI_RE.sub("", line).strip()
        if line:
            return line
    return ""


def _extract(pattern: str, text: str, fallback: str = "") -> str:
    match = re.search(pattern, text)
    if match:
        return match.group(1)
    return fallback


def _detect_ffmpeg_tool(key: str, name: str, binary_name: str, env_var: str) -> BackendInfo:
    path = find_binary(binary_name, env_var=env_var)
    if path is None:
        return BackendInfo(key, name, error="not found")
    try:
        line = _first_version_line(path, ["-version"])
    except BackendError as exc:
        return BackendInfo(key, name, path=path, error=str(exc))
    # "ffmpeg version n9.1 ..." / "ffprobe version n9.1 ..."
    version = _extract(r"version\s+(\S+)", line, line.split(" ")[-1] if line else "")
    version = version.rstrip(",")
    return BackendInfo(key, name, path=path, version=version, available=True)


def _detect_magick() -> BackendInfo:
    path = find_binary("magick", env_var="TRANSMUTE_MAGICK")
    converter = False
    if path is None:
        candidate = find_binary("convert", env_var="TRANSMUTE_MAGICK")
        if candidate is not None:
            try:
                line = _first_version_line(candidate, ["-version"])
            except BackendError:
                line = ""
            # ImageMagick 6 exposes a "convert" binary. Avoid picking up other
            # tools that happen to share the name.
            if "ImageMagick" in line:
                path = candidate
                converter = True
    if path is None:
        return BackendInfo("imagemagick", "ImageMagick", error="not found")
    try:
        line = _first_version_line(path, ["-version"])
    except BackendError as exc:
        return BackendInfo("imagemagick", "ImageMagick", path=path, error=str(exc))
    version = _extract(r"ImageMagick\s+(\S+)", line)
    if converter:
        # IM6 uses "convert" for conversions but has no "magick" dispatcher.
        version += " (convert)"
    return BackendInfo("imagemagick", "ImageMagick", path=path, version=version, available=True)


def _probe_magick_formats(binary: Path) -> frozenset[str] | None:
    try:
        proc = subprocess.run(
            [str(binary), "-list", "format"],
            capture_output=True,
            text=True,
            errors="replace",
            timeout=15,
            stdin=subprocess.DEVNULL,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    if proc.returncode != 0:
        return None
    # Example rows:
    #      PNG* rw-   Portable Network Graphics
    #      AVIF  rw+   AV1 Image File Format
    #      HEIC  r--   High Efficiency Image Format
    pattern = re.compile(r"^\s*([A-Za-z0-9_-]+)\*?\s+([r-][w-][+-])\s+")
    writable: set[str] = set()
    saw_any = False
    for line in (proc.stdout or "").splitlines():
        match = pattern.match(line)
        if not match:
            continue
        saw_any = True
        name, mode = match.groups()
        if len(mode) > 1 and mode[1] == "w":
            writable.add(name.upper())
    if not saw_any:
        return None
    return frozenset(writable)


def _detect_pandoc() -> BackendInfo:
    path = find_binary("pandoc", env_var="TRANSMUTE_PANDOC")
    if path is None:
        return BackendInfo("pandoc", "Pandoc", error="not found")
    try:
        line = _first_version_line(path, ["--version"])
    except BackendError as exc:
        return BackendInfo("pandoc", "Pandoc", path=path, error=str(exc))
    version = _extract(r"pandoc(?:\.exe)?\s+(\S+)", line, line)
    return BackendInfo("pandoc", "Pandoc", path=path, version=version, available=True)


_PDF_ENGINE_NAMES = {
    "typst": "Typst",
    "xelatex": "XeLaTeX",
    "lualatex": "LuaLaTeX",
    "pdflatex": "pdfLaTeX",
    "tectonic": "Tectonic",
    "wkhtmltopdf": "wkhtmltopdf",
    "weasyprint": "WeasyPrint",
    "prince": "Prince",
    "context": "ConTeXt",
}


def _detect_pdf_engine() -> BackendInfo:
    override = os.environ.get("TRANSMUTE_PDF_ENGINE")
    candidates: list[tuple[str, Path | None]] = []
    if override:
        name = Path(override).name
        if name not in _PDF_ENGINE_NAMES:
            name = "typst"
        candidates.append((name, find_binary(name, env_var="TRANSMUTE_PDF_ENGINE")))
    order = ["typst", "xelatex", "lualatex", "pdflatex", "tectonic", "wkhtmltopdf", "weasyprint", "prince", "context"]
    for name in order:
        if any(existing == name for existing, _ in candidates):
            continue
        candidates.append((name, find_binary(name)))
    for name, path in candidates:
        if path is None:
            continue
        try:
            line = _first_version_line(path, ["--version"])
        except BackendError as exc:
            return BackendInfo("pdf_engine", _PDF_ENGINE_NAMES.get(name, name), path=path, error=str(exc))
        version = ""
        if name == "typst":
            version = _extract(r"typst\s+(\S+)", line)
        elif name in ("xelatex", "lualatex", "pdflatex"):
            version = _extract(r"\(TeX Live\s+([^)]+)\)", line) or _extract(r"^(\S+\s+\S+)", line)
        elif name == "tectonic":
            version = _extract(r"Tectonic\s+([^\s]+)", line, line)
        elif name == "weasyprint":
            version = _extract(r"WeasyPrint\s+(\S+)", line, line)
        else:
            version = _extract(r"(\d+(?:\.\d+)+)", line)
        return BackendInfo(
            "pdf_engine",
            _PDF_ENGINE_NAMES.get(name, name),
            path=path,
            version=version,
            available=True,
        )
    return BackendInfo("pdf_engine", "PDF engine", error="none found")


def detect_backends(probe_imagemagick: bool = True) -> BackendSet:
    """Inspect the machine for the CLI tools Transmute relies on."""
    ffmpeg = _detect_ffmpeg_tool("ffmpeg", "FFmpeg", "ffmpeg", "TRANSMUTE_FFMPEG")
    ffprobe = _detect_ffmpeg_tool("ffprobe", "ffprobe", "ffprobe", "TRANSMUTE_FFPROBE")
    magick = _detect_magick()
    pandoc = _detect_pandoc()
    pdf_engine = _detect_pdf_engine()
    image_formats: frozenset[str] | None = None
    if magick.available and magick.path and probe_imagemagick:
        image_formats = _probe_magick_formats(magick.path)
    return BackendSet(
        ffmpeg=ffmpeg,
        ffprobe=ffprobe,
        magick=magick,
        pandoc=pandoc,
        pdf_engine=pdf_engine,
        image_write_formats=image_formats,
    )


# ---------------------------------------------------------------------------
# Output naming and progress helpers
# ---------------------------------------------------------------------------

def make_temp_path(output: Path) -> Path:
    """A short hidden staging file next to the final output."""
    return output.with_name(f".transmute-{uuid.uuid4().hex[:12]}{output.suffix}")


def path_key(path: Path) -> str:
    return os.path.normcase(os.path.abspath(str(path)))


def unique_output_path(
    dest_dir: Path,
    source_stem: str,
    target_id: str,
    reserved: set[str] | None = None,
) -> Path:
    """Return a non-clobbering output path, e.g. ``photo (1).webp``.

    ``reserved`` stores normalized path keys for files already planned in the
    same batch. The caller is responsible for adding the returned path to it.
    """
    extension = fmt.FORMATS[target_id].ext
    reserved = reserved or set()
    stem = source_stem.strip() or "converted"
    counter = 0
    while True:
        suffix = "" if counter == 0 else f" ({counter})"
        candidate = dest_dir / f"{stem}{suffix}.{extension}"
        if not candidate.exists() and path_key(candidate) not in reserved:
            return candidate
        counter += 1


def ffprobe_duration(ffprobe_path: Path | None, source: Path, timeout: float = 12.0) -> float | None:
    if ffprobe_path is None:
        return None
    try:
        proc = subprocess.run(
            [
                str(ffprobe_path),
                "-v",
                "error",
                "-show_entries",
                "format=duration",
                "-of",
                "default=noprint_wrappers=1:nokey=1",
                str(source),
            ],
            capture_output=True,
            text=True,
            errors="replace",
            timeout=timeout,
            stdin=subprocess.DEVNULL,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    if proc.returncode != 0:
        return None
    raw = (proc.stdout or "").strip().splitlines()
    if not raw:
        return None
    try:
        value = float(raw[0].strip())
    except ValueError:
        return None
    return value if value > 0.001 else None


# ---------------------------------------------------------------------------
# Command construction
# ---------------------------------------------------------------------------

_AUDIO_CODECS: dict[str, list[str]] = {
    "mp3": ["-c:a", "libmp3lame", "-b:a", "192k"],
    "wav": ["-c:a", "pcm_s16le"],
    "flac": ["-c:a", "flac", "-compression_level", "5"],
    "ogg": ["-c:a", "libvorbis", "-q:a", "5"],
    "opus": ["-c:a", "libopus", "-b:a", "128k"],
    "m4a": ["-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"],
    "aac": ["-c:a", "aac", "-b:a", "192k"],
    "wma": ["-c:a", "wmav2", "-b:a", "192k"],
    "aiff": ["-c:a", "pcm_s16be"],
}

_EVEN_DIMENSIONS = "scale=trunc(iw/2)*2:trunc(ih/2)*2"

_VIDEO_CODECS: dict[str, list[str]] = {
    "mp4": [
        "-c:v", "libx264", "-preset", "medium", "-crf", "22", "-pix_fmt", "yuv420p",
        "-vf", _EVEN_DIMENSIONS, "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart",
    ],
    "mkv": [
        "-c:v", "libx264", "-preset", "medium", "-crf", "22", "-pix_fmt", "yuv420p",
        "-vf", _EVEN_DIMENSIONS, "-c:a", "aac", "-b:a", "192k",
    ],
    "mov": [
        "-c:v", "libx264", "-preset", "medium", "-crf", "22", "-pix_fmt", "yuv420p",
        "-vf", _EVEN_DIMENSIONS, "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart",
    ],
    "webm": [
        "-c:v", "libvpx-vp9", "-b:v", "0", "-crf", "32", "-deadline", "good", "-cpu-used", "2",
        "-row-mt", "1", "-pix_fmt", "yuv420p", "-vf", _EVEN_DIMENSIONS,
        "-c:a", "libopus", "-b:a", "160k",
    ],
    "avi": [
        "-c:v", "mpeg4", "-q:v", "5", "-c:a", "libmp3lame", "-b:a", "192k",
    ],
}

_GIF_FILTER = (
    "fps=15,scale='min(960,iw)':-2:flags=lanczos,"
    "split[s0][s1];[s0]palettegen=max_colors=256:stats_mode=diff[p];"
    "[s1][p]paletteuse=dither=sierra2_4a"
)

_IMAGE_QUALITY = {"jpg": "92", "webp": "90", "avif": "62", "heic": "82"}


def _require(path: Path | None, name: str) -> Path:
    if path is None:
        raise BackendError(f"{name} is not installed or could not be found.")
    return path


def _magick_argv(job: ConversionJob, backends: BackendSet) -> list[str]:
    magick = _require(backends.magick.path if backends.magick.available else None, "ImageMagick")
    target = job.target
    # A scene selector keeps multi-frame inputs (GIF, TIFF, ICO) from writing
    # several numbered output files. When exporting *to* GIF, keep every frame.
    source_arg = str(job.source) if target == "gif" else f"{job.source}[0]"
    argv = [str(magick), source_arg, "-auto-orient"]
    if target == "jpg":
        # JPEG has no alpha channel; flatten transparency onto white.
        argv += ["-background", "#ffffff", "-alpha", "remove", "-alpha", "off"]
    if target in _IMAGE_QUALITY:
        argv += ["-quality", _IMAGE_QUALITY[target]]
    if target == "ico":
        argv += ["-define", "icon:auto-resize=256,128,64,48,32,16"]
    if target == "gif":
        argv += ["-layers", "Optimize"]
    argv.append(str(job.temp))
    return argv


def _ffmpeg_argv(job: ConversionJob, backends: BackendSet) -> list[str]:
    ffmpeg = _require(backends.ffmpeg.path if backends.ffmpeg.available else None, "FFmpeg")
    target = job.target
    argv = [
        str(ffmpeg), "-hide_banner", "-loglevel", "error", "-nostdin", "-y",
        "-progress", "pipe:1", "-i", str(job.source),
    ]
    if target in _AUDIO_CODECS:
        argv += ["-vn", *_AUDIO_CODECS[target]]
    elif target == "gif":
        argv += ["-map", "0:v:0", "-an", "-vf", _GIF_FILTER, "-loop", "0"]
    elif target in _VIDEO_CODECS:
        argv += ["-map", "0:v:0", "-map", "0:a:0?", *_VIDEO_CODECS[target]]
    else:
        raise BackendError(f"FFmpeg cannot convert to .{target}.")
    argv.append(str(job.temp))
    return argv


def _pandoc_argv(job: ConversionJob, backends: BackendSet) -> list[str]:
    pandoc = _require(backends.pandoc.path if backends.pandoc.available else None, "Pandoc")
    source = fmt.FORMATS[job.source_fmt]
    if source.category != fmt.DOCUMENT:
        raise BackendError(f"{job.source.name} is not a supported document type.")
    reader = fmt.conversion_reader(job.source_fmt)
    argv = [str(pandoc), str(job.source), "-f", reader, f"--resource-path={job.source.parent}"]
    if job.target == "pdf":
        if not backends.pdf_engine.available or backends.pdf_engine.path is None:
            raise BackendError("PDF export needs a Pandoc PDF engine (Typst, XeLaTeX, …).")
        argv += [
            "-o", str(job.temp), "-s",
            f"--pdf-engine={backends.pdf_engine.path}",
        ]
    else:
        writer = fmt.conversion_writer(job.target)
        argv += ["-t", writer, "-o", str(job.temp)]
        if job.target in ("html", "tex"):
            argv.append("-s")
        if job.target == "html":
            argv.append("--embed-resources")
        if job.target in ("md", "txt"):
            argv.append("--wrap=none")
    return argv


def build_command(job: ConversionJob, backends: BackendSet) -> CommandSpec:
    """Build the argv (never passed through a shell) for one conversion job."""
    source = fmt.FORMATS.get(job.source_fmt)
    if source is None:
        raise BackendError(f"Unsupported input file: {job.source.name}")
    if fmt.format_for_path(job.source) is None:
        raise BackendError(f"Unsupported input format: {job.source.suffix or 'no extension'}")

    if source.category == fmt.IMAGE:
        return CommandSpec(_magick_argv(job, backends), "imagemagick", "ImageMagick", "synthetic")
    if source.category in (fmt.AUDIO, fmt.VIDEO):
        return CommandSpec(_ffmpeg_argv(job, backends), "ffmpeg", "FFmpeg", "ffmpeg")
    if source.category == fmt.DOCUMENT:
        return CommandSpec(_pandoc_argv(job, backends), "pandoc", "Pandoc", "synthetic")
    raise BackendError(f"No converter available for {source.label}.")


# ---------------------------------------------------------------------------
# Error cleanup
# ---------------------------------------------------------------------------

def clean_error(stderr: str | bytes | None, exit_code: int | None = None, backend: str = "", max_chars: int = 520) -> str:
    """Turn noisy CLI stderr into a short, human-readable message."""
    if isinstance(stderr, bytes):
        stderr = stderr.decode("utf-8", errors="replace")
    text = ANSI_RE.sub("", stderr or "").replace("\r", "\n")
    noisy_prefixes = (
        "frame=", "fps=", "bitrate=", "total_size=", "out_time=", "out_time_us=", "out_time_ms=",
        "dup_frames=", "drop_frames=", "speed=", "progress=", "stream_00=", "size=",
    )
    lines: list[str] = []
    for raw in text.splitlines():
        line = raw.strip()
        if not line or line.startswith(noisy_prefixes):
            continue
        if line in ("Conversion failed!",):
            continue
        # Drop ffmpeg's generic trailing hints; the line above is the cause.
        if line.startswith("[") and " @ 0x" in line and len(lines) > 0 and lines[-1].startswith("["):
            # Keep the last message per component instead of flooding the toast.
            lines[-1] = line
            continue
        lines.append(line)
    # Prefer lines that look like actual errors when there are many warnings.
    if len(lines) > 5:
        important = [l for l in lines if re.search(r"error|unable|cannot|failed|invalid|unknown|denied|no such|not found|unsupported|could not|permission", l, re.I)]
        lines = (important or lines)[-4:]
    message = " · ".join(lines)
    if not message:
        if exit_code not in (None, 0):
            message = f"{backend or 'Converter'} exited with status {exit_code}."
        else:
            message = f"{backend or 'Converter'} could not complete the conversion."
    message = re.sub(r"\s+", " ", message).strip()
    if len(message) > max_chars:
        message = message[: max_chars - 1].rstrip() + "…"
    return message
