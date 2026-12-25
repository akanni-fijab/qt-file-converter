//! Sequential conversion runner on a caller-owned thread.
//! Port of `transmute/converter.py` semantics: staging temp + atomic rename,
//! never-overwrite handled by the caller, real FFmpeg progress (mapped across
//! GIF's two passes) with synthetic creep otherwise, cancel via kill.
//! History recording is the caller's job (as in Python, where the window
//! recorded on `jobFinished`); cancelled jobs emit `cancelled: true`.

use crate::commands::{build_commands, clean_error, ffprobe_duration, palette_path, CommandSpec, ConversionJob, ProgressMode};
use crate::discover::BackendSet;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct ScheduledJob {
    pub uid: u32,
    pub job: ConversionJob,
}

#[derive(Clone, Debug)]
pub enum RunnerEvent {
    JobStarted(u32),
    JobProgress(u32, f64),
    JobFinished { uid: u32, success: bool, output: Option<std::path::PathBuf>, error: String, duration_ms: u64, cancelled: bool },
    BatchFinished { succeeded: usize, failed: usize, cancelled_count: usize, was_cancelled: bool },
}

enum StepOutcome {
    Success,
    Failed(String),
    Cancelled,
}

fn emit_progress(tx: &Sender<RunnerEvent>, uid: u32, fraction: f64, last: &mut f64) {
    let fraction = fraction.clamp(0.0, 1.0);
    if fraction < 1.0 && (*last - fraction).abs() < 0.002 && *last >= 0.0 { return; }
    *last = fraction;
    let _ = tx.send(RunnerEvent::JobProgress(uid, fraction));
}

fn parse_ffmpeg_progress(line: &str, duration: f64, offset: f64, scale: f64) -> Option<f64> {
    let (key, value) = line.split_once('=')?;
    match key.trim() {
        "out_time_us" | "out_time_ms" => {
            let us: i64 = value.trim().parse().ok()?;
            if us < 0 || duration <= 0.0 { return None; }
            let frac = ((us as f64 / 1_000_000.0) / duration).min(0.985);
            Some(offset + scale * frac)
        }
        "progress" if value.trim() == "end" => Some(offset + scale * 0.995),
        _ => None,
    }
}

fn run_step(
    spec: &CommandSpec,
    job: &ConversionJob,
    duration: Option<f64>,
    offset: f64,
    scale: f64,
    uid: u32,
    cancel: &AtomicBool,
    tx: &Sender<RunnerEvent>,
    last_emitted: &mut f64,
) -> StepOutcome {
    let synthetic = spec.progress_mode == ProgressMode::Synthetic || duration.is_none();
    let mut cmd = Command::new(&spec.argv[0]);
    cmd.args(&spec.argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(parent) = job.source.parent() { cmd.current_dir(parent); }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return StepOutcome::Failed(format!("Could not start {}: {e}", spec.backend_name)),
    };

    let (line_tx, line_rx) = channel::<String>();
    if let Some(stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line { Ok(l) => { if line_tx.send(l).is_err() { break; } }, Err(_) => break }
            }
        });
    }
    let stderr_handle = child.stderr.take().map(|mut stderr| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stderr.read_to_end(&mut buf);
            buf
        })
    });

    let mut synthetic_fraction = 0.0f64;
    let mut last_tick = Instant::now();
    let mut cancelled = false;
    let mut status = None;
    loop {
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
            let _ = child.kill();
            break;
        }
        // Drain available progress lines without blocking long.
        loop {
            match line_rx.try_recv() {
                Ok(line) => {
                    if !synthetic {
                        if let Some(f) = duration.and_then(|d| parse_ffmpeg_progress(&line, d, offset, scale)) {
                            emit_progress(tx, uid, f, last_emitted);
                        }
                    }
                }
                Err(_) => break,
            }
        }
        if synthetic && last_tick.elapsed() >= Duration::from_millis(90) {
            last_tick = Instant::now();
            synthetic_fraction += (0.92 - synthetic_fraction) * 0.09 + 0.004;
            emit_progress(tx, uid, offset + scale * synthetic_fraction.min(0.93), last_emitted);
        }
        match child.try_wait() {
            Ok(Some(s)) => { status = Some(s); break; }
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(_) => { status = child.wait().ok(); break; }
        }
    }
    if cancelled {
        let _ = child.wait();
    }
    // Drain stdout lines arriving after exit (progress=end).
    loop {
        match line_rx.try_recv() {
            Ok(line) => {
                if !synthetic {
                    if let Some(f) = duration.and_then(|d| parse_ffmpeg_progress(&line, d, offset, scale)) {
                        emit_progress(tx, uid, f, last_emitted);
                    }
                }
            }
            Err(e) => {
                use std::sync::mpsc::TryRecvError::*;
                match e { Empty => std::thread::sleep(Duration::from_millis(3)), Disconnected => break }
                if status.is_some() {
                    // Reader thread may still be flushing; brief bounded wait.
                    if let Ok(line) = line_rx.recv_timeout(Duration::from_millis(20)) {
                        if !synthetic {
                            if let Some(f) = duration.and_then(|d| parse_ffmpeg_progress(&line, d, offset, scale)) {
                                emit_progress(tx, uid, f, last_emitted);
                            }
                        }
                        continue;
                    } else { break; }
                }
            }
        }
    }
    let stderr_bytes = stderr_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    if cancelled || cancel.load(Ordering::Relaxed) {
        return StepOutcome::Cancelled;
    }
    let Some(status) = status else { return StepOutcome::Cancelled };
    if status.success() {
        StepOutcome::Success
    } else {
        let code = status.code();
        let stderr = String::from_utf8_lossy(&stderr_bytes).to_string();
        let mut msg = clean_error(&stderr, code, &spec.backend_name);
        if code.is_none() && stderr.trim().is_empty() {
            msg = format!("{} stopped unexpectedly.", spec.backend_name);
        }
        StepOutcome::Failed(msg)
    }
}

fn cleanup_temp(path: &Path) {
    let _ = std::fs::remove_file(path);
}

/// Run the whole batch on the current thread, sending events over `tx`.
/// The caller is expected to run this on a background thread.
pub fn run_batch(backends: &BackendSet, jobs: Vec<ScheduledJob>, cancel: &AtomicBool, tx: &Sender<RunnerEvent>) {
    let mut succeeded = 0usize;
    let mut failed = 0usize;
    let total = jobs.len();
    let finish = |succeeded: usize, failed: usize, cancelled_count: usize, was_cancelled: bool, tx: &Sender<RunnerEvent>| {
        let _ = tx.send(RunnerEvent::BatchFinished { succeeded, failed, cancelled_count, was_cancelled });
    };

    for (idx, scheduled) in jobs.iter().enumerate() {
        let uid = scheduled.uid;
        let job = &scheduled.job;
        if cancel.load(Ordering::Relaxed) {
            finish(succeeded, failed, total - idx, true, tx);
            return;
        }
        let started = Instant::now();
        let mut last_emitted: f64 = -1.0;
        let _ = tx.send(RunnerEvent::JobStarted(uid));

        let fail_without_process = |error: String, failed: &mut usize, tx: &Sender<RunnerEvent>| {
            *failed += 1;
            let _ = tx.send(RunnerEvent::JobFinished { uid, success: false, output: None, error, duration_ms: 0, cancelled: false });
        };

        if !job.source.exists() {
            fail_without_process("Source file no longer exists.".into(), &mut failed, tx);
            continue;
        }
        if !job.source.is_file() {
            fail_without_process("Source path is not a file.".into(), &mut failed, tx);
            continue;
        }
        if let Some(parent) = job.output.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                fail_without_process(format!("Could not prepare destination: {e}"), &mut failed, tx);
                continue;
            }
        }
        let steps = match build_commands(job, backends) {
            Ok(s) => s,
            Err(e) => {
                fail_without_process(e.to_string(), &mut failed, tx);
                continue;
            }
        };

        let duration = if steps.iter().any(|s| s.progress_mode == ProgressMode::Ffmpeg) {
            let ffprobe = if backends.ffprobe.available { backends.ffprobe.path.as_deref() } else { None };
            ffprobe_duration(ffprobe, &job.source)
        } else { None };

        let _ = tx.send(RunnerEvent::JobProgress(uid, 0.0));
        let palette = palette_path(job);
        let mut outcome = StepOutcome::Success;
        let n = steps.len();
        for (i, spec) in steps.iter().enumerate() {
            let (offset, scale) = if n == 2 { (i as f64 * 0.5, 0.5) } else { (0.0, 1.0) };
            outcome = run_step(spec, job, duration, offset, scale, uid, cancel, tx, &mut last_emitted);
            if !matches!(outcome, StepOutcome::Success) { break; }
        }

        let elapsed = started.elapsed().as_millis() as u64;
        match outcome {
            StepOutcome::Cancelled => {
                cleanup_temp(&job.temp);
                cleanup_temp(&palette);
                let _ = tx.send(RunnerEvent::JobFinished { uid, success: false, output: None, error: "Cancelled by user".into(), duration_ms: elapsed, cancelled: true });
                finish(succeeded, failed, total - idx, true, tx);
                return;
            }
            StepOutcome::Failed(error) => {
                cleanup_temp(&job.temp);
                cleanup_temp(&palette);
                failed += 1;
                let _ = tx.send(RunnerEvent::JobFinished { uid, success: false, output: None, error, duration_ms: elapsed, cancelled: false });
            }
            StepOutcome::Success => {
                let backend_name = steps.last().map(|s| s.backend_name.clone()).unwrap_or_else(|| "Converter".into());
                let res: Result<(), String> = (|| {
                    match std::fs::metadata(&job.temp) {
                        Err(_) => return Err(format!("{backend_name} finished without creating an output file.")),
                        Ok(m) if m.len() == 0 => return Err(format!("{backend_name} produced an empty file.")),
                        _ => {}
                    }
                    std::fs::rename(&job.temp, &job.output).map_err(|e| format!("Could not save the converted file: {e}"))
                })();
                cleanup_temp(&palette);
                match res {
                    Ok(()) => {
                        succeeded += 1;
                        emit_progress(tx, uid, 1.0, &mut last_emitted);
                        let _ = tx.send(RunnerEvent::JobFinished { uid, success: true, output: Some(job.output.clone()), error: String::new(), duration_ms: elapsed, cancelled: false });
                    }
                    Err(error) => {
                        cleanup_temp(&job.temp);
                        failed += 1;
                        let _ = tx.send(RunnerEvent::JobFinished { uid, success: false, output: None, error, duration_ms: elapsed, cancelled: false });
                    }
                }
            }
        }
        if cancel.load(Ordering::Relaxed) {
            finish(succeeded, failed, total - idx - 1, true, tx);
            return;
        }
    }
    finish(succeeded, failed, 0, false, tx);
}

pub fn spawn_batch(backends: BackendSet, jobs: Vec<ScheduledJob>, cancel: std::sync::Arc<AtomicBool>) -> Receiver<RunnerEvent> {
    let (tx, rx) = channel::<RunnerEvent>();
    std::thread::spawn(move || run_batch(&backends, jobs, &cancel, &tx));
    rx
}
