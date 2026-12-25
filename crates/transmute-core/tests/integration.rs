//! Real conversions through the runner, skipped when backends are missing.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;
use transmute_core::commands::ConversionJob;
use transmute_core::runner::{spawn_batch, RunnerEvent, ScheduledJob};
use transmute_core::{detect_backends, BackendSet};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn tmpdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("transmute-core-it-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run_one(backends: &BackendSet, job: ConversionJob) -> Vec<RunnerEvent> {
    let cancel = Arc::new(AtomicBool::new(false));
    let rx = spawn_batch(backends.clone(), vec![ScheduledJob { uid: 1, job }], cancel);
    let mut events = Vec::new();
    loop {
        match rx.recv_timeout(Duration::from_secs(120)) {
            Ok(ev) => {
                let done = matches!(ev, RunnerEvent::BatchFinished { .. });
                events.push(ev);
                if done { break; }
            }
            Err(e) => panic!("runner channel closed/timed out: {e}"),
        }
    }
    events
}

fn finished_ok(events: &[RunnerEvent]) -> bool {
    events.iter().any(|e| matches!(e, RunnerEvent::JobFinished { success: true, .. }))
}

fn ffprobe_field(ffprobe: &PathBuf, file: &Path, entry: &str) -> String {
    let out = std::process::Command::new(ffprobe)
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", &format!("stream={entry}"),
               "-of", "default=noprint_wrappers=1:nokey=1"])
        .arg(file).output().expect("run ffprobe");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Effective fps from counted frames / duration (GIF delays are quantized
/// to centiseconds, so avg_frame_rate alone is misleading).
fn effective_fps(ffprobe: &PathBuf, file: &Path) -> (usize, f64) {
    let out = std::process::Command::new(ffprobe)
        .args(["-v", "error", "-count_frames", "-select_streams", "v:0",
               "-show_entries", "stream=nb_read_frames", "-show_entries", "format=duration",
               "-of", "default=noprint_wrappers=1:nokey=1"])
        .arg(file).output().expect("run ffprobe");
    let text = String::from_utf8_lossy(&out.stdout);
    let nums: Vec<f64> = text.lines().filter_map(|l| l.trim().parse().ok()).collect();
    assert_eq!(nums.len(), 2, "ffprobe output: {text:?}");
    ((nums[0] as usize), nums[0] / nums[1])
}

#[test]
fn real_conversions_png_to_webp_and_mp4_to_gif() {
    let backends = detect_backends();
    if !backends.ffmpeg.available || !backends.magick.available {
        eprintln!("skipping integration: ffmpeg={} magick={}", backends.ffmpeg.available, backends.magick.available);
        return;
    }
    let dir = tmpdir("real");

    // PNG -> WebP
    let job = ConversionJob::create(fixtures().join("sample.png"), "webp", dir.join("sample.webp"));
    let events = run_one(&backends, job);
    assert!(finished_ok(&events), "png->webp failed: {events:?}");
    let bytes = std::fs::read(dir.join("sample.webp")).unwrap();
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WEBP");

    // sample.mp4 is 320x180 @24fps: GIF must keep 24fps (old code forced 15).
    let job = ConversionJob::create(fixtures().join("sample.mp4"), "gif", dir.join("sample.gif"));
    let events = run_one(&backends, job);
    assert!(finished_ok(&events), "mp4->gif failed: {events:?}");
    let gif = dir.join("sample.gif");
    let bytes = std::fs::read(&gif).unwrap();
    assert_eq!(&bytes[0..6], b"GIF89a");
    let ffprobe_path = backends.ffprobe.path.clone().unwrap();
    assert_eq!(ffprobe_field(&ffprobe_path, &gif, "width"), "320");
    let (frames, fps) = effective_fps(&ffprobe_path, &gif);
    assert!((46..=50).contains(&frames), "frames={frames}");
    assert!((23.0..=25.5).contains(&fps), "gif effective fps={fps} frames={frames} (old code forced 15)");
    // no palette staging file left behind
    assert!(!dir.join(".transmute-x.palette.png").exists());
    let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap()
        .filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().contains("palette")).collect();
    assert!(leftovers.is_empty(), "palette file leaked: {leftovers:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn gif_caps_60fps_source_at_30() {
    let backends = detect_backends();
    if !backends.ffmpeg.available {
        eprintln!("skipping gif cap test: no ffmpeg");
        return;
    }
    let dir = tmpdir("gifcap");
    let src = dir.join("fast.mp4");
    let ffmpeg = backends.ffmpeg.path.clone().unwrap();
    let status = std::process::Command::new(&ffmpeg)
        .args(["-y", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=60:duration=1",
               "-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&src).stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
        .status().unwrap();
    assert!(status.success(), "failed to generate 60fps fixture");

    let job = ConversionJob::create(&src, "gif", dir.join("fast.gif"));
    let events = run_one(&backends, job);
    assert!(finished_ok(&events), "60fps->gif failed: {events:?}");
    let gif = dir.join("fast.gif");
    let ffprobe_path = backends.ffprobe.path.clone().unwrap();
    let (frames, fps) = effective_fps(&ffprobe_path, &gif);
    assert!((28..=32).contains(&frames), "frames={frames}");
    assert!((28.0..=32.0).contains(&fps), "gif effective fps={fps} frames={frames} (expected capped at 30)");
    assert_eq!(ffprobe_field(&ffprobe_path, &gif, "width"), "640");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ai_upscale_real_image() {
    use std::sync::atomic::AtomicBool;
    use transmute_core::upscale::*;
    let Some(engine) = detect_upscaler() else {
        eprintln!("skipping: Real-ESRGAN not installed");
        return;
    };
    let backends = transmute_core::detect_backends();
    let dir = std::env::temp_dir().join(format!("transmute-upscale-it-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/sample.jpg");
    let (w, h) = probe_image_size(&backends, &source).expect("probe size");
    for (scale, target) in [(2u32, "png"), (4, "jpg")] {
        let output = unique_upscale_output(&dir, "sample", scale, target);
        let job = UpscaleJob { source: source.clone(), model: UpscaleModel::Photo, scale, target: target.into(), output: output.clone() };
        let cancel = AtomicBool::new(false);
        let (tx, rx) = std::sync::mpsc::channel();
        run_upscale(&engine, &backends, &job, &cancel, &tx);
        let events: Vec<_> = rx.try_iter().collect();
        match events.last() {
            Some(UpscaleEvent::Finished { success, error, .. }) => assert!(*success, "upscale failed: {error}"),
            other => panic!("unexpected final event {other:?}"),
        }
        assert_eq!(probe_image_size(&backends, &output), Some(output_dimensions(w, h, scale)));
    }
    // Leftover working folders must be cleaned up.
    let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".transmute")).collect();
    assert!(leftovers.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ai_upscale_animated_gif() {
    use transmute_core::upscale::*;
    let Some(engine) = detect_upscaler() else {
        eprintln!("skipping: Real-ESRGAN not installed");
        return;
    };
    let backends = transmute_core::detect_backends();
    if !backends.ffmpeg.available || !backends.ffprobe.available {
        eprintln!("skipping: FFmpeg not installed");
        return;
    }
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/sample.gif");
    assert!(is_animated_gif(&backends, &source));
    let frames = probe_gif_frames(&backends, &source).unwrap();
    let (w, h) = probe_image_size(&backends, &source).unwrap();
    let dir = std::env::temp_dir().join(format!("transmute-upscale-gif-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let output = unique_upscale_output(&dir, "sample", 2, "gif");
    let job = UpscaleJob { source: source.clone(), model: UpscaleModel::Photo, scale: 2, target: "gif".into(), output: output.clone() };
    let cancel = AtomicBool::new(false);
    let (tx, rx) = std::sync::mpsc::channel();
    run_upscale(&engine, &backends, &job, &cancel, &tx);
    let events: Vec<_> = rx.try_iter().collect();
    match events.last() {
        Some(UpscaleEvent::Finished { success, error, .. }) => assert!(*success, "gif upscale failed: {error}"),
        other => panic!("unexpected final event {other:?}"),
    }
    // Frame timing must survive the round trip.
    let duration = |p: &Path| transmute_core::commands::ffprobe_duration(backends.ffprobe.path.as_deref(), p).expect("duration");
    let (d_in, d_out) = (duration(&source), duration(&output));
    assert!((d_in - d_out).abs() < 0.05 * d_in + 0.05, "duration changed: {d_in} -> {d_out}");
    assert_eq!(probe_gif_frames(&backends, &output), Some(frames));
    assert_eq!(probe_image_size(&backends, &output), Some(output_dimensions(w, h, 2)));
    let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".transmute")).collect();
    assert!(leftovers.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
