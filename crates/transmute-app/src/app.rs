//! Transmute main window. Workflow logic mirrors `transmute/main_window.py`;
//! rendering is GPUI. Conversions run in transmute-core on a std thread and
//! events are polled into the view; the UI never blocks on a conversion.

use crate::theme::*;
use gpui::prelude::*;
use gpui::{
    actions, anchored, deferred, div, point, px, relative, Anchor, App, ClickEvent, Context, Div,
    ExternalPaths, FocusHandle, InteractiveElement, IntoElement, KeyBinding, PathPromptOptions,
    ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled, Task, Window, rgb,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use transmute_core::commands::{unique_output_path, ConversionJob, GifFps, GifOptions, GifWidth};
use transmute_core::formats::{self, Category};
use transmute_core::history::{HistoryCounts, HistoryEntry, HistoryStore, RecordParams, FAILED as HIST_FAILED, SUCCESS as HIST_SUCCESS};
use transmute_core::runner::{spawn_batch, RunnerEvent, ScheduledJob};
use transmute_core::{detect_backends, path_key, BackendSet};

mod upscale;

actions!(transmute, [OpenFiles, StartConvert]);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page { Convert, Upscale, History }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status { Ready, Converting, Done, Failed }

#[derive(Clone, Copy, PartialEq, Eq)]
enum BarState { Idle, Done, Error }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dropdown { Row(u32), GifFps(u32), GifWidth(u32), Batch }

struct QueueItem {
    uid: u32,
    path: PathBuf,
    fmt_id: String,
    category: Category,
    size: u64,
    targets: Vec<String>,
    target: String,
    gif: GifOptions,
    status: Status,
    progress: f64,
    output: Option<PathBuf>,
    error: String,
}

struct Toast {
    id: u64,
    kind: &'static str,
    title: String,
    message: String,
    expires: Instant,
}

pub struct TransmuteView {
    focus: FocusHandle,
    backends: Option<BackendSet>,
    pending_files: Vec<PathBuf>,
    items: Vec<QueueItem>,
    next_uid: u32,
    custom_output_dir: Option<PathBuf>,
    last_dir: PathBuf,
    page: Page,
    running: bool,
    cancelling: bool,
    cancel_flag: Option<Arc<AtomicBool>>,
    prompt_open: bool,
    batch_uids: Vec<u32>,
    batch_total: usize,
    batch_success: usize,
    batch_failed: usize,
    batch_errors: Vec<(String, String)>,
    batch_started: Option<Instant>,
    overall: f64,
    bar_state: BarState,
    summary_title: String,
    summary_meta: String,
    progress_status: String,
    progress_detail: String,
    error_banner: Option<(String, String)>,
    open_dropdown: Option<Dropdown>,
    toasts: Vec<Toast>,
    next_toast_id: u64,
    store: Option<HistoryStore>,
    history_entries: Vec<HistoryEntry>,
    history_counts: HistoryCounts,
    confirm_clear: bool,
    _detect_task: Task<()>,
    _ticker_task: Task<()>,
    runner_task: Option<Task<()>>,
    up: upscale::UpscaleState,
}

fn category_color(c: Category) -> gpui::Rgba {
    match c {
        Category::Image => ACCENT,
        Category::Audio => WARNING,
        Category::Video => VIOLET,
        Category::Document => BLUE,
    }
}

fn category_icon(c: Category) -> &'static str {
    match c {
        Category::Image => "image",
        Category::Audio => "music",
        Category::Video => "film",
        Category::Document => "file-text",
    }
}

fn label_of(id: &str) -> String {
    // History rows written by the upscaler: "upscale-4x-png".
    if let Some(rest) = id.strip_prefix("upscale-") {
        if let Some((scale, fmt)) = rest.split_once('-') {
            return format!("AI {} {}", scale.replace('x', "×"), fmt.to_uppercase());
        }
    }
    formats::get_format(id).map(|f| f.label.to_string()).unwrap_or_else(|| id.to_uppercase())
}

struct TipView { text: String }
impl Render for TipView {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().bg(CARD).border_1().border_color(INSET_BORDER).rounded(px(6.0))
            .px(px(8.0)).py(px(5.0)).text_sm().text_color(TEXT).child(self.text.clone())
    }
}

impl TransmuteView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, launch_files: Vec<PathBuf>, upscale_page: bool) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let store = HistoryStore::open_default().ok();

        // Backend detection on a std thread (same blocking probes as Python).
        let (tx, rx) = mpsc::channel::<(BackendSet, Option<transmute_core::upscale::UpscaleEngine>)>();
        std::thread::spawn(move || {
            let _ = tx.send((detect_backends(), transmute_core::upscale::detect_upscaler()));
        });
        let detect_task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                match rx.try_recv() {
                    Ok((backends, upscaler)) => {
                        let _ = this.update(cx, |this, cx| {
                            this.backends = Some(backends);
                            this.up_set_engine(upscaler);
                            this.reload_history();
                            let pending = std::mem::take(&mut this.pending_files);
                            if !pending.is_empty() {
                                if this.page == Page::Upscale {
                                    this.up_set_source(pending, cx);
                                } else {
                                    this.add_files(pending, cx);
                                }
                            }
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => continue,
                    Err(mpsc::TryRecvError::Disconnected) => break,
                }
            }
        });

        // Toast expiry ticker.
        let ticker_task = cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let updated = this.update(cx, |this, cx| {
                let before = this.toasts.len();
                let now = Instant::now();
                this.toasts.retain(|t| t.expires > now);
                if this.toasts.len() != before {
                    cx.notify();
                }
            });
            if updated.is_err() {
                break;
            }
        });

        let mut view = Self {
            focus,
            backends: None,
            pending_files: launch_files,
            items: Vec::new(),
            next_uid: 0,
            custom_output_dir: None,
            last_dir: transmute_core::discover::home_dir(),
            page: if upscale_page { Page::Upscale } else { Page::Convert },
            running: false,
            cancelling: false,
            cancel_flag: None,
            prompt_open: false,
            batch_uids: Vec::new(),
            batch_total: 0,
            batch_success: 0,
            batch_failed: 0,
            batch_errors: Vec::new(),
            batch_started: None,
            overall: 0.0,
            bar_state: BarState::Idle,
            summary_title: "Ready when you are".into(),
            summary_meta: "Add files to get started".into(),
            progress_status: "Waiting for files".into(),
            progress_detail: String::new(),
            error_banner: None,
            open_dropdown: None,
            toasts: Vec::new(),
            next_toast_id: 0,
            store,
            history_entries: Vec::new(),
            history_counts: HistoryCounts::default(),
            confirm_clear: false,
            _detect_task: detect_task,
            _ticker_task: ticker_task,
            runner_task: None,
            up: upscale::UpscaleState::default(),
        };
        view.reload_history();
        view.register_close_prompt(window, cx);
        view
    }

    fn register_close_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let running = weak.update(cx, |this, _| this.running || this.up.is_running()).unwrap_or(false);
            if !running {
                return true;
            }
            let rx = window.prompt(
                gpui::PromptLevel::Warning,
                "Conversion in progress",
                Some("Work is still in progress. Quit and cancel it?"),
                &["Quit and cancel", "Keep converting"],
                cx,
            );
            let weak2 = weak.clone();
            let handle = window.window_handle();
            cx.spawn(async move |cx| {
                if let Ok(0) = rx.await {
                    let _ = weak2.update(cx, |this, cx| {
                        this.cancel_batch(cx);
                        this.cancel_upscale(cx);
                        cx.notify();
                    });
                    let _ = cx.update(|cx| {
                        let _ = handle.update(cx, |_this, w: &mut Window, _cx| w.remove_window());
                    });
                }
            })
            .detach();
            false
        });
    }

    // ------------------------------------------------------------- helpers

    fn bind_keys(cx: &mut App) {
        cx.bind_keys([
            KeyBinding::new("ctrl-o", OpenFiles, None),
            KeyBinding::new("ctrl-enter", StartConvert, None),
        ]);
    }
    pub fn init(cx: &mut App) {
        Self::bind_keys(cx);
    }

    fn item(&self, uid: u32) -> Option<&QueueItem> {
        self.items.iter().find(|i| i.uid == uid)
    }
    fn item_mut(&mut self, uid: u32) -> Option<&mut QueueItem> {
        self.items.iter_mut().find(|i| i.uid == uid)
    }
    fn actionable(&self) -> Vec<u32> {
        self.items.iter().filter(|i| matches!(i.status, Status::Ready | Status::Failed)).map(|i| i.uid).collect()
    }

    fn show_toast(&mut self, kind: &'static str, title: impl Into<String>, message: impl Into<String>, timeout_ms: u64) {
        while self.toasts.len() >= 3 {
            self.toasts.remove(0);
        }
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(Toast {
            id,
            kind,
            title: title.into(),
            message: message.into(),
            expires: Instant::now() + Duration::from_millis(timeout_ms),
        });
    }

    fn reload_history(&mut self) {
        if let Some(store) = &self.store {
            if let Ok(entries) = store.list_entries(500, None) {
                self.history_entries = entries;
            }
            if let Ok(counts) = store.counts() {
                self.history_counts = counts;
            }
        }
    }

    fn record_history(&mut self, item: &QueueItem, output: Option<&Path>, status: &str, error: &str, duration_ms: u64, output_size: u64) {
        let Some(store) = &self.store else { return };
        if let Err(e) = store.record(&RecordParams {
            source_path: &item.path,
            source_format: &item.fmt_id,
            target_format: &item.target,
            output_path: output,
            status,
            error,
            duration_ms: duration_ms as i64,
            output_size: output_size as i64,
            created_at: None,
        }) {
            let id = self.next_toast_id;
            self.next_toast_id += 1;
            self.toasts.push(Toast {
                id,
                kind: "error",
                title: "History couldn't be saved".into(),
                message: e.to_string(),
                expires: Instant::now() + Duration::from_millis(7000),
            });
        }
    }

    fn open_folder(&mut self, folder: &Path) {
        if !folder.exists() || !folder.is_dir() {
            self.show_toast("error", "Folder not found", format!("{} no longer exists on this device.", folder.display()), 5500);
            return;
        }
        match std::process::Command::new("xdg-open").arg(folder).stdin(std::process::Stdio::null()).spawn() {
            Ok(_) => {}
            Err(_) => self.show_toast("error", "Couldn't open the folder", "No file manager seems to be available for this desktop session.", 5500),
        }
    }

    // ------------------------------------------------------------- queue editing

    fn add_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.running {
            self.show_toast("info", "Conversion in progress", "Wait for this batch to finish or cancel it before adding more files.", 5500);
            cx.notify();
            return;
        }
        let Some(backends) = &self.backends else {
            // Still detecting engines: queue for when detection lands.
            self.pending_files.extend(paths);
            return;
        };
        let backends = backends.clone();
        let mut existing: HashSet<String> = self.items.iter().map(|i| i.path.canonicalize().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| i.path.to_string_lossy().to_string())).collect();
        let mut rejected: Vec<(String, String)> = Vec::new();
        let mut duplicates = 0usize;
        let mut added = 0usize;
        let mut first_dir: Option<PathBuf> = None;

        for path in paths {
            let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string_lossy().to_string());
            if !path.exists() {
                rejected.push((name, "file no longer exists".into()));
                continue;
            }
            if path.is_dir() {
                rejected.push((name, "folders aren't supported — drop files instead".into()));
                continue;
            }
            let resolved = path.canonicalize().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| path.to_string_lossy().to_string());
            if existing.contains(&resolved) {
                duplicates += 1;
                continue;
            }
            let Some(file_format) = formats::format_for_path(&path) else {
                let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy().to_ascii_lowercase())).unwrap_or_else(|| "no extension".into());
                if ext == ".pdf" {
                    rejected.push((name, "PDF is output-only and can't be used as a source file".into()));
                } else {
                    rejected.push((name, format!("{ext} isn't a supported input format")));
                }
                continue;
            };
            if let Some(missing) = backends.missing_backend_for(file_format.id) {
                rejected.push((name, format!("{missing} isn't installed")));
                continue;
            }
            let targets = backends.targets_for(file_format.id);
            if targets.is_empty() {
                rejected.push((name, "no conversion targets are available for this file".into()));
                continue;
            }
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let initial = formats::preferred_target(file_format.id, &targets).unwrap_or_else(|| targets[0].clone());
            let uid = self.next_uid;
            self.next_uid += 1;
            if first_dir.is_none() {
                first_dir = path.parent().map(|p| p.to_path_buf());
            }
            self.items.push(QueueItem {
                uid,
                path: path.clone(),
                fmt_id: file_format.id.to_string(),
                category: file_format.category,
                size,
                targets,
                target: initial,
                gif: GifOptions::default(),
                status: Status::Ready,
                progress: 0.0,
                output: None,
                error: String::new(),
            });
            existing.insert(resolved);
            added += 1;
        }
        if added > 0 {
            if let Some(d) = first_dir { self.last_dir = d; }
        }
        if !rejected.is_empty() {
            let mut details: Vec<String> = rejected.iter().take(3).map(|(n, r)| format!("{n} — {r}")).collect();
            if rejected.len() > 3 {
                details.push(format!("… and {} more", rejected.len() - 3));
            }
            self.show_toast("error", format!("Couldn't add {}", pluralize(rejected.len(), "file")), details.join("; "), 8500);
        } else if added == 0 && duplicates > 0 {
            self.show_toast("info", "Already in queue", format!("{} already in the queue.", pluralize(duplicates, "file")), 5500);
        }
        if added > 0 {
            self.refresh_idle_ui();
        }
        cx.notify();
    }

    fn choose_files(&mut self, cx: &mut Context<Self>) {
        if self.running {
            self.show_toast("info", "Conversion in progress", "Wait for this batch to finish or cancel it before adding more files.", 5500);
            cx.notify();
            return;
        }
        if self.prompt_open { return; }
        self.prompt_open = true;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Choose files to convert".into()),
        });
        cx.spawn(async move |this, cx| {
            match rx.await {
                Ok(Ok(Some(paths))) => {
                    let _ = this.update(cx, |this, cx| {
                        this.prompt_open = false;
                        if let Some(first) = paths.first() {
                            if let Some(p) = first.parent() { this.last_dir = p.to_path_buf(); }
                        }
                        this.add_files(paths, cx);
                    });
                }
                Ok(Ok(None)) => {
                    let _ = this.update(cx, |this, cx| { this.prompt_open = false; cx.notify(); });
                }
                Ok(Err(e)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.prompt_open = false;
                        this.show_toast("error", "Couldn't open the file picker", e.to_string(), 8500);
                        cx.notify();
                    });
                }
                Err(_) => {
                    let _ = this.update(cx, |this, _cx| { this.prompt_open = false; });
                }
            }
        })
        .detach();
    }

    fn choose_output_dir(&mut self, cx: &mut Context<Self>) {
        if self.running || self.prompt_open { return; }
        self.prompt_open = true;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose output folder".into()),
        });
        cx.spawn(async move |this, cx| {
            match rx.await {
                Ok(Ok(Some(paths))) => {
                    let _ = this.update(cx, |this, cx| {
                        this.prompt_open = false;
                        if let Some(dir) = paths.into_iter().next() {
                            if this.custom_output_dir.as_deref() != Some(dir.as_path()) {
                                this.custom_output_dir = Some(dir.clone());
                                this.invalidate_results();
                                this.refresh_idle_ui();
                                this.show_toast("info", "Destination updated", format!("Converted files will be saved to {}.", dir.display()), 5500);
                            }
                        }
                        cx.notify();
                    });
                }
                Ok(Ok(None)) => {
                    let _ = this.update(cx, |this, cx| { this.prompt_open = false; cx.notify(); });
                }
                Ok(Err(e)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.prompt_open = false;
                        this.show_toast("error", "Couldn't open the folder picker", e.to_string(), 8500);
                        cx.notify();
                    });
                }
                Err(_) => {
                    let _ = this.update(cx, |this, _cx| { this.prompt_open = false; });
                }
            }
        })
        .detach();
    }

    fn reset_output_dir(&mut self, cx: &mut Context<Self>) {
        if self.running || self.custom_output_dir.is_none() { return; }
        self.custom_output_dir = None;
        self.invalidate_results();
        self.refresh_idle_ui();
        cx.notify();
    }

    fn invalidate_results(&mut self) {
        for item in &mut self.items {
            if matches!(item.status, Status::Done | Status::Failed) {
                item.status = Status::Ready;
                item.progress = 0.0;
                item.error.clear();
                item.output = None;
            }
        }
    }

    fn on_row_target_changed(&mut self, uid: u32, target: &str) {
        if self.running { return; }
        let Some(item) = self.item_mut(uid) else { return };
        if !item.targets.iter().any(|t| t == target) { return; }
        if item.target == target && item.status == Status::Ready { return; }
        item.target = target.to_string();
        if matches!(item.status, Status::Done | Status::Failed) {
            item.status = Status::Ready;
            item.progress = 0.0;
            item.error.clear();
            item.output = None;
        }
        self.refresh_idle_ui();
    }

    fn apply_batch_target(&mut self, target: &str, cx: &mut Context<Self>) {
        if self.running || formats::get_format(target).is_none() { return; }
        let mut changed = 0usize;
        let mut compatible = 0usize;
        let mut skipped = 0usize;
        for item in &mut self.items {
            if !item.targets.iter().any(|t| t == target) {
                skipped += 1;
                continue;
            }
            compatible += 1;
            if item.target == target { continue; }
            item.target = target.to_string();
            if matches!(item.status, Status::Done | Status::Failed) {
                item.status = Status::Ready;
                item.progress = 0.0;
                item.error.clear();
                item.output = None;
            }
            changed += 1;
        }
        self.refresh_idle_ui();
        let label = label_of(target);
        if changed > 0 {
            let mut msg = format!("{} set to {}.", pluralize(changed, "compatible file"), label);
            if skipped > 0 { msg.push_str(&format!(" {} left unchanged.", pluralize(skipped, "file"))); }
            self.show_toast("success", "Batch target applied", msg, 5500);
        } else if compatible > 0 {
            let mut msg = format!("Compatible files already use {}.", label);
            if skipped > 0 { msg.push_str(&format!(" {} not compatible.", pluralize(skipped, "file"))); }
            self.show_toast("info", "Already set", msg, 5500);
        } else {
            self.show_toast("info", "No compatible files", format!("None of the queued files can be converted to {}.", label), 5500);
        }
        cx.notify();
    }

    fn remove_item(&mut self, uid: u32, cx: &mut Context<Self>) {
        if self.running { return; }
        self.items.retain(|i| i.uid != uid);
        if self.open_dropdown == Some(Dropdown::Row(uid)) { self.open_dropdown = None; }
        self.refresh_idle_ui();
        cx.notify();
    }

    fn clear_queue(&mut self, cx: &mut Context<Self>) {
        if self.running { return; }
        self.items.clear();
        self.open_dropdown = None;
        self.refresh_idle_ui();
        cx.notify();
    }

    fn refresh_idle_ui(&mut self) {
        if self.running { return; }
        self.error_banner = None;
        self.bar_state = BarState::Idle;
        if self.items.is_empty() {
            self.overall = 0.0;
            self.summary_title = "Ready when you are".into();
            self.summary_meta = "Add files to get started".into();
            self.progress_status = "Waiting for files".into();
            self.progress_detail.clear();
            return;
        }
        let actionable: Vec<&QueueItem> = self.items.iter().filter(|i| matches!(i.status, Status::Ready | Status::Failed)).collect();
        let done_count = self.items.iter().filter(|i| i.status == Status::Done).count();
        if !actionable.is_empty() {
            self.overall = 0.0;
            self.summary_title = "Ready to convert".into();
            let total_size: u64 = actionable.iter().map(|i| i.size).sum();
            let mut meta = format!("{}  ·  {}", pluralize(actionable.len(), "file"), human_size(total_size));
            if done_count > 0 { meta.push_str(&format!("  ·  {done_count} already done")); }
            self.summary_meta = meta;
            self.progress_status = if actionable.iter().all(|i| i.status == Status::Failed) {
                "Adjust targets or try again".into()
            } else {
                "Review targets, then start the conversion".into()
            };
            self.progress_detail.clear();
        } else {
            self.overall = 1.0;
            self.bar_state = BarState::Done;
            self.summary_title = "All done".into();
            self.summary_meta = format!("{} converted", pluralize(done_count, "file"));
            self.progress_status = "Saved to your destination".into();
            self.progress_detail = format!("{done_count} / {done_count}");
        }
    }

    fn update_overall(&mut self) {
        if self.batch_uids.is_empty() { return; }
        let total = self.batch_uids.len().max(1) as f64;
        let mut units = 0.0;
        for uid in &self.batch_uids {
            if let Some(item) = self.item(*uid) {
                match item.status {
                    Status::Done | Status::Failed => units += 1.0,
                    Status::Converting => units += item.progress.clamp(0.0, 1.0),
                    Status::Ready => {}
                }
            }
        }
        self.overall = (units / total).clamp(0.0, 1.0);
    }

    // ------------------------------------------------------------- conversion

    fn destination_for(&self, item: &QueueItem) -> PathBuf {
        self.custom_output_dir.clone().unwrap_or_else(|| item.path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| transmute_core::discover::home_dir()))
    }

    fn on_convert_clicked(&mut self, cx: &mut Context<Self>) {
        if self.running {
            self.cancel_batch(cx);
            return;
        }
        self.start_conversion(cx);
    }

    fn cancel_batch(&mut self, cx: &mut Context<Self>) {
        if let Some(flag) = &self.cancel_flag {
            flag.store(true, Ordering::Relaxed);
        }
        self.cancelling = true;
        cx.notify();
    }

    fn start_conversion(&mut self, cx: &mut Context<Self>) {
        let actionable = self.actionable();
        if actionable.is_empty() || self.running { return; }
        let Some(backends) = self.backends.clone() else { return };

        // Validate destinations before touching the queue.
        let mut dests: Vec<PathBuf> = Vec::new();
        for uid in &actionable {
            let item = self.item(*uid).unwrap();
            let d = self.destination_for(item);
            if !dests.contains(&d) { dests.push(d); }
        }
        for dest in &dests {
            if let Err(e) = std::fs::create_dir_all(dest) {
                self.show_toast("error", "Can't use that destination folder", e.to_string(), 8500);
                cx.notify();
                return;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let writable = std::fs::metadata(dest).map(|m| m.permissions().mode() & 0o222 != 0).unwrap_or(false);
                if !writable {
                    self.show_toast("error", "Destination isn't writable", format!("Choose another folder instead of {}.", dest.display()), 8500);
                    cx.notify();
                    return;
                }
            }
        }

        let mut reserved: HashSet<String> = HashSet::new();
        let mut scheduled: Vec<ScheduledJob> = Vec::new();
        for uid in &actionable {
            let item = self.item(*uid).unwrap();
            let stem = item.path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let out = unique_output_path(&self.destination_for(item), &stem, &item.target, &reserved);
            reserved.insert(path_key(&out));
            let mut job = ConversionJob::create(&item.path, item.target.clone(), &out);
            job.gif = item.gif;
            scheduled.push(ScheduledJob { uid: *uid, job });
        }
        if scheduled.is_empty() { return; }

        for uid in &actionable {
            let item = self.item_mut(*uid).unwrap();
            item.status = Status::Ready;
            item.progress = 0.0;
            item.error.clear();
            item.output = None;
        }

        self.running = true;
        self.cancelling = false;
        self.batch_uids = scheduled.iter().map(|s| s.uid).collect();
        self.batch_total = scheduled.len();
        self.batch_success = 0;
        self.batch_failed = 0;
        self.batch_errors.clear();
        self.batch_started = Some(Instant::now());
        self.error_banner = None;
        self.bar_state = BarState::Idle;
        self.overall = 0.0;
        self.summary_title = "Converting…".into();
        self.summary_meta = format!("{} queued", pluralize(self.batch_total, "file"));
        self.progress_status = "Starting conversion…".into();
        self.progress_detail = format!("0 / {}", self.batch_total);
        self.open_dropdown = None;

        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_flag = Some(cancel.clone());
        let rx = spawn_batch(backends, scheduled, cancel);
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(60)).await;
                let events: Vec<RunnerEvent> = rx.try_iter().collect();
                if events.is_empty() { continue; }
                let done = events.iter().any(|e| matches!(e, RunnerEvent::BatchFinished { .. }));
                let updated = this.update(cx, |this, cx| {
                    for ev in events {
                        this.handle_runner_event(ev, cx);
                    }
                    cx.notify();
                });
                if updated.is_err() || done { break; }
            }
        });
        self.runner_task = Some(task);
        cx.notify();
    }

    fn handle_runner_event(&mut self, ev: RunnerEvent, cx: &mut Context<Self>) {
        match ev {
            RunnerEvent::JobStarted(uid) => {
                let Some(snapshot) = self.item(uid).map(|i| (probe_name(&i.path), label_of(&i.target))) else { return };
                if let Some(item) = self.item_mut(uid) {
                    item.status = Status::Converting;
                    item.progress = 0.0;
                    item.error.clear();
                    item.output = None;
                }
                let finished = self.batch_success + self.batch_failed;
                let position = (finished + 1).min(self.batch_total);
                self.progress_status = format!("Converting {}  →  {}", snapshot.0, snapshot.1);
                self.progress_detail = format!("{position} / {}", self.batch_total);
                self.summary_meta = format!("{finished} of {} finished", self.batch_total);
                self.update_overall();
            }
            RunnerEvent::JobProgress(uid, fraction) => {
                if let Some(item) = self.item_mut(uid) {
                    if item.status == Status::Converting {
                        item.progress = fraction;
                    }
                }
                self.update_overall();
            }
            RunnerEvent::JobFinished { uid, success, output, error, duration_ms, cancelled } => {
                if cancelled {
                    if let Some(item) = self.item_mut(uid) {
                        item.status = Status::Ready;
                        item.progress = 0.0;
                        item.error.clear();
                        item.output = None;
                    }
                    return;
                }
                let Some(snapshot) = self.item(uid).map(|i| (i.path.clone(), i.fmt_id.clone(), i.target.clone())) else { return };
                let (src_path, src_fmt, target) = snapshot;
                if success {
                    if let Some(item) = self.item_mut(uid) {
                        item.status = Status::Done;
                        item.progress = 1.0;
                        item.error.clear();
                        item.output = output.clone();
                    }
                    self.batch_success += 1;
                    let size = output.as_ref().and_then(|o| std::fs::metadata(o).ok()).map(|m| m.len()).unwrap_or(0);
                    let probe = QueueItem { uid, path: src_path, fmt_id: src_fmt, category: Category::Image, size: 0, targets: vec![], target, gif: GifOptions::default(), status: Status::Done, progress: 1.0, output: output.clone(), error: String::new() };
                    self.record_history(&probe, output.as_deref(), HIST_SUCCESS, "", duration_ms, size);
                } else {
                    let message = if error.is_empty() { "Conversion failed.".to_string() } else { error };
                    if let Some(item) = self.item_mut(uid) {
                        item.status = Status::Failed;
                        item.progress = 1.0;
                        item.error = message.clone();
                        item.output = output.clone();
                    }
                    self.batch_failed += 1;
                    self.batch_errors.push((probe_name(&src_path), message.clone()));
                    let probe = QueueItem { uid, path: src_path, fmt_id: src_fmt, category: Category::Image, size: 0, targets: vec![], target, gif: GifOptions::default(), status: Status::Failed, progress: 1.0, output: output.clone(), error: message.clone() };
                    self.record_history(&probe, output.as_deref(), HIST_FAILED, &message, duration_ms, 0);
                }
                self.update_overall();
                self.summary_meta = format!("{} of {} finished", self.batch_success + self.batch_failed, self.batch_total);
                self.reload_history();
                let _ = cx;
            }
            RunnerEvent::BatchFinished { succeeded, failed, was_cancelled, .. } => {
                self.running = false;
                self.cancelling = false;
                self.cancel_flag = None;
                let total = self.batch_total;
                if was_cancelled {
                    for uid in self.batch_uids.clone() {
                        if let Some(item) = self.item_mut(uid) {
                            if item.status == Status::Converting {
                                item.status = Status::Ready;
                                item.progress = 0.0;
                                item.error.clear();
                                item.output = None;
                            }
                        }
                    }
                    self.update_overall();
                    self.bar_state = BarState::Idle;
                    let finished = succeeded + failed;
                    self.summary_title = "Conversion cancelled".into();
                    if finished > 0 {
                        self.summary_meta = format!("{finished} of {total} files finished before stopping");
                        self.progress_status = "Cancelled — the remaining files are still queued".into();
                        let msg = format!("{finished} of {total} files finished. The rest are still queued.");
                        self.show_toast("info", "Conversion cancelled", msg, 5500);
                    } else {
                        self.summary_meta = "No files were converted".into();
                        self.progress_status = "Cancelled — your queue is untouched".into();
                        self.show_toast("info", "Conversion cancelled", "No files were converted. Your queue is untouched.", 5500);
                    }
                    self.progress_detail = format!("{finished} / {total}");
                    if failed > 0 && !self.batch_errors.is_empty() {
                        let (n, e) = self.batch_errors[0].clone();
                        let mut details = format!("{n}: {e}");
                        if failed > 1 { details.push_str(&format!("  (+{} more)", failed - 1)); }
                        self.error_banner = Some((format!("{} failed before cancelling", pluralize(failed, "file")), details));
                    } else {
                        self.error_banner = None;
                    }
                } else {
                    self.overall = 1.0;
                    self.progress_detail = format!("{} / {total}", succeeded + failed);
                    let mut total_size = 0u64;
                    for uid in self.batch_uids.clone() {
                        if let Some(item) = self.item(uid) {
                            if item.status == Status::Done {
                                if let Some(o) = &item.output {
                                    total_size += std::fs::metadata(o).map(|m| m.len()).unwrap_or(0);
                                }
                            }
                        }
                    }
                    if failed == 0 {
                        self.bar_state = BarState::Done;
                        self.error_banner = None;
                        self.summary_title = "All done".into();
                        self.summary_meta = format!("{} converted  ·  {}", pluralize(succeeded, "file"), human_size(total_size));
                        self.progress_status = match &self.custom_output_dir {
                            Some(d) => format!("Saved to {}", d.display()),
                            None => "Saved beside the source files".into(),
                        };
                        self.show_toast("success", "Conversion complete", format!("{} converted successfully.", pluralize(succeeded, "file")), 5500);
                    } else {
                        self.bar_state = BarState::Error;
                        self.summary_title = if succeeded > 0 { format!("{succeeded} of {total} converted") } else { "Conversion failed".into() };
                        let mut meta = format!("{} couldn't be converted", pluralize(failed, "file"));
                        if succeeded > 0 { meta.push_str(&format!("  ·  {} saved", pluralize(succeeded, "file"))); }
                        self.summary_meta = meta;
                        self.progress_status = "Finished with errors — failed files stay in the queue".into();
                        if !self.batch_errors.is_empty() {
                            let (n, e) = self.batch_errors[0].clone();
                            let mut details = format!("{n}: {e}");
                            if failed > 1 { details.push_str(&format!("  (+{failed} more — see the queue or History)", failed = failed - 1)); }
                            self.error_banner = Some((format!("{} couldn't be converted", pluralize(failed, "file")), details));
                            let mut toast = format!("{n}: {e}");
                            if failed > 1 { toast = format!("{failed} of {total} files failed. First error — {toast}"); }
                            if toast.chars().count() > 300 {
                                toast = toast.chars().take(299).collect::<String>().trim_end().to_string() + "…";
                            }
                            self.show_toast("error", "Some files couldn't be converted", toast, 10000);
                        }
                    }
                }
                self.batch_uids.clear();
                self.batch_total = 0;
                self.batch_started = None;
                self.reload_history();
            }
        }
    }

    // ------------------------------------------------------------- dropdown pick

    fn apply_pick(&mut self, value: String, cx: &mut Context<Self>) {
        let kind = self.open_dropdown.take();
        match kind {
            Some(Dropdown::Row(uid)) => self.on_row_target_changed(uid, &value),
            Some(Dropdown::Batch) => self.apply_batch_target(&value, cx),
            Some(Dropdown::GifFps(uid)) => {
                if let Some(item) = self.item_mut(uid) {
                    item.gif.fps = match value.as_str() {
                        "15" => GifFps::Fixed(15),
                        "24" => GifFps::Fixed(24),
                        "30" => GifFps::Fixed(30),
                        _ => GifFps::Source,
                    };
                    if matches!(item.status, Status::Done | Status::Failed) {
                        item.status = Status::Ready;
                        item.progress = 0.0;
                        item.error.clear();
                        item.output = None;
                    }
                }
                self.refresh_idle_ui();
            }
            Some(Dropdown::GifWidth(uid)) => {
                if let Some(item) = self.item_mut(uid) {
                    item.gif.width = match value.as_str() {
                        "480" => GifWidth::Fixed(480),
                        "960" => GifWidth::Fixed(960),
                        "1280" => GifWidth::Fixed(1280),
                        _ => GifWidth::Source,
                    };
                    if matches!(item.status, Status::Done | Status::Failed) {
                        item.status = Status::Ready;
                        item.progress = 0.0;
                        item.error.clear();
                        item.output = None;
                    }
                }
                self.refresh_idle_ui();
            }
            None => {}
        }
        cx.notify();
    }

    fn toggle_dropdown(&mut self, kind: Dropdown, cx: &mut Context<Self>) {
        self.open_dropdown = if self.open_dropdown == Some(kind) { None } else { Some(kind) };
        cx.notify();
    }

    // ------------------------------------------------------------- render bits

    fn popup(&self, cx: &mut Context<Self>, items: Vec<(String, String)>, selected: Option<String>, width: f32, height: f32) -> gpui::Deferred {
        let list_id = format!("popup-{:?}", self.open_dropdown);
        let mut col = div().id(SharedString::from(list_id)).flex().flex_col()
            .w(px(width)).max_h(px(height))
            .bg(CARD).border_1().border_color(INSET_BORDER).rounded(px(8.0))
            .p(px(4.0)).overflow_y_scroll();
        for (idx, (value, label)) in items.into_iter().enumerate() {
            let is_sel = selected.as_deref() == Some(value.as_str());
            let val = value.clone();
            col = col.child(
                div()
                    .id(format!("pop-item-{idx}-{value}"))
                    .flex().items_center().gap_2()
                    .px(px(10.0)).py(px(6.0)).rounded(px(5.0))
                    .cursor_pointer()
                    .when(is_sel, |this| this.bg(INSET))
                    .hover(|this| this.bg(INSET))
                    .child(div().w(px(14.0)).child(if is_sel { icon("check", ACCENT, 13.0) } else { icon("check", CARD, 13.0) }))
                    .child(div().text_sm().text_color(TEXT).child(label))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        this.apply_pick(val.clone(), cx);
                    })),
            );
        }
        deferred(
            anchored()
                .anchor(Anchor::TopLeft)
                .offset(point(px(0.0), px(38.0)))
                .snap_to_window_with_margin(px(8.0))
                .child(
                    col.on_mouse_down_out(cx.listener(|this, _ev, _w, cx| {
                        this.open_dropdown = None;
                        cx.notify();
                    })),
                ),
        )
        .priority(3)
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let mut pills = div().flex().items_center().gap_2().child(
            div().text_xs().text_color(FAINT).child("ENGINES"),
        );
        match &self.backends {
            None => {
                pills = pills.child(self.engine_pill("Checking…", FAINT, None, cx));
            }
            Some(b) => {
                for engine in b.engines() {
                    let mut tooltip = engine.tooltip();
                    if engine.key == "pandoc" && engine.available {
                        if b.pdf_engine.available {
                            tooltip.push_str(&format!("\nPDF export: {}", b.pdf_engine.display_version()));
                        } else {
                            tooltip.push_str("\nPDF export unavailable: no PDF engine found.");
                        }
                    }
                    let color = if engine.available { SUCCESS } else { WARNING };
                    pills = pills.child(self.engine_pill(&engine.name, color, Some(tooltip), cx));
                }
            }
        }
        let history_label = if self.history_counts.total > 0 {
            format!("History  ·  {}", fmt_num(self.history_counts.total))
        } else {
            "History".to_string()
        };
        div()
            .h(px(68.0)).flex().items_center().gap(px(14.0))
            .px(px(28.0))
            .bg(rgb(0x18181A))
            .border_b_1().border_color(CARD_BORDER)
            .child(
                div().flex().items_center().gap(px(11.0))
                    .child(
                        div().size(px(40.0)).rounded(px(10.0)).bg(ACCENT)
                            .flex().items_center().justify_center()
                            .child(icon("shuffle", ACCENT_INK, 22.0)),
                    )
                    .child(
                        div().flex().flex_col()
                            .child(div().text_lg().font_weight(gpui::FontWeight::BOLD).text_color(TEXT_STRONG).child("Transmute"))
                            .child(div().text_xs().text_color(FAINT).child("FILE CONVERSION STUDIO")),
                    ),
            )
            .child(div().flex_1())
            .child(
                div().flex().gap_1()
                    .child(self.nav_button("nav-convert", "Convert", self.page == Page::Convert, cx, |this, _w, cx| {
                        this.page = Page::Convert;
                        cx.notify();
                    }))
                    .child(self.nav_button("nav-upscale", "Upscale", self.page == Page::Upscale, cx, |this, _w, cx| {
                        this.page = Page::Upscale;
                        this.open_dropdown = None;
                        cx.notify();
                    }))
                    .child(self.nav_button("nav-history", &history_label, self.page == Page::History, cx, |this, _w, cx| {
                        this.page = Page::History;
                        this.open_dropdown = None;
                        this.reload_history();
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(pills)
    }

    fn engine_pill(&self, _name: &str, dot: gpui::Rgba, tooltip: Option<String>, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut pill = div()
            .id(format!("engine-pill-{_name}"))
            .h(px(28.0)).flex().items_center().gap(px(6.0))
            .px(px(10.0)).rounded_full()
            .bg(INSET).border_1().border_color(INSET_BORDER)
            .child(div().size(px(6.0)).rounded_full().bg(dot))
            .child(div().text_xs().text_color(TEXT).child(_name.to_string()));
        if let Some(tip) = tooltip {
            pill = pill.tooltip(move |_window, cx| cx.new(|_| TipView { text: tip.clone() }).into());
        }
        let _ = cx;
        pill
    }

    fn nav_button<F>(&self, id: &'static str, text: &str, active: bool, cx: &mut Context<Self>, on_click: F) -> Stateful<Div>
    where F: Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static {
        div()
            .id(id)
            .h(px(36.0)).flex().items_center().px(px(14.0)).rounded(px(8.0))
            .cursor_pointer()
            .when(active, |this| this.bg(CARD).border_1().border_color(INSET_BORDER))
            .when(!active, |this| this.border_1().border_color(gpui::transparent_black()))
            .text_sm()
            .text_color(if active { TEXT_STRONG } else { MUTED })
            .hover(|this| this.text_color(TEXT_STRONG))
            .child(text.to_string())
            .on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| on_click(this, window, cx)))
    }

}

impl Render for TransmuteView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.page {
            Page::Convert => self.render_convert(cx),
            Page::Upscale => self.render_upscale(cx),
            Page::History => self.render_history(cx),
        };
        div()
            .id("root")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &OpenFiles, _w, cx| {
                if this.page == Page::Upscale { this.choose_upscale_image(cx) } else { this.choose_files(cx) }
            }))
            .on_action(cx.listener(|this, _: &StartConvert, _w, cx| {
                match this.page {
                    Page::Upscale => {
                        if !this.up.is_running() && this.up.source.is_some() { this.on_upscale_clicked(cx); }
                    }
                    _ => { if !this.running { this.on_convert_clicked(cx); } }
                }
            }))
            .size_full()
            .flex().flex_col()
            .bg(BG)
            .text_color(TEXT)
            .font_family(SharedString::from("Inter"))
            .child(self.header(cx))
            .child(div().flex_1().min_h(px(0.0)).relative().child(page).child(self.render_toasts(cx)))
    }

}

impl TransmuteView {
    fn render_toasts(&self, cx: &mut Context<Self>) -> Div {
        let mut col = div().absolute().bottom(px(24.0)).right(px(28.0))
            .flex().flex_col().items_end().gap_2();
        for toast in &self.toasts {
            let (icon_name, color) = match toast.kind {
                "success" => ("check-circle", SUCCESS),
                "error" => ("alert-circle", DANGER),
                _ => ("info", ACCENT),
            };
            let mut card = div()
                .w(px(448.0))
                .flex().gap(px(10.0))
                .p(px(12.0))
                .rounded(px(10.0))
                .bg(CARD).border_1().border_color(INSET_BORDER)
                .shadow_lg()
                .child(div().pt(px(1.0)).child(icon(icon_name, color, 20.0)))
                .child(
                    div().flex_1().min_w(px(0.0)).flex().flex_col().gap(px(2.0))
                        .child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).text_color(TEXT_STRONG).child(toast.title.clone()))
                        .when(!toast.message.is_empty(), |this| this.child(div().text_xs().text_color(MUTED).child(toast.message.clone()))),
                );
            let tid = toast.id;
            card = card.child(
                div()
                    .id(format!("toast-close-{tid}"))
                    .size(px(28.0)).rounded(px(6.0))
                    .flex().items_center().justify_center()
                    .cursor_pointer()
                    .hover(|this| this.bg(INSET))
                    .child(icon("x", MUTED, 14.0))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        this.toasts.retain(|t| t.id != tid);
                        cx.notify();
                    })),
            );
            col = col.child(card);
        }
        col
    }

    fn render_convert(&self, cx: &mut Context<Self>) -> Div {
        div()
            .size_full()
            .flex().flex_row().gap(px(18.0))
            .p(px(24.0))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _w, cx| {
                this.add_files(paths.paths().to_vec(), cx);
            }))
            .child(
                div().flex_1().min_w(px(0.0)).flex().flex_col().gap(px(14.0))
                    .child(self.render_dropzone(cx))
                    .when(!self.items.is_empty(), |this| this.child(self.render_queue(cx))),
            )
            .child(
                div().w(px(364.0)).flex_shrink_0().flex().flex_col().gap(px(16.0))
                    .child(self.render_destination(cx))
                    .child(self.render_convert_card(cx)),
            )
    }

    fn render_dropzone(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let compact = !self.items.is_empty();
        let locked = self.running;
        let mut zone = div()
            .id("dropzone")
            .flex_shrink_0()
            .rounded(px(14.0))
            .border_1().border_dashed().border_color(INSET_BORDER)
            .bg(INSET)
            .cursor_pointer()
            .drag_over::<ExternalPaths>(|style, _paths, _w, _cx| {
                style.border_color(ACCENT).bg(rgb(0x0E2A27))
            })
            .when(!compact, |this| this.min_h(px(300.0)).flex_1())
            .when(compact, |this| this.h(px(92.0)));
        if !locked {
            zone = zone.on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.choose_files(cx)));
        }
        if compact {
            zone = zone.child(
                div().flex().items_center().gap(px(12.0)).px(px(18.0)).py(px(12.0)).size_full()
                    .child(
                        div().size(px(46.0)).rounded(px(10.0)).bg(CARD).border_1().border_color(INSET_BORDER)
                            .flex().items_center().justify_center()
                            .child(icon("upload", ACCENT, 21.0)),
                    )
                    .child(
                        div().flex_1().min_w(px(0.0)).flex().flex_col()
                            .child(div().text_color(TEXT_STRONG).font_weight(gpui::FontWeight::SEMIBOLD).child("Add more files"))
                            .child(div().text_sm().text_color(MUTED).child("Drop them here, or browse from your computer")),
                    )
                    .child(self.browse_button("browse-compact", "Add files", false, locked, cx)),
            );
        } else {
            let chip = |icon_name: &'static str, color: gpui::Rgba, title: &'static str, formats_text: &'static str| {
                div().flex_1().h(px(32.0)).flex().items_center().gap(px(6.0))
                    .px(px(12.0)).rounded(px(7.0)).bg(CARD).border_1().border_color(INSET_BORDER)
                    .child(icon(icon_name, color, 15.0))
                    .child(div().text_sm().text_color(TEXT).child(title))
                    .child(div().text_xs().text_color(FAINT).child(formats_text))
            };
            zone = zone.child(
                div().size_full().flex().flex_col().items_center().justify_center()
                    .p(px(28.0)).gap(px(6.0))
                    .child(
                        div().size(px(68.0)).rounded(px(16.0)).bg(CARD).border_1().border_color(INSET_BORDER)
                            .flex().items_center().justify_center()
                            .child(icon("upload", ACCENT, 30.0)),
                    )
                    .child(div().mt(px(10.0)).text_xl().font_weight(gpui::FontWeight::BOLD).text_color(TEXT_STRONG).child("Drop files to convert"))
                    .child(div().text_sm().text_color(MUTED).child("Images, audio, video and documents — all in one clean workspace."))
                    .child(div().mt(px(12.0)).child(self.browse_button("browse-main", "Browse files", true, locked, cx)))
                    .child(
                        div().mt(px(18.0)).w_full().flex().flex_col().gap(px(8.0))
                            .child(div().flex().gap(px(8.0))
                                .child(chip("image", ACCENT, "Images", "JPG · PNG · WebP · +6"))
                                .child(chip("music", WARNING, "Audio", "MP3 · WAV · FLAC · +6")))
                            .child(div().flex().gap(px(8.0))
                                .child(chip("film", VIOLET, "Video", "MP4 · MKV · MOV · +6"))
                                .child(chip("file-text", BLUE, "Documents", "PDF · DOCX · MD · +6"))),
                    ),
            );
        }
        zone
    }

    fn browse_button(&self, id: &'static str, text: &str, primary: bool, locked: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut b = div()
            .id(id)
            .h(if primary { px(42.0) } else { px(36.0) })
            .flex().items_center().justify_center().gap(px(8.0))
            .px(px(18.0)).rounded(px(9.0))
            .text_sm().font_weight(gpui::FontWeight::SEMIBOLD);
        b = if locked {
            b.bg(INSET).text_color(FAINT)
        } else if primary {
            b.bg(ACCENT).text_color(ACCENT_INK).cursor_pointer().hover(|this| this.bg(ACCENT_HOVER))
        } else {
            b.bg(CARD).border_1().border_color(INSET_BORDER).text_color(TEXT).cursor_pointer().hover(|this| this.bg(rgb(0x2E2E32)))
        };
        let b = b.child(icon("folder-open", if primary && !locked { ACCENT_INK } else { MUTED }, 16.0)).child(text.to_string());
        if !locked {
            b.on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.choose_files(cx)))
        } else {
            b
        }
    }

    fn render_queue(&self, cx: &mut Context<Self>) -> Div {
        let count = self.items.len();
        let mut rows = div()
            .id("queue-scroll")
            .flex_1().min_h(px(0.0))
            .overflow_y_scroll()
            .flex().flex_col().gap(px(8.0))
            .px(px(6.0)).py(px(4.0));
        for item in &self.items {
            rows = rows.child(self.render_row(item, cx));
        }
        div()
            .flex_1().min_h(px(0.0))
            .flex().flex_col()
            .rounded(px(12.0)).bg(CARD).border_1().border_color(CARD_BORDER)
            .p(px(14.0))
            .child(
                div().flex().items_center().gap(px(8.0)).pb(px(8.0))
                    .child(div().text_base().font_weight(gpui::FontWeight::SEMIBOLD).text_color(TEXT_STRONG).child("Queue"))
                    .child(chip(format!("{} {}", count, if count == 1 { "FILE" } else { "FILES" }), FAINT, INSET))
                    .child(div().flex_1())
                    .child(self.batch_button(cx))
                    .child(self.ghost_button("queue-clear", "Clear", !self.running, cx, |this, _w, cx| this.clear_queue(cx))),
            )
            .child(rows)
    }

    fn batch_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let enabled = !self.items.is_empty() && !self.running;
        let mut b = div()
            .id("batch-all")
            .relative()
            .h(px(32.0)).flex().items_center().gap(px(6.0))
            .px(px(10.0)).rounded(px(7.0))
            .text_sm()
            .when(enabled, |this| this.text_color(MUTED).cursor_pointer().hover(|this| this.bg(INSET).text_color(TEXT)))
            .when(!enabled, |this| this.text_color(FAINT))
            .child(icon("layers", MUTED, 14.0))
            .child("Set all to")
            .child(icon("chevron-down", FAINT, 13.0));
        if enabled {
            b = b.on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.toggle_dropdown(Dropdown::Batch, cx)));
        }
        if enabled && self.open_dropdown == Some(Dropdown::Batch) {
            let mut union: Vec<String> = Vec::new();
            for item in &self.items {
                for t in &item.targets {
                    if !union.contains(t) { union.push(t.clone()); }
                }
            }
            let mut grouped: Vec<(String, String)> = Vec::new();
            for cat in [Category::Image, Category::Audio, Category::Video, Category::Document] {
                for f in formats::FORMATS.iter().filter(|f| f.can_output && f.category == cat && union.contains(&f.id.to_string())) {
                    grouped.push((f.id.to_string(), format!("{} — {}", cat.label(), f.label)));
                }
            }
            b = b.child(self.popup(cx, grouped, None, 240.0, 340.0));
        }
        b
    }

    fn ghost_button<F>(&self, id: &'static str, text: &str, enabled: bool, cx: &mut Context<Self>, on_click: F) -> Stateful<Div>
    where F: Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static {
        let mut b = div()
            .id(id)
            .h(px(32.0)).flex().items_center().px(px(10.0)).rounded(px(7.0))
            .text_sm()
            .when(enabled, |this| this.text_color(MUTED).cursor_pointer().hover(|this| this.bg(INSET).text_color(TEXT)))
            .when(!enabled, |this| this.text_color(FAINT))
            .child(text.to_string());
        if enabled {
            b = b.on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| on_click(this, window, cx)));
        }
        b
    }

    fn render_row(&self, item: &QueueItem, cx: &mut Context<Self>) -> Div {
        let uid = item.uid;
        let is_gif = item.target == "gif" && item.category == Category::Video;
        let combo_enabled = matches!(item.status, Status::Ready | Status::Failed) && !self.running;
        let (chip_text, chip_color) = match item.status {
            Status::Ready => ("READY".to_string(), MUTED),
            Status::Converting => (format!("{}%", (item.progress * 100.0) as i64), ACCENT),
            Status::Done => ("DONE".to_string(), SUCCESS),
            Status::Failed => ("FAILED".to_string(), DANGER),
        };
        let mut main_row = div()
            .flex().items_center().gap(px(10.0))
            .px(px(12.0)).py(px(10.0))
            .rounded(px(10.0)).bg(INSET).border_1().border_color(INSET_BORDER)
            .child(
                div().size(px(42.0)).flex_shrink_0()
                    .rounded(px(9.0)).bg(category_color(item.category).alpha(0.15))
                    .flex().items_center().justify_center()
                    .child(icon(category_icon(item.category), category_color(item.category), 20.0)),
            )
            .child(
                div().flex_1().min_w(px(0.0)).flex().flex_col()
                    .child(div().text_sm().text_color(TEXT_STRONG).truncate().child(item.path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()))
                    .when(!item.error.is_empty() && item.status == Status::Failed, |this| {
                        this.child(div().text_xs().text_color(DANGER).truncate().child(item.error.clone()))
                    })
                    .when(item.error.is_empty() || item.status != Status::Failed, |this| {
                        this.child(div().text_xs().text_color(FAINT).truncate().child(
                            format!("{} {}  ·  {}", label_of(&item.fmt_id), item.category.label().to_lowercase(), human_size(item.size)),
                        ))
                    }),
            )
            .child(icon("arrow-right", FAINT, 15.0))
            .child(self.combo_button(uid, &label_of(&item.target), combo_enabled, cx))
            .child(
                div().w(px(66.0)).flex().justify_center()
                    .child(chip(chip_text, chip_color, chip_color.alpha(0.14))),
            )
            .child(self.row_action(uid, item, cx));

        if is_gif {
            let fps_label = match item.gif.fps { GifFps::Fixed(n) => format!("{n} fps"), GifFps::Source => "Source fps".to_string() };
            let width_label = match item.gif.width { GifWidth::Fixed(w) => format!("{w}px"), GifWidth::Source => "Source ≤1280".to_string() };
            main_row = main_row.child(
                div().flex().items_center().gap(px(8.0))
                    .pl(px(64.0)).pb(px(8.0)).pt(px(1.0))
                    .child(div().text_xs().text_color(FAINT).child("GIF"))
                    .child(self.mini_select(uid, Dropdown::GifFps(uid), &fps_label, combo_enabled, cx))
                    .child(self.mini_select(uid, Dropdown::GifWidth(uid), &width_label, combo_enabled, cx)),
            );
        }
        div().flex().flex_col().child(main_row)
    }

    fn combo_button(&self, uid: u32, label: &str, enabled: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut b = div()
            .id(format!("combo-{uid}"))
            .relative()
            .w(px(128.0)).h(px(34.0))
            .flex().items_center().justify_between()
            .px(px(10.0)).rounded(px(8.0))
            .bg(CARD).border_1().border_color(INSET_BORDER)
            .text_sm()
            .when(enabled, |this| this.text_color(TEXT).cursor_pointer().hover(|this| this.border_color(FAINT)))
            .when(!enabled, |this| this.text_color(FAINT).opacity(0.55))
            .child(label.to_string())
            .child(icon("chevron-down", FAINT, 14.0));
        if enabled {
            b = b.on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| this.toggle_dropdown(Dropdown::Row(uid), cx)));
        }
        if enabled && self.open_dropdown == Some(Dropdown::Row(uid)) {
            if let Some(item) = self.item(uid) {
                let items: Vec<(String, String)> = item.targets.iter().map(|t| (t.clone(), label_of(t))).collect();
                let sel = Some(item.target.clone());
                b = b.child(self.popup(cx, items, sel, 160.0, 300.0));
            }
        }
        b
    }

    fn mini_select(&self, _uid: u32, kind: Dropdown, label: &str, enabled: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut b = div()
            .id(format!("mini-{:?}", kind))
            .relative()
            .h(px(26.0)).flex().items_center().gap(px(4.0))
            .px(px(8.0)).rounded(px(6.0))
            .bg(CARD).border_1().border_color(INSET_BORDER)
            .text_xs()
            .when(enabled, |this| this.text_color(TEXT).cursor_pointer())
            .when(!enabled, |this| this.text_color(FAINT).opacity(0.55))
            .child(label.to_string())
            .child(icon("chevron-down", FAINT, 12.0));
        if enabled {
            b = b.on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| this.toggle_dropdown(kind, cx)));
        }
        if enabled && self.open_dropdown == Some(kind) {
            let (items, sel): (Vec<(String, String)>, Option<String>) = match kind {
                Dropdown::GifFps(uid) => {
                    if let Some(item) = self.item(uid) {
                        let sel = match item.gif.fps { GifFps::Fixed(n) => n.to_string(), GifFps::Source => "source".into() };
                        (vec![("source".into(), "Source (≤30 fps)".into()), ("15".into(), "15 fps".into()), ("24".into(), "24 fps".into()), ("30".into(), "30 fps".into())], Some(sel))
                    } else { (vec![], None) }
                }
                Dropdown::GifWidth(uid) => {
                    if let Some(item) = self.item(uid) {
                        let sel = match item.gif.width { GifWidth::Fixed(w) => w.to_string(), GifWidth::Source => "source".into() };
                        (vec![("source".into(), "Source (≤1280px)".into()), ("480".into(), "480px".into()), ("960".into(), "960px".into()), ("1280".into(), "1280px".into())], Some(sel))
                    } else { (vec![], None) }
                }
                _ => (vec![], None),
            };
            b = b.child(self.popup(cx, items, sel, 190.0, 200.0));
        }
        b
    }

    fn row_action(&self, uid: u32, item: &QueueItem, cx: &mut Context<Self>) -> Stateful<Div> {
        let done = item.status == Status::Done;
        let enabled = !(item.status == Status::Converting || (self.running && !done));
        let mut b = div()
            .id(format!("row-action-{uid}"))
            .size(px(32.0)).rounded(px(7.0))
            .flex().items_center().justify_center()
            .when(enabled, |this| this.cursor_pointer().hover(|this| this.bg(CARD)))
            .child(if done { icon("folder-open", ACCENT, 15.0) } else { icon("x", if enabled { MUTED } else { FAINT }, 15.0) });
        if enabled {
            let output = item.output.clone();
            b = b.on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                if let Some(o) = output.clone() {
                    if let Some(parent) = o.parent() {
                        this.open_folder(&parent.to_path_buf());
                    }
                } else {
                    this.remove_item(uid, cx);
                }
            }));
        }
        b
    }

    fn destination_text(&self) -> (String, String, String) {
        if let Some(custom) = &self.custom_output_dir {
            return (custom.display().to_string(), "Custom folder selected — every converted file is saved here.".into(), "CUSTOM".into());
        }
        if self.items.is_empty() {
            return ("Source folder (default)".into(), "Left unchanged, each file is saved beside its source.".into(), "SOURCE".into());
        }
        let mut dirs: Vec<PathBuf> = Vec::new();
        for item in &self.items {
            let p = item.path.parent().map(|x| x.to_path_buf()).unwrap_or_default();
            if !dirs.contains(&p) { dirs.push(p); }
        }
        if dirs.len() == 1 {
            (dirs[0].display().to_string(), "Default destination — the file stays beside its source.".into(), "SOURCE".into())
        } else {
            let mut lines = vec!["Each source file's folder:".to_string()];
            for d in dirs.iter().take(2) { lines.push(d.display().to_string()); }
            if dirs.len() > 2 { lines.push(format!("+ {} more folders", dirs.len() - 2)); }
            (lines.join("\n"), format!("Default destination — {} in use.", pluralize(dirs.len(), "source folder")), "SOURCE".into())
        }
    }

    fn render_destination(&self, cx: &mut Context<Self>) -> Div {
        let (text, helper, badge) = self.destination_text();
        let custom = self.custom_output_dir.is_some();
        div()
            .rounded(px(12.0)).bg(CARD).border_1().border_color(CARD_BORDER)
            .p(px(20.0)).flex().flex_col().gap(px(10.0))
            .child(
                div().flex().items_center().gap(px(10.0))
                    .child(
                        div().size(px(34.0)).rounded(px(8.0)).bg(INSET).border_1().border_color(INSET_BORDER)
                            .flex().items_center().justify_center().child(icon("folder", ACCENT, 17.0)),
                    )
                    .child(
                        div().flex().flex_col()
                            .child(div().text_base().font_weight(gpui::FontWeight::SEMIBOLD).text_color(TEXT_STRONG).child("Destination"))
                            .child(div().text_xs().text_color(FAINT).child("Where converted files land")),
                    ),
            )
            .child(
                div().rounded(px(9.0)).bg(INSET).border_1().border_color(INSET_BORDER).p(px(12.0))
                    .flex().flex_col().gap(px(6.0))
                    .child(
                        div().flex().items_center()
                            .child(div().text_xs().text_color(FAINT).child("ACTIVE DESTINATION"))
                            .child(div().flex_1())
                            .child(chip(badge, if custom { ACCENT } else { MUTED }, if custom { ACCENT.alpha(0.15) } else { INSET_BORDER.alpha(0.35) })),
                    )
                    .child(div().text_sm().text_color(if self.items.is_empty() && !custom { FAINT } else { TEXT }).child(text))
                    .child(div().text_xs().text_color(FAINT).child(helper)),
            )
            .child(
                div().flex().gap(px(8.0))
                    .child(self.secondary_button("choose-folder", "Choose folder", "folder-open", !self.running, cx, |this, _w, cx| this.choose_output_dir(cx)))
                    .child(self.icon_button("reset-folder", "rotate-ccw", custom && !self.running, cx, |this, _w, cx| this.reset_output_dir(cx))),
            )
    }

    fn secondary_button<F>(&self, id: &'static str, text: &str, icon_name: &str, enabled: bool, cx: &mut Context<Self>, on_click: F) -> Stateful<Div>
    where F: Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static {
        let mut b = div()
            .id(id)
            .flex_1().h(px(36.0)).flex().items_center().justify_center().gap(px(8.0))
            .rounded(px(8.0)).text_sm()
            .when(enabled, |this| this.bg(rgb(0x2E2E32)).border_1().border_color(INSET_BORDER).text_color(TEXT).cursor_pointer().hover(|this| this.bg(rgb(0x3A3A3E))))
            .when(!enabled, |this| this.bg(INSET).text_color(FAINT))
            .child(icon(icon_name, if enabled { TEXT } else { FAINT }, 15.0))
            .child(text.to_string());
        if enabled {
            b = b.on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| on_click(this, window, cx)));
        }
        b
    }

    fn icon_button<F>(&self, id: &'static str, icon_name: &str, enabled: bool, cx: &mut Context<Self>, on_click: F) -> Stateful<Div>
    where F: Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static {
        let mut b = div()
            .id(id)
            .size(px(36.0)).rounded(px(8.0))
            .flex().items_center().justify_center()
            .when(enabled, |this| this.bg(rgb(0x2E2E32)).border_1().border_color(INSET_BORDER).cursor_pointer().hover(|this| this.bg(rgb(0x3A3A3E))))
            .when(!enabled, |this| this.bg(INSET).border_1().border_color(INSET_BORDER))
            .child(icon(icon_name, if enabled { MUTED } else { FAINT }, 16.0));
        if enabled {
            b = b.on_click(cx.listener(move |this, _ev: &ClickEvent, window, cx| on_click(this, window, cx)));
        }
        b
    }

    fn render_convert_card(&self, cx: &mut Context<Self>) -> Div {
        let actionable = self.actionable();
        let failed_only = !actionable.is_empty() && actionable.iter().all(|u| self.item(*u).map(|i| i.status == Status::Failed).unwrap_or(false));
        let (btn_text, btn_icon, btn_enabled): (String, &str, bool) = if self.running {
            if self.cancelling { ("Cancelling…".into(), "x", false) } else { ("Cancel conversion".into(), "x", true) }
        } else if self.items.is_empty() {
            ("Add files to convert".into(), "zap", false)
        } else if actionable.is_empty() {
            ("All converted".into(), "check-circle", false)
        } else if failed_only {
            (format!("Retry {}", pluralize(actionable.len(), "failed file")), "rotate-ccw", true)
        } else {
            (format!("Convert {}", pluralize(actionable.len(), "file")), "zap", true)
        };
        let danger = self.running && !self.cancelling;
        let bar_color = match self.bar_state {
            BarState::Idle => ACCENT,
            BarState::Done => SUCCESS,
            BarState::Error => DANGER,
        };
        let show_open = !self.running && self.items.iter().any(|i| i.status == Status::Done && i.output.is_some());

        let mut card = div()
            .rounded(px(12.0)).bg(CARD).border_1().border_color(CARD_BORDER)
            .p(px(20.0)).flex().flex_col().gap(px(9.0))
            .child(div().text_base().font_weight(gpui::FontWeight::SEMIBOLD).text_color(TEXT_STRONG).child("Convert"))
            .child(
                div().flex().items_start().gap(px(8.0))
                    .child(
                        div().flex_1().min_w(px(0.0)).flex().flex_col()
                            .child(div().text_sm().text_color(TEXT).child(self.summary_title.clone()))
                            .child(div().text_xs().text_color(FAINT).child(self.summary_meta.clone())),
                    )
                    .child(div().text_sm().text_color(MUTED).child(format!("{}%", (self.overall * 100.0).round() as i64))),
            )
            .child(
                div().w_full().h(px(10.0)).rounded_full().bg(INSET).overflow_hidden()
                    .child(div().h_full().w(relative(self.overall as f32)).rounded_full().bg(bar_color)),
            )
            .child(
                div().flex().items_center().gap(px(8.0))
                    .child(div().flex_1().min_w(px(0.0)).truncate().text_xs().text_color(MUTED).child(self.progress_status.clone()))
                    .when(!self.progress_detail.is_empty(), |this| this.child(div().text_xs().text_color(FAINT).child(self.progress_detail.clone()))),
            );

        if let Some((title, detail)) = &self.error_banner {
            card = card.child(
                div().flex().gap(px(8.0)).rounded(px(9.0)).p(px(11.0))
                    .bg(DANGER.alpha(0.10)).border_1().border_color(DANGER.alpha(0.45))
                    .child(div().pt(px(1.0)).child(icon("alert-triangle", DANGER, 16.0)))
                    .child(
                        div().flex_1().min_w(px(0.0)).flex().flex_col().gap(px(2.0))
                            .child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).text_color(DANGER_SOFT).child(title.clone()))
                            .child(div().text_xs().text_color(TEXT).child(shorten(detail, 190))),
                    ),
            );
        }

        let mut button = div()
            .id("convert-btn")
            .w_full().h(px(48.0)).flex().items_center().justify_center().gap(px(8.0))
            .rounded(px(10.0)).text_sm().font_weight(gpui::FontWeight::BOLD);
        button = if danger {
            button.bg(rgb(0x3A1F22)).border_1().border_color(DANGER.alpha(0.6)).text_color(DANGER_SOFT)
        } else if btn_enabled {
            button.bg(ACCENT).text_color(ACCENT_INK).cursor_pointer().hover(|this| this.bg(ACCENT_HOVER))
        } else {
            button.bg(rgb(0x1F3A37)).text_color(FAINT)
        };
        button = button
            .child(icon(btn_icon, if danger { DANGER_SOFT } else if btn_enabled { ACCENT_INK } else { FAINT }, 17.0))
            .child(btn_text);
        if btn_enabled {
            button = button.on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.on_convert_clicked(cx)));
        }
        card = card.child(button);

        if show_open {
            card = card.child(self.secondary_button("open-output", "Open output folder", "folder-open", true, cx, |this, _w, cx| {
                let folder = this.custom_output_dir.clone().or_else(|| {
                    this.items.iter().rev().find(|i| i.status == Status::Done).and_then(|i| i.output.clone()).and_then(|o| o.parent().map(|p| p.to_path_buf()))
                });
                if let Some(folder) = folder { this.open_folder(&folder); }
                cx.notify();
            }));
        }

        card.child(
            div().flex().items_center().justify_center().gap(px(6.0)).pt(px(2.0))
                .child(icon("shield-check", FAINT, 13.0))
                .child(div().text_xs().text_color(FAINT).child("Existing files are never overwritten.")),
        )
    }

    // ------------------------------------------------------------- history page

    fn render_history(&mut self, cx: &mut Context<Self>) -> Div {
        let total = self.history_counts.total;
        let mut page = div()
            .flex().flex_col().gap(px(16.0))
            .p(px(26.0)).size_full()
            .child(
                div().flex().items_end().gap(px(12.0))
                    .child(
                        div().flex().flex_col().gap(px(3.0))
                            .child(div().text_2xl().font_weight(gpui::FontWeight::BOLD).text_color(TEXT_STRONG).child("History"))
                            .child(div().text_sm().text_color(MUTED).child("Every conversion is logged locally, so you can retrace your steps anytime.")),
                    )
                    .child(div().flex_1())
                    .child(self.ghost_button("history-clear", "Clear history", total > 0, cx, |this, _w, cx| {
                        if this.history_counts.total > 0 {
                            this.confirm_clear = true;
                            cx.notify();
                        }
                    })),
            );

        if self.confirm_clear {
            page = page.child(
                div().flex().items_center().gap(px(10.0)).rounded(px(10.0)).p(px(12.0))
                    .bg(DANGER.alpha(0.10)).border_1().border_color(DANGER.alpha(0.45))
                    .child(div().flex_1().child(format!("Delete all {}? Converted files on disk won't be touched.", pluralize(total as usize, "history record"))))
                    .child(
                        div().id("clear-confirm").px(px(12.0)).py(px(6.0)).rounded(px(7.0))
                            .bg(DANGER).text_color(rgb(0x1A0505)).font_weight(gpui::FontWeight::SEMIBOLD).text_sm().cursor_pointer()
                            .child("Delete all")
                            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                                match &this.store {
                                    Some(store) => match store.clear() {
                                        Ok(()) => {
                                            this.confirm_clear = false;
                                            this.reload_history();
                                            this.show_toast("info", "History cleared", "Your conversion log has been removed from this device.", 5500);
                                        }
                                        Err(e) => this.show_toast("error", "Couldn't clear history", e.to_string(), 7000),
                                    },
                                    None => {}
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div().id("clear-cancel").px(px(12.0)).py(px(6.0)).rounded(px(7.0))
                            .bg(CARD).border_1().border_color(INSET_BORDER).text_sm().cursor_pointer()
                            .child("Cancel")
                            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                                this.confirm_clear = false;
                                cx.notify();
                            })),
                    ),
            );
        }

        page = page
            .child(
                div().flex().gap(px(14.0))
                    .child(self.stat_card("All conversions", "layers", ACCENT, self.history_counts.total))
                    .child(self.stat_card("Completed", "check-circle", SUCCESS, self.history_counts.success))
                    .child(self.stat_card("Failed", "alert-triangle", DANGER, self.history_counts.failed)),
            )
            .child(self.history_table(cx));
        page
    }

    fn stat_card(&self, title: &str, icon_name: &str, color: gpui::Rgba, value: i64) -> Div {
        div()
            .flex_1().h(px(98.0)).flex().items_center().gap(px(14.0))
            .px(px(18.0)).rounded(px(12.0)).bg(CARD).border_1().border_color(CARD_BORDER)
            .child(
                div().size(px(46.0)).rounded(px(10.0)).bg(color.alpha(0.14))
                    .flex().items_center().justify_center().child(icon(icon_name, color, 21.0)),
            )
            .child(
                div().flex().flex_col()
                    .child(div().text_2xl().font_weight(gpui::FontWeight::BOLD).text_color(color).child(fmt_num(value)))
                    .child(div().text_xs().text_color(FAINT).child(title.to_string())),
            )
    }

    fn history_table(&mut self, cx: &mut Context<Self>) -> Div {
        let total = self.history_counts.total;
        let count_text = if total > self.history_entries.len() as i64 {
            format!("Showing latest {} of {}", fmt_num(self.history_entries.len() as i64), fmt_num(total))
        } else if total > 0 {
            pluralize(total as usize, "record")
        } else {
            "No records yet".into()
        };
        let mut card = div()
            .flex_1().min_h(px(0.0)).flex().flex_col()
            .rounded(px(12.0)).bg(CARD).border_1().border_color(CARD_BORDER)
            .p(px(16.0))
            .child(
                div().flex().items_center().gap(px(10.0)).pb(px(8.0))
                    .child(div().text_base().font_weight(gpui::FontWeight::SEMIBOLD).text_color(TEXT_STRONG).child("Recent activity"))
                    .child(div().text_xs().text_color(FAINT).child(count_text))
                    .child(div().flex_1())
                    .child(div().text_xs().text_color(FAINT).child("Stored locally on this device")),
            );

        if self.history_entries.is_empty() {
            card = card.child(
                div().flex_1().flex().flex_col().items_center().justify_center().gap(px(6.0))
                    .child(
                        div().size(px(78.0)).rounded(px(18.0)).bg(INSET).border_1().border_color(INSET_BORDER)
                            .flex().items_center().justify_center().child(icon("history", ACCENT, 32.0)),
                    )
                    .child(div().mt(px(12.0)).text_lg().font_weight(gpui::FontWeight::SEMIBOLD).text_color(TEXT_STRONG).child("No conversions yet"))
                    .child(div().text_sm().text_color(MUTED).child("Convert a file and it will show up here — with its timestamp,"))
                    .child(div().text_sm().text_color(MUTED).child("target format and status — even after you restart Transmute."))
                    .child(
                        div().id("empty-convert").mt(px(12.0)).h(px(38.0)).flex().items_center().gap(px(8.0))
                            .px(px(16.0)).rounded(px(9.0)).bg(ACCENT).text_color(ACCENT_INK)
                            .font_weight(gpui::FontWeight::SEMIBOLD).text_sm().cursor_pointer()
                            .hover(|this| this.bg(ACCENT_HOVER))
                            .child(icon("zap", ACCENT_INK, 15.0))
                            .child("Convert a file")
                            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| {
                                this.page = Page::Convert;
                                cx.notify();
                            })),
                    ),
            );
            return card;
        }

        let header = div()
            .flex().items_center().gap(px(10.0)).px(px(8.0)).py(px(6.0))
            .border_b_1().border_color(INSET_BORDER)
            .child(div().w(px(108.0)).text_xs().text_color(FAINT).child("STATUS"))
            .child(div().flex_1().text_xs().text_color(FAINT).child("FILE"))
            .child(div().w(px(160.0)).text_xs().text_color(FAINT).child("CONVERSION"))
            .child(div().w(px(158.0)).text_xs().text_color(FAINT).child("WHEN"))
            .child(div().flex_1().text_xs().text_color(FAINT).child("DESTINATION"))
            .child(div().w(px(96.0)));
        let mut list = div()
            .id("history-scroll")
            .flex_1().min_h(px(0.0)).overflow_y_scroll()
            .flex().flex_col()
            .child(header);
        let entries_snapshot = self.history_entries.clone();
        for entry in &entries_snapshot {
            list = list.child(self.history_row(entry, cx));
        }
        card.child(list)
    }

    fn history_row(&self, entry: &HistoryEntry, cx: &mut Context<Self>) -> Div {
        let success = entry.status == HIST_SUCCESS;
        let (date, time) = split_timestamp(&entry.created_at);
        let folder = entry.output_folder();
        let can_open = !entry.output_path.is_empty() && folder.exists();
        let sub = if success {
            format!("{} source  ·  {} output", entry.source_format.to_uppercase(), human_size(entry.output_size.max(0) as u64))
        } else {
            format!("{} source  ·  not converted", entry.source_format.to_uppercase())
        };
        let mut open_btn = div()
            .id(format!("hist-open-{}", entry.id))
            .h(px(28.0)).flex().items_center().gap(px(4.0)).px(px(10.0)).rounded(px(6.0))
            .text_xs().text_sm();
        open_btn = if can_open {
            open_btn.bg(rgb(0x2E2E32)).border_1().border_color(INSET_BORDER).text_color(TEXT).cursor_pointer().hover(|this| this.bg(rgb(0x3A3A3E)))
        } else {
            open_btn.bg(INSET).text_color(FAINT)
        };
        open_btn = open_btn.child(icon("folder-open", if can_open { TEXT } else { FAINT }, 13.0)).child("Open");
        if can_open {
            let folder_clone = folder.clone();
            open_btn = open_btn.on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                this.open_folder(&folder_clone);
                cx.notify();
            }));
        }
        div()
            .h(px(60.0)).flex().items_center().gap(px(10.0)).px(px(8.0))
            .border_b_1().border_color(INSET)
            .child(
                div().w(px(108.0))
                    .child(chip(if success { "SUCCESS" } else { "FAILED" }, if success { SUCCESS } else { DANGER }, if success { SUCCESS } else { DANGER }.alpha(0.14))),
            )
            .child(
                div().flex_1().min_w(px(0.0)).flex().flex_col()
                    .child(div().text_sm().text_color(TEXT).truncate().child(entry.source_name.clone()))
                    .child(div().text_xs().text_color(FAINT).truncate().child(sub)),
            )
            .child(
                div().w(px(160.0)).flex().items_center().gap(px(7.0))
                    .child(div().text_sm().text_color(TEXT).child(label_of(&entry.source_format)))
                    .child(div().text_color(FAINT).child("→"))
                    .child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).text_color(TEXT_STRONG).child(label_of(&entry.target_format))),
            )
            .child(
                div().w(px(158.0)).flex().flex_col()
                    .child(div().text_sm().text_color(TEXT).child(date))
                    .child(div().text_xs().text_color(FAINT).child(time)),
            )
            .child(
                div().flex_1().min_w(px(0.0)).flex().items_center().gap(px(6.0))
                    .child(icon("folder", FAINT, 14.0))
                    .child(div().text_xs().text_color(MUTED).truncate().child(if entry.output_path.is_empty() { "—".to_string() } else { folder.display().to_string() })),
            )
            .child(div().w(px(96.0)).flex().justify_end().child(open_btn))
    }
}

fn probe_name(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

fn shorten(s: &str, max: usize) -> String {
    let compact: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() > max {
        format!("{}…", compact.chars().take(max - 1).collect::<String>().trim_end())
    } else {
        compact
    }
}

fn fmt_num(mut n: i64) -> String {
    if n < 0 { return n.to_string(); }
    let mut parts: Vec<String> = Vec::new();
    while n >= 1000 {
        parts.push(format!("{:03}", n % 1000));
        n /= 1000;
    }
    parts.push(n.to_string());
    parts.reverse();
    parts.join(",")
}

fn split_timestamp(s: &str) -> (String, String) {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    if s.len() >= 19 {
        if let (Ok(y), Ok(mo), Ok(d)) = (s[0..4].parse::<u32>(), s[5..7].parse::<u32>(), s[8..10].parse::<u32>()) {
            if (1..=12).contains(&mo) {
                return (format!("{d:02} {} {y}", MONTHS[(mo - 1) as usize]), s[11..19].to_string());
            }
        }
    }
    (s.to_string(), String::new())
}
