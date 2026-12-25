//! AI image upscaling with Real-ESRGAN (`realesrgan-ncnn-vulkan`), the same
//! family of models the GNOME "Upscaler" app uses. This is genuine
//! neural-network super-resolution that synthesises new detail, not a resize
//! filter. The network always works at 4×; 2× and 3× results are produced by
//! downsampling the 4× output with Lanczos, which is how Real-ESRGAN's own
//! `outscale` option works and gives a cleaner image than a native 2× pass.

use crate::commands::{clean_error, make_temp_path};
use crate::discover::{find_binary, home_dir, run_capture, BackendSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

pub const UPSCALER_BINARY: &str = "realesrgan-ncnn-vulkan";
pub const UPSCALER_URL: &str =
    "https://github.com/xinntao/Real-ESRGAN/releases/download/v0.2.5.0/realesrgan-ncnn-vulkan-20220424-ubuntu.zip";
const REQUIRED_MODEL: &str = "realesrgan-x4plus";
/// Largest intermediate (4×) image we will attempt, in pixels (16384²).
pub const MAX_INTERMEDIATE_PIXELS: u64 = 268_435_456;
/// Tile sizes tried in order. Small tiles keep integrated GPUs from hitting the
/// driver's watchdog (device-lost errors); a failed attempt retries smaller.
const TILE_SIZES: [u32; 3] = [100, 64, 32];
/// Target id for animated GIF output (every frame is upscaled).
pub const GIF_TARGET: &str = "gif";
/// Refuse animated GIFs with more frames than this.
pub const MAX_GIF_FRAMES: usize = 1500;
/// Refuse animated GIFs whose total output would exceed this many pixels.
const MAX_GIF_TOTAL_PIXELS: u64 = 1_500_000_000;

pub const UPSCALE_SCALES: [u32; 3] = [2, 3, 4];
pub const UPSCALE_TARGETS: [&str; 3] = ["png", "jpg", "webp"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpscaleModel {
    /// General purpose model for photographs and real-world images.
    Photo,
    /// Tuned for illustrations, anime, and flat digital artwork.
    Art,
}

impl UpscaleModel {
    pub const ALL: [UpscaleModel; 2] = [UpscaleModel::Photo, UpscaleModel::Art];
    pub fn ncnn_name(self) -> &'static str {
        match self {
            UpscaleModel::Photo => "realesrgan-x4plus",
            UpscaleModel::Art => "realesrgan-x4plus-anime",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            UpscaleModel::Photo => "Photo",
            UpscaleModel::Art => "Digital art",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            UpscaleModel::Photo => "Best for photographs and real-world images",
            UpscaleModel::Art => "Best for illustrations, anime and flat artwork",
        }
    }
}

/// A located Real-ESRGAN installation.
#[derive(Clone, Debug)]
pub struct UpscaleEngine {
    pub binary: PathBuf,
    pub models_dir: PathBuf,
}

fn has_models(dir: &Path) -> bool {
    dir.join(format!("{REQUIRED_MODEL}.param")).is_file() && dir.join(format!("{REQUIRED_MODEL}.bin")).is_file()
}

pub fn portable_upscaler_dir() -> PathBuf {
    home_dir().join(".local/share/transmute/backends/opt/realesrgan")
}

/// Find the binary and its models. Override with `TRANSMUTE_UPSCALER` and
/// `TRANSMUTE_UPSCALER_MODELS`.
pub fn detect_upscaler() -> Option<UpscaleEngine> {
    let binary = find_binary(UPSCALER_BINARY, Some("TRANSMUTE_UPSCALER"))?;
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(d) = std::env::var("TRANSMUTE_UPSCALER_MODELS") {
        if !d.is_empty() { candidates.push(PathBuf::from(d)); }
    }
    if let Some(parent) = binary.parent() { candidates.push(parent.join("models")); }
    candidates.push(portable_upscaler_dir().join("models"));
    candidates.push(home_dir().join(".local/share/transmute/models"));
    candidates.push(PathBuf::from("/usr/share/realesrgan-ncnn-vulkan/models"));
    candidates.push(PathBuf::from("/usr/share/realesrgan/models"));
    let models_dir = candidates.into_iter().find(|d| has_models(d))?;
    Some(UpscaleEngine { binary, models_dir })
}

#[derive(Clone, Debug)]
pub struct UpscaleJob {
    pub source: PathBuf,
    pub model: UpscaleModel,
    /// 2, 3 or 4.
    pub scale: u32,
    /// "png", "jpg" or "webp".
    pub target: String,
    pub output: PathBuf,
}

#[derive(Clone, Debug)]
pub enum UpscaleEvent {
    Stage(String),
    Progress(f64),
    Finished { success: bool, output: Option<PathBuf>, error: String, cancelled: bool, duration_ms: u64 },
}

pub fn output_dimensions(width: u32, height: u32, scale: u32) -> (u32, u32) {
    (width.saturating_mul(scale), height.saturating_mul(scale))
}

pub fn unique_upscale_output(dest_dir: &Path, source_stem: &str, scale: u32, ext: &str) -> PathBuf {
    let stem = { let s = source_stem.trim(); if s.is_empty() { "image" } else { s } };
    let mut counter = 0u32;
    loop {
        let suffix = if counter == 0 { String::new() } else { format!(" ({counter})") };
        let candidate = dest_dir.join(format!("{stem}-upscaled-{scale}x{suffix}.{ext}"));
        if !candidate.exists() { return candidate; }
        counter += 1;
    }
}

/// Pixel size of an image (first frame, EXIF-orientation applied) via ImageMagick,
/// falling back to ffprobe.
pub fn probe_image_size(backends: &BackendSet, path: &Path) -> Option<(u32, u32)> {
    let src = path.to_string_lossy().to_string();
    if backends.magick.available {
        if let Some(magick) = backends.magick.path.as_deref() {
            let arg = format!("{src}[0]");
            if let Some(out) = run_capture(magick, &[&arg, "-auto-orient", "-format", "%w %h", "info:"], Duration::from_secs(30)) {
                if out.status.success() {
                    let text = String::from_utf8_lossy(&out.stdout).to_string();
                    let mut it = text.split_whitespace();
                    if let (Some(w), Some(h)) = (it.next().and_then(|v| v.parse().ok()), it.next().and_then(|v| v.parse().ok())) {
                        return Some((w, h));
                    }
                }
            }
        }
    }
    if backends.ffprobe.available {
        if let Some(ffprobe) = backends.ffprobe.path.as_deref() {
            let out = run_capture(ffprobe, &["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height", "-of", "csv=p=0:s=x", &src], Duration::from_secs(15))?;
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout).to_string();
                let (w, h) = text.lines().next()?.trim().split_once('x')?;
                return Some((w.parse().ok()?, h.parse().ok()?));
            }
        }
    }
    None
}

/// Number of frames in a GIF (1 for a still image), via ffprobe.
pub fn probe_gif_frames(backends: &BackendSet, path: &Path) -> Option<u32> {
    let ffprobe = if backends.ffprobe.available { backends.ffprobe.path.as_deref()? } else { return None };
    let src = path.to_string_lossy().to_string();
    let out = run_capture(ffprobe, &["-v", "error", "-count_packets", "-select_streams", "v:0", "-show_entries", "stream=nb_read_packets", "-of", "csv=p=0", &src], Duration::from_secs(60))?;
    if !out.status.success() { return None; }
    String::from_utf8_lossy(&out.stdout).lines().next()?.trim().trim_end_matches(',').parse().ok()
}

/// True for a `.gif` with more than one frame.
pub fn is_animated_gif(backends: &BackendSet, path: &Path) -> bool {
    let is_gif = path.extension().map(|e| e.to_string_lossy().eq_ignore_ascii_case("gif")).unwrap_or(false);
    is_gif && probe_gif_frames(backends, path).map(|n| n > 1).unwrap_or(false)
}

fn probe_frame_durations(backends: &BackendSet, path: &Path) -> Vec<f64> {
    let Some(ffprobe) = (if backends.ffprobe.available { backends.ffprobe.path.as_deref() } else { None }) else { return Vec::new() };
    let src = path.to_string_lossy().to_string();
    let Some(out) = run_capture(ffprobe, &["-v", "error", "-select_streams", "v:0", "-show_entries", "frame=duration_time,pkt_duration_time", "-of", "csv=p=0", &src], Duration::from_secs(60)) else { return Vec::new() };
    if !out.status.success() { return Vec::new(); }
    // Newer FFmpeg reports `duration_time`, older ones `pkt_duration_time`; take whichever parses.
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.split(',').find_map(|f| f.trim().parse::<f64>().ok()).unwrap_or(0.1))
        .collect()
}

fn count_files(dir: &Path) -> usize {
    std::fs::read_dir(dir).map(|rd| rd.flatten().filter(|e| e.path().extension().map(|x| x == "png").unwrap_or(false)).count()).unwrap_or(0)
}

// ---------------------------------------------------------------- process helper

struct ChildResult {
    status: Option<ExitStatus>,
    cancelled: bool,
    spawn_error: Option<String>,
    /// Everything the process wrote to stderr (split on CR/LF), non-empty lines.
    lines: Vec<String>,
}

/// Run a command, feeding each stderr line (split on `\r` or `\n`) to `on_line`.
/// If `on_line` returns `false` the process is killed. Honors `cancel`.
fn run_child(mut cmd: Command, cancel: &AtomicBool, mut on_line: impl FnMut(&str) -> bool) -> ChildResult {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return ChildResult { status: None, cancelled: false, spawn_error: Some(e.to_string()), lines: Vec::new() },
    };
    let (line_tx, line_rx) = channel::<String>();
    let reader = child.stderr.take().map(|mut stderr| {
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            let mut pending: Vec<u8> = Vec::new();
            loop {
                match stderr.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        for &b in &buf[..n] {
                            if b == b'\n' || b == b'\r' {
                                if !pending.is_empty() {
                                    let _ = line_tx.send(String::from_utf8_lossy(&pending).trim().to_string());
                                    pending.clear();
                                }
                            } else { pending.push(b); }
                        }
                    }
                }
            }
            if !pending.is_empty() { let _ = line_tx.send(String::from_utf8_lossy(&pending).trim().to_string()); }
        })
    });

    let mut lines: Vec<String> = Vec::new();
    let mut cancelled = false;
    let mut status = None;
    let mut handle = |line: String, child: &mut std::process::Child, lines: &mut Vec<String>| {
        if line.is_empty() { return; }
        let keep_going = on_line(&line);
        lines.push(line);
        if !keep_going { let _ = child.kill(); }
    };
    loop {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            let _ = child.kill();
            break;
        }
        while let Ok(line) = line_rx.try_recv() { handle(line, &mut child, &mut lines); }
        match child.try_wait() {
            Ok(Some(s)) => { status = Some(s); break; }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => { status = child.wait().ok(); break; }
        }
    }
    if cancelled || status.is_none() { status = child.wait().ok(); }
    if let Some(r) = reader { let _ = r.join(); }
    while let Ok(line) = line_rx.try_recv() { handle(line, &mut child, &mut lines); }
    ChildResult { status, cancelled, spawn_error: None, lines }
}

fn parse_percent(line: &str) -> Option<f64> {
    let v: f64 = line.trim().strip_suffix('%')?.trim().parse().ok()?;
    Some((v / 100.0).clamp(0.0, 1.0))
}

fn is_gpu_failure(line: &str) -> bool {
    let l = line.to_ascii_lowercase();
    l.starts_with("vk") && l.contains("failed")
}

fn friendly_engine_error(lines: &[String], code: Option<i32>) -> String {
    let joined = lines.join("\n").to_ascii_lowercase();
    if joined.contains("invalid gpu device") || joined.contains("vkcreateinstance failed") || joined.contains("no vulkan") {
        return "No Vulkan-capable GPU was found, so the AI upscaler can't run. Install your GPU's Vulkan driver (e.g. vulkan-radeon, vulkan-intel or nvidia-utils).".into();
    }
    if lines.iter().any(|l| is_gpu_failure(l)) {
        return "The GPU stopped responding while upscaling. Try a smaller image or a lower scale.".into();
    }
    let relevant: Vec<String> = lines.iter().filter(|l| parse_percent(l).is_none() && !l.starts_with('[')).cloned().collect();
    clean_error(&relevant.join("\n"), code, "Real-ESRGAN")
}

// ---------------------------------------------------------------- pipeline

struct Progress<'a> {
    tx: &'a Sender<UpscaleEvent>,
    last: f64,
}
impl Progress<'_> {
    fn set(&mut self, f: f64) {
        let f = f.clamp(0.0, 1.0);
        if f > self.last + 0.002 || (f >= 1.0 && self.last < 1.0) {
            self.last = f;
            let _ = self.tx.send(UpscaleEvent::Progress(f));
        }
    }
    fn stage(&self, text: &str) { let _ = self.tx.send(UpscaleEvent::Stage(text.to_string())); }
}

enum Fail {
    Cancelled,
    Error(String),
}

fn path_str(p: &Path) -> String { p.to_string_lossy().to_string() }

fn magick_path(backends: &BackendSet) -> Option<&Path> {
    if backends.magick.available { backends.magick.path.as_deref() } else { None }
}

fn ffmpeg_path(backends: &BackendSet) -> Option<&Path> {
    if backends.ffmpeg.available { backends.ffmpeg.path.as_deref() } else { None }
}

/// Animated GIF: split into frames, upscale each with the network, then rebuild
/// a GIF with a fresh optimised palette and the original per-frame timing.
fn run_gif_pipeline(engine: &UpscaleEngine, backends: &BackendSet, job: &UpscaleJob, work: &Path, cancel: &AtomicBool, progress: &mut Progress) -> Result<PathBuf, Fail> {
    let Some(ffmpeg) = ffmpeg_path(backends) else {
        return Err(Fail::Error("FFmpeg is needed to upscale animated GIFs.".into()));
    };
    let frames_in = work.join("in");
    let frames_out = work.join("out");
    for d in [&frames_in, &frames_out] {
        std::fs::create_dir_all(d).map_err(|e| Fail::Error(format!("Could not create a working folder: {e}")))?;
    }

    // 1. Split into full-composite PNG frames (no frame dropping/duplication).
    progress.stage("Reading GIF frames…");
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"]).arg(&job.source)
        .args(["-fps_mode", "passthrough"]).arg(frames_in.join("%05d.png"));
    let r = run_child(cmd, cancel, |_| true);
    if r.cancelled { return Err(Fail::Cancelled); }
    if let Some(e) = r.spawn_error { return Err(Fail::Error(format!("Could not start FFmpeg: {e}"))); }
    if !r.status.map(|s| s.success()).unwrap_or(false) {
        return Err(Fail::Error(clean_error(&r.lines.join("\n"), r.status.and_then(|s| s.code()), "FFmpeg")));
    }
    let total = count_files(&frames_in);
    if total == 0 { return Err(Fail::Error("No frames could be read from this GIF.".into())); }
    if total > MAX_GIF_FRAMES {
        return Err(Fail::Error(format!("This GIF has {total} frames; the limit is {MAX_GIF_FRAMES}.")));
    }
    let first = frames_in.join("00001.png");
    if let Some((w, h)) = probe_image_size(backends, &first) {
        if (w as u64) * (h as u64) * 16 > MAX_INTERMEDIATE_PIXELS {
            return Err(Fail::Error(format!("This GIF ({w}×{h}) is too large to upscale.")));
        }
        let out_pixels = (w as u64) * (h as u64) * (job.scale as u64) * (job.scale as u64) * total as u64;
        if out_pixels > MAX_GIF_TOTAL_PIXELS {
            return Err(Fail::Error(format!(
                "Upscaling {total} frames of {w}×{h} by {}× would create an enormous GIF. Try a lower scale.", job.scale
            )));
        }
    }
    let mut durations = probe_frame_durations(backends, &job.source);
    durations.resize(total, 0.1);
    for d in durations.iter_mut() { if !(*d >= 0.02) { *d = 0.1; } }
    progress.set(0.04);

    // 2. Upscale every frame, retrying with smaller tiles on GPU trouble.
    let mut ok = false;
    let mut last_error = String::new();
    for (attempt, tile) in TILE_SIZES.iter().enumerate() {
        let _ = std::fs::remove_dir_all(&frames_out);
        std::fs::create_dir_all(&frames_out).map_err(|e| Fail::Error(e.to_string()))?;
        progress.stage(&format!("Upscaling {total} frames with AI…"));
        if attempt > 0 { progress.stage("Retrying with smaller tiles…"); }
        let mut cmd = Command::new(&engine.binary);
        cmd.arg("-i").arg(&frames_in).arg("-o").arg(&frames_out)
            .arg("-n").arg(job.model.ncnn_name()).arg("-m").arg(&engine.models_dir)
            .args(["-s", "4", "-f", "png", "-t", &tile.to_string()]);
        let mut gpu_failed = false;
        let out_dir = frames_out.clone();
        let r = run_child(cmd, cancel, |line| {
            if is_gpu_failure(line) { gpu_failed = true; return false; }
            if let Some(p) = parse_percent(line) {
                let done = count_files(&out_dir) as f64;
                progress.set(0.05 + 0.80 * ((done + p) / total as f64).min(1.0));
            }
            true
        });
        if r.cancelled { return Err(Fail::Cancelled); }
        if let Some(e) = r.spawn_error { return Err(Fail::Error(format!("Could not start the AI upscaler: {e}"))); }
        let exit_ok = r.status.map(|s| s.success()).unwrap_or(false);
        if exit_ok && !gpu_failed && count_files(&frames_out) == total {
            ok = true;
            break;
        }
        last_error = friendly_engine_error(&r.lines, r.status.and_then(|s| s.code()));
        if !gpu_failed && !exit_ok { break; }
    }
    if !ok {
        return Err(Fail::Error(if last_error.is_empty() { "The AI upscaler did not finish every frame.".into() } else { last_error }));
    }
    progress.set(0.86);

    // 3. Rebuild the GIF: concat list keeps the original frame durations.
    progress.stage("Building the GIF…");
    let list = work.join("frames.txt");
    let esc = |p: &Path| path_str(p).replace('\'', "'\\''");
    let mut text = String::new();
    for i in 0..total {
        let f = frames_out.join(format!("{:05}.png", i + 1));
        text.push_str(&format!("file '{}'\nduration {:.4}\n", esc(&f), durations[i]));
    }
    // The concat demuxer needs the last file repeated for its duration to apply.
    text.push_str(&format!("file '{}'\n", esc(&frames_out.join(format!("{:05}.png", total)))));
    std::fs::write(&list, text).map_err(|e| Fail::Error(format!("Could not write the frame list: {e}")))?;

    let pre = if job.scale != 4 {
        format!("scale=trunc(iw*{s}/4):trunc(ih*{s}/4):flags=lanczos,", s = job.scale)
    } else { String::new() };
    let palette = work.join("palette.png");
    let final_path = work.join("final.gif");
    let base = |cmd: &mut Command| {
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-f", "concat", "-safe", "0", "-i"]).arg(&list);
    };
    let mut cmd = Command::new(ffmpeg);
    base(&mut cmd);
    cmd.args(["-vf", &format!("{pre}setsar=1,palettegen=max_colors=256:stats_mode=full")]).arg(&palette);
    let r = run_child(cmd, cancel, |_| true);
    if r.cancelled { return Err(Fail::Cancelled); }
    if !r.status.map(|s| s.success()).unwrap_or(false) || !palette.is_file() {
        return Err(Fail::Error(clean_error(&r.lines.join("\n"), r.status.and_then(|s| s.code()), "FFmpeg")));
    }
    progress.set(0.92);
    let mut cmd = Command::new(ffmpeg);
    base(&mut cmd);
    cmd.arg("-i").arg(&palette)
        .args(["-filter_complex", &format!("[0:v]{pre}setsar=1[x];[x][1:v]paletteuse=dither=sierra2_4a:diff_mode=rectangle[out]")])
        .args(["-map", "[out]", "-fps_mode", "vfr", "-frames:v", &total.to_string(), "-loop", "0"]).arg(&final_path);
    let r = run_child(cmd, cancel, |_| true);
    if r.cancelled { return Err(Fail::Cancelled); }
    if !r.status.map(|s| s.success()).unwrap_or(false) || !final_path.is_file() {
        return Err(Fail::Error(clean_error(&r.lines.join("\n"), r.status.and_then(|s| s.code()), "FFmpeg")));
    }
    progress.set(0.99);
    Ok(final_path)
}

fn run_pipeline(engine: &UpscaleEngine, backends: &BackendSet, job: &UpscaleJob, work: &Path, cancel: &AtomicBool, progress: &mut Progress) -> Result<PathBuf, Fail> {
    if !job.source.is_file() { return Err(Fail::Error("Source file no longer exists.".into())); }
    if !UPSCALE_SCALES.contains(&job.scale) { return Err(Fail::Error(format!("Unsupported scale {}×.", job.scale))); }
    if job.target != GIF_TARGET && !UPSCALE_TARGETS.contains(&job.target.as_str()) { return Err(Fail::Error(format!("Unsupported output format .{}", job.target))); }
    if job.target == GIF_TARGET {
        return run_gif_pipeline(engine, backends, job, work, cancel, progress);
    }
    if let Some((w, h)) = probe_image_size(backends, &job.source) {
        if (w as u64) * (h as u64) * 16 > MAX_INTERMEDIATE_PIXELS {
            return Err(Fail::Error(format!(
                "This image ({w}×{h}) is too large to upscale. The AI model works at 4× internally, which would exceed the {}-megapixel limit.",
                MAX_INTERMEDIATE_PIXELS / 1_000_000
            )));
        }
    }

    // 1. Normalise the input to an 8-bit PNG (handles AVIF/HEIC/TIFF/BMP/SVG/GIF,
    //    EXIF rotation and 16-bit sources).
    progress.stage("Preparing image…");
    let input = work.join("input.png");
    let ext = job.source.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let direct_ok = matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp");
    let engine_input: PathBuf = if let Some(magick) = magick_path(backends) {
        let mut cmd = Command::new(magick);
        cmd.arg(format!("{}[0]", path_str(&job.source))).args(["-auto-orient", "-depth", "8"]).arg(&input);
        let r = run_child(cmd, cancel, |_| true);
        if r.cancelled { return Err(Fail::Cancelled); }
        if let Some(e) = r.spawn_error { return Err(Fail::Error(format!("Could not start ImageMagick: {e}"))); }
        if !r.status.map(|s| s.success()).unwrap_or(false) || !input.is_file() {
            return Err(Fail::Error(clean_error(&r.lines.join("\n"), r.status.and_then(|s| s.code()), "ImageMagick")));
        }
        input.clone()
    } else if direct_ok {
        job.source.clone()
    } else {
        return Err(Fail::Error(format!("ImageMagick is needed to open .{ext} images for upscaling.")));
    };
    progress.set(0.03);

    // 2. Neural upscale at 4×, retrying with smaller tiles if the GPU chokes.
    progress.stage("Upscaling with AI…");
    let upscaled = work.join("upscaled.png");
    let mut last_error = String::new();
    let mut ok = false;
    for (attempt, tile) in TILE_SIZES.iter().enumerate() {
        let _ = std::fs::remove_file(&upscaled);
        let mut cmd = Command::new(&engine.binary);
        cmd.arg("-i").arg(&engine_input).arg("-o").arg(&upscaled)
            .arg("-n").arg(job.model.ncnn_name())
            .arg("-m").arg(&engine.models_dir)
            .args(["-s", "4", "-f", "png", "-t", &tile.to_string()]);
        if attempt > 0 { progress.stage("Retrying with smaller tiles…"); }
        let mut gpu_failed = false;
        let r = run_child(cmd, cancel, |line| {
            if let Some(p) = parse_percent(line) { progress.set(0.04 + 0.86 * p); return true; }
            if is_gpu_failure(line) { gpu_failed = true; return false; }
            true
        });
        if r.cancelled { return Err(Fail::Cancelled); }
        if let Some(e) = r.spawn_error { return Err(Fail::Error(format!("Could not start the AI upscaler: {e}"))); }
        let exit_ok = r.status.map(|s| s.success()).unwrap_or(false);
        if exit_ok && !gpu_failed && std::fs::metadata(&upscaled).map(|m| m.len() > 0).unwrap_or(false) {
            ok = true;
            break;
        }
        last_error = friendly_engine_error(&r.lines, r.status.and_then(|s| s.code()));
        if !gpu_failed && attempt == 0 && !exit_ok {
            // A hard failure that isn't GPU-related (bad model, no device): retrying won't help.
            break;
        }
    }
    if !ok {
        return Err(Fail::Error(if last_error.is_empty() { "The AI upscaler produced no output.".into() } else { last_error }));
    }
    progress.set(0.91);

    // 3. Resize to the requested scale / encode the requested format.
    if job.scale == 4 && job.target == "png" {
        return Ok(upscaled);
    }
    progress.stage("Saving…");
    let Some(magick) = magick_path(backends) else {
        return Err(Fail::Error("ImageMagick is needed to save 2×/3× results or JPG/WebP output.".into()));
    };
    let final_path = work.join(format!("final.{}", job.target));
    let mut cmd = Command::new(magick);
    cmd.arg(&upscaled);
    if job.scale != 4 {
        cmd.args(["-filter", "Lanczos", "-resize", &format!("{}%", job.scale * 25)]);
    }
    match job.target.as_str() {
        "jpg" => { cmd.args(["-background", "#ffffff", "-alpha", "remove", "-alpha", "off", "-quality", "95", "-sampling-factor", "4:4:4"]); }
        "webp" => { cmd.args(["-quality", "95"]); }
        _ => {}
    }
    cmd.arg(&final_path);
    let r = run_child(cmd, cancel, |_| true);
    if r.cancelled { return Err(Fail::Cancelled); }
    if let Some(e) = r.spawn_error { return Err(Fail::Error(format!("Could not start ImageMagick: {e}"))); }
    if !r.status.map(|s| s.success()).unwrap_or(false) || !final_path.is_file() {
        return Err(Fail::Error(clean_error(&r.lines.join("\n"), r.status.and_then(|s| s.code()), "ImageMagick")));
    }
    Ok(final_path)
}

/// Run one upscale job on the current thread, reporting through `tx`.
pub fn run_upscale(engine: &UpscaleEngine, backends: &BackendSet, job: &UpscaleJob, cancel: &AtomicBool, tx: &Sender<UpscaleEvent>) {
    let started = Instant::now();
    let finish = |success: bool, output: Option<PathBuf>, error: String, cancelled: bool| {
        let _ = tx.send(UpscaleEvent::Finished { success, output, error, cancelled, duration_ms: started.elapsed().as_millis() as u64 });
    };
    if let Some(parent) = job.output.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            return finish(false, None, format!("Could not prepare destination: {e}"), false);
        }
    }
    let work = make_temp_path(&job.output).with_extension("");
    if let Err(e) = std::fs::create_dir_all(&work) {
        return finish(false, None, format!("Could not create a working folder: {e}"), false);
    }
    let mut progress = Progress { tx, last: -1.0 };
    progress.set(0.0);
    let result = run_pipeline(engine, backends, job, &work, cancel, &mut progress);
    let outcome = match result {
        Ok(produced) => {
            if cancel.load(Ordering::Relaxed) {
                Err(Fail::Cancelled)
            } else {
                match std::fs::metadata(&produced) {
                    Ok(m) if m.len() > 0 => std::fs::rename(&produced, &job.output)
                        .or_else(|_| std::fs::copy(&produced, &job.output).map(|_| ()))
                        .map_err(|e| Fail::Error(format!("Could not save the upscaled image: {e}"))),
                    _ => Err(Fail::Error("The upscaler produced an empty file.".into())),
                }
            }
        }
        Err(f) => Err(f),
    };
    let _ = std::fs::remove_dir_all(&work);
    match outcome {
        Ok(()) => { progress.set(1.0); finish(true, Some(job.output.clone()), String::new(), false) }
        Err(Fail::Cancelled) => { let _ = std::fs::remove_file(&job.output); finish(false, None, "Cancelled by user".into(), true) }
        Err(Fail::Error(e)) => finish(false, None, e, false),
    }
}

pub fn spawn_upscale(engine: UpscaleEngine, backends: BackendSet, job: UpscaleJob, cancel: std::sync::Arc<AtomicBool>) -> Receiver<UpscaleEvent> {
    let (tx, rx) = channel::<UpscaleEvent>();
    std::thread::spawn(move || run_upscale(&engine, &backends, &job, &cancel, &tx));
    rx
}

// ---------------------------------------------------------------- installer

fn download_tool() -> Option<&'static str> {
    ["curl", "wget"].into_iter().find(|t| find_binary(t, None).is_some())
}

/// Download Real-ESRGAN (about 45 MB) into `~/.local/share/transmute/backends`.
/// Blocking; run it on a background thread. `report` receives status text.
pub fn install_upscaler(report: &dyn Fn(&str)) -> Result<UpscaleEngine, String> {
    let root = home_dir().join(".local/share/transmute/backends");
    let opt = root.join("opt/realesrgan");
    let bin = root.join("bin");
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| home_dir().join(".cache")).join("transmute/downloads");
    std::fs::create_dir_all(&cache).map_err(|e| format!("Could not create the download folder: {e}"))?;
    std::fs::create_dir_all(&bin).map_err(|e| format!("Could not create {}: {e}", bin.display()))?;
    let archive = cache.join("realesrgan-ncnn-vulkan-20220424-ubuntu.zip");

    if !archive.metadata().map(|m| m.len() > 10_000_000).unwrap_or(false) {
        report("Downloading Real-ESRGAN (≈45 MB)…");
        let part = cache.join("realesrgan.zip.part");
        let tool = download_tool().ok_or("curl or wget is needed to download the AI upscaler.")?;
        let tool_path = find_binary(tool, None).ok_or("curl or wget is needed to download the AI upscaler.")?;
        let part_s = path_str(&part);
        let args: Vec<&str> = if tool == "curl" {
            vec!["-fsSL", "--retry", "3", "--connect-timeout", "20", "-o", &part_s, UPSCALER_URL]
        } else {
            vec!["-q", "-O", &part_s, UPSCALER_URL]
        };
        let out = run_capture(&tool_path, &args, Duration::from_secs(900)).ok_or("The download timed out.")?;
        if !out.status.success() {
            let _ = std::fs::remove_file(&part);
            let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(format!("Download failed{}", if msg.is_empty() { String::new() } else { format!(": {msg}") }));
        }
        std::fs::rename(&part, &archive).map_err(|e| format!("Could not store the download: {e}"))?;
    }

    report("Unpacking…");
    let staging = cache.join(format!("realesrgan-unpack-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let archive_s = path_str(&archive);
    let staging_s = path_str(&staging);
    let extracted = if let Some(unzip) = find_binary("unzip", None) {
        run_capture(&unzip, &["-q", "-o", &archive_s, "-d", &staging_s], Duration::from_secs(300))
    } else if let Some(bsdtar) = find_binary("bsdtar", None) {
        run_capture(&bsdtar, &["-xf", &archive_s, "-C", &staging_s], Duration::from_secs(300))
    } else {
        let _ = std::fs::remove_dir_all(&staging);
        return Err("unzip (or bsdtar) is needed to unpack the AI upscaler.".into());
    };
    if !extracted.map(|o| o.status.success()).unwrap_or(false) {
        let _ = std::fs::remove_dir_all(&staging);
        let _ = std::fs::remove_file(&archive);
        return Err("The downloaded archive could not be unpacked.".into());
    }
    let src_bin = staging.join(UPSCALER_BINARY);
    let src_models = staging.join("models");
    if !src_bin.is_file() || !has_models(&src_models) {
        let _ = std::fs::remove_dir_all(&staging);
        let _ = std::fs::remove_file(&archive);
        return Err("The downloaded archive has an unexpected layout.".into());
    }
    let _ = std::fs::remove_dir_all(&opt);
    std::fs::create_dir_all(&opt).map_err(|e| e.to_string())?;
    std::fs::rename(&src_bin, opt.join(UPSCALER_BINARY)).map_err(|e| e.to_string())?;
    std::fs::rename(&src_models, opt.join("models")).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&staging);
    {
        use std::os::unix::fs::PermissionsExt;
        let target = opt.join(UPSCALER_BINARY);
        let mut perms = std::fs::metadata(&target).map_err(|e| e.to_string())?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&target, perms).map_err(|e| e.to_string())?;
    }
    let link = bin.join(UPSCALER_BINARY);
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(opt.join(UPSCALER_BINARY), &link).map_err(|e| format!("Could not link the upscaler: {e}"))?;
    detect_upscaler().ok_or_else(|| "The upscaler was installed but could not be located.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_parsing() {
        assert_eq!(parse_percent("25.00%"), Some(0.25));
        assert_eq!(parse_percent("100.00%"), Some(1.0));
        assert_eq!(parse_percent("garbage"), None);
        assert_eq!(parse_percent("[0 AMD Radeon]"), None);
    }

    #[test]
    fn gpu_failure_detection() {
        assert!(is_gpu_failure("vkQueueSubmit failed -4"));
        assert!(!is_gpu_failure("25.00%"));
    }

    #[test]
    fn dimensions_and_names() {
        assert_eq!(output_dimensions(640, 360, 4), (2560, 1440));
        let dir = std::env::temp_dir().join(format!("transmute-upscale-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = unique_upscale_output(&dir, "photo", 2, "png");
        assert_eq!(first.file_name().unwrap(), "photo-upscaled-2x.png");
        std::fs::write(&first, b"x").unwrap();
        assert_eq!(unique_upscale_output(&dir, "photo", 2, "png").file_name().unwrap(), "photo-upscaled-2x (1).png");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
