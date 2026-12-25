//! Job model, argv construction, output naming, error cleanup.
//! Port of the construction half of `transmute/backends.py`, with the
//! video-to-GIF quality fix: true two-pass palette (pass 1 `palettegen`
//! with `stats_mode=full`, pass 2 `paletteuse` with `diff_mode=rectangle`),
//! fps default `min(source, 30)`, width cap 1280 never upscaling.

use crate::discover::{run_capture, strip_ansi, BackendSet};
use crate::formats::{self, Category};
use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct BackendError(pub String);
impl fmt::Display for BackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}", self.0) }
}
impl std::error::Error for BackendError {}
fn err<T>(s: impl Into<String>) -> Result<T, BackendError> { Err(BackendError(s.into())) }

// ---------------------------------------------------------------- GIF options

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GifFps {
    Fixed(u32),
    /// min(source fps, 30); falls back to 24 when probing fails.
    Source,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GifWidth {
    Fixed(u32),
    /// Cap at 1280px, never upscale.
    Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GifOptions {
    pub fps: GifFps,
    pub width: GifWidth,
}
impl Default for GifOptions {
    fn default() -> Self { Self { fps: GifFps::Source, width: GifWidth::Source } }
}

impl GifOptions {
    /// Resolve to (fps filter value, width cap). `source_fps` is (num, den).
    pub fn resolve(&self, source_fps: Option<(u32, u32)>) -> (String, u32) {
        let fps = match self.fps {
            GifFps::Fixed(n) => n.to_string(),
            GifFps::Source => match source_fps {
                Some((num, den)) if den > 0 && num > 0 => {
                    if num > 30 * den { "30".to_string() }
                    else if den == 1 || num % den == 0 { (num / den).to_string() }
                    else { format!("{num}/{den}") }
                }
                _ => "24".to_string(),
            },
        };
        let width = match self.width { GifWidth::Fixed(w) => w, GifWidth::Source => 1280 };
        (fps, width)
    }
    fn needs_probe(&self) -> bool { self.fps == GifFps::Source }
}

// ---------------------------------------------------------------- job model

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProgressMode { Ffmpeg, Synthetic }

#[derive(Clone, Debug)]
pub struct ConversionJob {
    pub source: PathBuf,
    pub source_fmt: String,
    pub target: String,
    pub output: PathBuf,
    pub temp: PathBuf,
    pub gif: GifOptions,
}

impl ConversionJob {
    pub fn create(source: impl AsRef<Path>, target: impl Into<String>, output: impl AsRef<Path>) -> Self {
        let source = source.as_ref().to_path_buf();
        let output = output.as_ref().to_path_buf();
        let source_fmt = formats::format_for_path(&source).map(|f| f.id.to_string()).unwrap_or_default();
        let temp = make_temp_path(&output);
        Self { source, source_fmt, target: target.into(), output, temp, gif: GifOptions::default() }
    }
}

#[derive(Clone, Debug)]
pub struct CommandSpec {
    pub argv: Vec<String>,
    pub backend_key: String,
    pub backend_name: String,
    pub progress_mode: ProgressMode,
}

// ---------------------------------------------------------------- naming

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn make_temp_path(output: &Path) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut x = nanos ^ ((n + 1).wrapping_mul(0x9E3779B97F4A7C15)) ^ ((std::process::id() as u64) << 32);
    x ^= x >> 33; x = x.wrapping_mul(0xFF51AFD7ED558CCD); x ^= x >> 33;
    let suffix = output.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    output.with_file_name(format!(".transmute-{:012x}{suffix}", x & 0xFFFF_FFFF_FFFF))
}

pub fn palette_path(job: &ConversionJob) -> PathBuf {
    job.temp.with_extension("palette.png")
}

pub fn path_key(path: &Path) -> String {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for c in abs.components() {
        use std::path::Component::*;
        match c {
            CurDir => {}
            ParentDir => { out.pop(); }
            other => out.push(other.as_os_str()),
        }
    }
    out.to_string_lossy().to_string()
}

pub fn unique_output_path(dest_dir: &Path, source_stem: &str, target_id: &str, reserved: &HashSet<String>) -> PathBuf {
    let ext = formats::get_format(target_id).map(|f| f.ext()).unwrap_or(target_id);
    let stem = { let s = source_stem.trim(); if s.is_empty() { "converted" } else { s } };
    let mut counter = 0u32;
    loop {
        let suffix = if counter == 0 { String::new() } else { format!(" ({counter})") };
        let candidate = dest_dir.join(format!("{stem}{suffix}.{ext}"));
        if !candidate.exists() && !reserved.contains(&path_key(&candidate)) { return candidate; }
        counter += 1;
    }
}

// ---------------------------------------------------------------- ffprobe

pub fn ffprobe_duration(ffprobe: Option<&Path>, source: &Path) -> Option<f64> {
    let binary = ffprobe?;
    let src = source.to_string_lossy().to_string();
    let out = run_capture(binary, &["-v", "error", "-show_entries", "format=duration",
        "-of", "default=noprint_wrappers=1:nokey=1", &src], Duration::from_secs(12))?;
    if !out.status.success() { return None; }
    let text = String::from_utf8_lossy(&out.stdout);
    let v: f64 = text.lines().next()?.trim().parse().ok()?;
    (v > 0.001).then_some(v)
}

pub fn probe_source_fps(ffprobe: Option<&Path>, source: &Path) -> Option<(u32, u32)> {
    let binary = ffprobe?;
    let src = source.to_string_lossy().to_string();
    let out = run_capture(binary, &["-v", "error", "-select_streams", "v:0",
        "-show_entries", "stream=avg_frame_rate,r_frame_rate",
        "-of", "default=noprint_wrappers=1", &src], Duration::from_secs(12))?;
    if !out.status.success() { return None; }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut fallback: Option<(u32, u32)> = None;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("avg_frame_rate=") {
            if let Some(p) = parse_rate(v) { return Some(p); }
        } else if let Some(v) = line.strip_prefix("r_frame_rate=") {
            if let Some(p) = parse_rate(v) { fallback = Some(p); }
        }
    }
    fallback
}

fn parse_rate(v: &str) -> Option<(u32, u32)> {
    let (n, d) = v.trim().split_once('/')?;
    let (n, d) = (n.trim().parse().ok()?, d.trim().parse().ok()?);
    (d > 0 && n > 0).then_some((n, d))
}

// ---------------------------------------------------------------- argv builders

fn require<'a>(path: Option<&'a PathBuf>, name: &str) -> Result<&'a Path, BackendError> {
    path.map(|p| p.as_path()).ok_or_else(|| BackendError(format!("{name} is not installed or could not be found.")))
}

fn audio_codecs(target: &str) -> Option<Vec<&'static str>> {
    Some(match target {
        "mp3" => vec!["-c:a", "libmp3lame", "-b:a", "192k"],
        "wav" => vec!["-c:a", "pcm_s16le"],
        "flac" => vec!["-c:a", "flac", "-compression_level", "5"],
        "ogg" => vec!["-c:a", "libvorbis", "-q:a", "5"],
        "opus" => vec!["-c:a", "libopus", "-b:a", "128k"],
        "m4a" => vec!["-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"],
        "aac" => vec!["-c:a", "aac", "-b:a", "192k"],
        "wma" => vec!["-c:a", "wmav2", "-b:a", "192k"],
        "aiff" => vec!["-c:a", "pcm_s16be"],
        _ => return None,
    })
}

const EVEN_DIMENSIONS: &str = "scale=trunc(iw/2)*2:trunc(ih/2)*2";

fn video_codecs(target: &str) -> Option<Vec<&'static str>> {
    Some(match target {
        "mp4" => vec!["-c:v", "libx264", "-preset", "medium", "-crf", "22", "-pix_fmt", "yuv420p", "-vf", EVEN_DIMENSIONS, "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"],
        "mkv" => vec!["-c:v", "libx264", "-preset", "medium", "-crf", "22", "-pix_fmt", "yuv420p", "-vf", EVEN_DIMENSIONS, "-c:a", "aac", "-b:a", "192k"],
        "mov" => vec!["-c:v", "libx264", "-preset", "medium", "-crf", "22", "-pix_fmt", "yuv420p", "-vf", EVEN_DIMENSIONS, "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"],
        "webm" => vec!["-c:v", "libvpx-vp9", "-b:v", "0", "-crf", "32", "-deadline", "good", "-cpu-used", "2", "-row-mt", "1", "-pix_fmt", "yuv420p", "-vf", EVEN_DIMENSIONS, "-c:a", "libopus", "-b:a", "160k"],
        "avi" => vec!["-c:v", "mpeg4", "-q:v", "5", "-c:a", "libmp3lame", "-b:a", "192k"],
        _ => return None,
    })
}

fn ffmpeg_base(ffmpeg: &Path, source: &Path) -> Vec<String> {
    vec![ffmpeg.to_string_lossy().to_string(), "-hide_banner".into(), "-loglevel".into(), "error".into(),
         "-nostdin".into(), "-y".into(), "-progress".into(), "pipe:1".into(), "-i".into(),
         source.to_string_lossy().to_string()]
}

fn gif_steps(job: &ConversionJob, backends: &BackendSet, source_fps: Option<(u32, u32)>) -> Result<Vec<CommandSpec>, BackendError> {
    let ffmpeg = require(if backends.ffmpeg.available { backends.ffmpeg.path.as_ref() } else { None }, "FFmpeg")?.to_path_buf();
    let (fps, cap) = job.gif.resolve(source_fps);
    let pre = format!("fps={fps},scale='min({cap},iw)':-2:flags=lanczos,setsar=1");
    let palette = palette_path(job);
    let mut pass1 = ffmpeg_base(&ffmpeg, &job.source);
    pass1.push("-vf".into());
    pass1.push(format!("{pre},palettegen=max_colors=256:stats_mode=full:reserve_transparent=0"));
    pass1.push(palette.to_string_lossy().to_string());

    let pass2 = vec![ffmpeg.to_string_lossy().to_string(), "-hide_banner".into(), "-loglevel".into(), "error".into(),
        "-nostdin".into(), "-y".into(), "-progress".into(), "pipe:1".into(),
        "-i".into(), job.source.to_string_lossy().to_string(),
        "-i".into(), palette.to_string_lossy().to_string(),
        "-filter_complex".into(),
        format!("{pre}[x];[x][1:v]paletteuse=dither=sierra2_4a:diff_mode=rectangle[out]"),
        "-map".into(), "[out]".into(), "-an".into(), "-loop".into(), "0".into(),
        job.temp.to_string_lossy().to_string()];
    let spec = |argv: Vec<String>| CommandSpec { argv, backend_key: "ffmpeg".into(), backend_name: "FFmpeg".into(), progress_mode: ProgressMode::Ffmpeg };
    Ok(vec![spec(pass1), spec(pass2)])
}

fn magick_argv(job: &ConversionJob, backends: &BackendSet) -> Result<Vec<String>, BackendError> {
    let magick = require(if backends.magick.available { backends.magick.path.as_ref() } else { None }, "ImageMagick")?;
    let quality = match job.target.as_str() { "jpg" => Some("92"), "webp" => Some("90"), "avif" => Some("62"), "heic" => Some("82"), _ => None };
    let source_arg = if job.target == "gif" {
        job.source.to_string_lossy().to_string()
    } else { format!("{}[0]", job.source.to_string_lossy()) };
    let mut argv = vec![magick.to_string_lossy().to_string(), source_arg, "-auto-orient".into()];
    if job.target == "jpg" {
        argv.extend(["-background".into(), "#ffffff".into(), "-alpha".into(), "remove".into(), "-alpha".into(), "off".into()]);
    }
    if let Some(q) = quality { argv.extend(["-quality".into(), q.into()]); }
    if job.target == "ico" { argv.extend(["-define".into(), "icon:auto-resize=256,128,64,48,32,16".into()]); }
    if job.target == "gif" { argv.extend(["-layers".into(), "Optimize".into()]); }
    argv.push(job.temp.to_string_lossy().to_string());
    Ok(argv)
}

fn ffmpeg_argv(job: &ConversionJob, backends: &BackendSet) -> Result<Vec<String>, BackendError> {
    let ffmpeg = require(if backends.ffmpeg.available { backends.ffmpeg.path.as_ref() } else { None }, "FFmpeg")?.to_path_buf();
    let mut argv = ffmpeg_base(&ffmpeg, &job.source);
    if let Some(codecs) = audio_codecs(&job.target) {
        argv.push("-vn".into());
        argv.extend(codecs.iter().map(|s| s.to_string()));
    } else if let Some(codecs) = video_codecs(&job.target) {
        argv.extend(["-map".into(), "0:v:0".into(), "-map".into(), "0:a:0?".into()]);
        argv.extend(codecs.iter().map(|s| s.to_string()));
    } else {
        return err(format!("FFmpeg cannot convert to .{}", job.target));
    }
    argv.push(job.temp.to_string_lossy().to_string());
    Ok(argv)
}

fn pandoc_argv(job: &ConversionJob, backends: &BackendSet) -> Result<Vec<String>, BackendError> {
    let pandoc = require(if backends.pandoc.available { backends.pandoc.path.as_ref() } else { None }, "Pandoc")?;
    let source = formats::get_format(&job.source_fmt).ok_or_else(|| BackendError(format!("{} is not a supported document type.", job.source.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default())))?;
    if source.category != Category::Document {
        return err(format!("{} is not a supported document type.", job.source.display()));
    }
    let reader = formats::conversion_reader(&job.source_fmt)
        .ok_or_else(|| BackendError(format!("{} is not a supported document type.", job.source.display())))?;
    let parent = job.source.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let mut argv = vec![pandoc.to_string_lossy().to_string(), job.source.to_string_lossy().to_string(),
        "-f".into(), reader.into(), format!("--resource-path={parent}")];
    if job.target == "pdf" {
        if !backends.pdf_engine.available || backends.pdf_engine.path.is_none() {
            return err("PDF export needs a Pandoc PDF engine (Typst, XeLaTeX, …).");
        }
        argv.extend(["-o".into(), job.temp.to_string_lossy().to_string(), "-s".into(),
            format!("--pdf-engine={}", backends.pdf_engine.path.as_ref().unwrap().display())]);
    } else {
        let writer = formats::conversion_writer(&job.target)
            .ok_or_else(|| BackendError(format!("Pandoc cannot convert to .{}", job.target)))?;
        argv.extend(["-t".into(), writer.into(), "-o".into(), job.temp.to_string_lossy().to_string()]);
        if job.target == "html" || job.target == "tex" { argv.push("-s".into()); }
        if job.target == "html" { argv.push("--embed-resources".into()); }
        if job.target == "md" || job.target == "txt" { argv.push("--wrap=none".into()); }
    }
    Ok(argv)
}

/// Build the argv step(s) for one job. Video→GIF is two steps (palettegen,
/// paletteuse); everything else is a single step. Probes source fps via
/// ffprobe when the GIF fps option needs it.
pub fn build_commands(job: &ConversionJob, backends: &BackendSet) -> Result<Vec<CommandSpec>, BackendError> {
    build_commands_with(job, backends, None, true)
}

pub fn build_commands_with(job: &ConversionJob, backends: &BackendSet, source_fps: Option<(u32, u32)>, probe: bool) -> Result<Vec<CommandSpec>, BackendError> {
    let Some(source) = formats::get_format(&job.source_fmt) else {
        return err(format!("Unsupported input file: {}", job.source.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()));
    };
    if formats::format_for_path(&job.source).is_none() {
        let suffix = job.source.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_else(|| "no extension".to_string());
        return err(format!("Unsupported input format: {suffix}"));
    }
    let spec = |argv: Vec<String>, key: &str, name: &str, mode: ProgressMode| {
        Ok(CommandSpec { argv, backend_key: key.into(), backend_name: name.into(), progress_mode: mode })
    };
    match source.category {
        Category::Image => Ok(vec![spec(magick_argv(job, backends)?, "imagemagick", "ImageMagick", ProgressMode::Synthetic)?]),
        Category::Audio => Ok(vec![spec(ffmpeg_argv(job, backends)?, "ffmpeg", "FFmpeg", ProgressMode::Ffmpeg)?]),
        Category::Video => {
            if job.target == "gif" {
                let fps = if probe && job.gif.needs_probe() {
                    let ffprobe = if backends.ffprobe.available { backends.ffprobe.path.as_deref() } else { None };
                    probe_source_fps(ffprobe, &job.source)
                } else { source_fps };
                gif_steps(job, backends, fps)
            } else {
                Ok(vec![spec(ffmpeg_argv(job, backends)?, "ffmpeg", "FFmpeg", ProgressMode::Ffmpeg)?])
            }
        }
        Category::Document => Ok(vec![spec(pandoc_argv(job, backends)?, "pandoc", "Pandoc", ProgressMode::Synthetic)?]),
    }
}

// ---------------------------------------------------------------- error cleanup

const NOISY_PREFIXES: &[&str] = &["frame=", "fps=", "bitrate=", "total_size=", "out_time=", "out_time_us=", "out_time_ms=", "dup_frames=", "drop_frames=", "speed=", "progress=", "stream_00=", "size="];

fn is_important(line: &str) -> bool {
    let l = line.to_ascii_lowercase();
    ["error", "unable", "cannot", "failed", "invalid", "unknown", "denied", "no such", "not found", "unsupported", "could not", "permission"]
        .iter().any(|k| l.contains(k))
}

pub fn clean_error(stderr: &str, exit_code: Option<i32>, backend: &str) -> String {
    clean_error_max(stderr, exit_code, backend, 520)
}

pub fn clean_error_max(stderr: &str, exit_code: Option<i32>, backend: &str, max_chars: usize) -> String {
    let text = strip_ansi(stderr).replace('\r', "\n");
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || NOISY_PREFIXES.iter().any(|p| line.starts_with(p)) { continue; }
        if line == "Conversion failed!" { continue; }
        if line.starts_with('[') && line.contains(" @ 0x") {
            if let Some(last) = lines.last_mut() {
                if last.starts_with('[') { *last = line.to_string(); continue; }
            }
        }
        lines.push(line.to_string());
    }
    if lines.len() > 5 {
        let important: Vec<String> = lines.iter().filter(|l| is_important(l)).cloned().collect();
        let chosen = if important.is_empty() { lines } else { important };
        lines = chosen[chosen.len().saturating_sub(4)..].to_vec();
    }
    let mut message = lines.join(" · ");
    if message.is_empty() {
        let name = if backend.is_empty() { "Converter" } else { backend };
        message = match exit_code {
            Some(code) if code != 0 => format!("{name} exited with status {code}."),
            _ => format!("{name} could not complete the conversion."),
        };
    }
    let message: String = message.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = message.chars().count();
    if count > max_chars && max_chars > 0 {
        let cut: String = message.chars().take(max_chars - 1).collect();
        format!("{}…", cut.trim_end())
    } else { message }
}
