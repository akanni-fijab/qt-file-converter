//! AI upscale page: a GNOME-Upscaler-style workflow (pick an image, choose a
//! model and scale, upscale, compare). The heavy lifting lives in
//! `transmute_core::upscale`; this file is state, event handling and layout.

use super::*;
use gpui::{img, ObjectFit, StyledImage};
use std::sync::mpsc::TryRecvError;
use transmute_core::upscale::{
    detect_upscaler, install_upscaler, output_dimensions, probe_image_size, spawn_upscale,
    unique_upscale_output, is_animated_gif, probe_gif_frames, UpscaleEngine, UpscaleEvent, UpscaleJob, UpscaleModel, UPSCALE_SCALES,
    UPSCALE_TARGETS,
};

pub(super) enum EngineState {
    Detecting,
    Missing,
    Ready(UpscaleEngine),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum UpPhase {
    Idle,
    Running,
    Done,
    Failed,
}

enum InstallMsg {
    Status(String),
    Finished(Result<UpscaleEngine, String>),
}

pub(super) struct UpscaleState {
    pub engine: EngineState,
    pub installing: bool,
    pub install_status: String,
    pub install_error: Option<String>,
    pub source: Option<PathBuf>,
    pub source_dims: Option<(u32, u32)>,
    pub source_bytes: u64,
    /// Frame count when the source is an animated GIF.
    pub source_frames: Option<u32>,
    pub model: UpscaleModel,
    pub scale: u32,
    pub target: &'static str,
    pub phase: UpPhase,
    pub progress: f64,
    pub stage: String,
    pub error: Option<String>,
    pub output: Option<PathBuf>,
    pub output_dims: Option<(u32, u32)>,
    pub output_bytes: u64,
    pub cancel: Option<Arc<AtomicBool>>,
    pub cancelling: bool,
    pub show_original: bool,
    pub task: Option<Task<()>>,
    pub install_task: Option<Task<()>>,
}

impl Default for UpscaleState {
    fn default() -> Self {
        Self {
            engine: EngineState::Detecting,
            installing: false,
            install_status: String::new(),
            install_error: None,
            source: None,
            source_dims: None,
            source_bytes: 0,
            source_frames: None,
            model: UpscaleModel::Photo,
            scale: 4,
            target: "png",
            phase: UpPhase::Idle,
            progress: 0.0,
            stage: String::new(),
            error: None,
            output: None,
            output_dims: None,
            output_bytes: 0,
            cancel: None,
            cancelling: false,
            show_original: false,
            task: None,
            install_task: None,
        }
    }
}

impl UpscaleState {
    pub fn is_running(&self) -> bool {
        self.phase == UpPhase::Running
    }
}

fn dims_label(d: (u32, u32)) -> String {
    format!("{} × {}", d.0, d.1)
}

impl TransmuteView {
    // ------------------------------------------------------------- state

    pub(super) fn up_set_engine(&mut self, engine: Option<UpscaleEngine>) {
        self.up.engine = match engine {
            Some(e) => EngineState::Ready(e),
            None => EngineState::Missing,
        };
    }

    fn up_engine(&self) -> Option<UpscaleEngine> {
        match &self.up.engine {
            EngineState::Ready(e) => Some(e.clone()),
            _ => None,
        }
    }

    pub(super) fn up_reset_result(&mut self) {
        if self.up.phase == UpPhase::Running { return; }
        self.up.phase = UpPhase::Idle;
        self.up.progress = 0.0;
        self.up.stage.clear();
        self.up.error = None;
        self.up.output = None;
        self.up.output_dims = None;
        self.up.output_bytes = 0;
        self.up.show_original = false;
    }

    pub(super) fn up_set_source(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.up.is_running() {
            self.show_toast("info", "Upscale in progress", "Wait for it to finish or cancel it before choosing another image.", 5500);
            cx.notify();
            return;
        }
        let candidate = paths.into_iter().find(|p| {
            p.is_file() && formats::format_for_path(p).map(|f| f.category == Category::Image).unwrap_or(false)
        });
        let Some(path) = candidate else {
            self.show_toast("error", "That isn't an image", "Choose a PNG, JPG, WebP, TIFF, BMP, GIF, AVIF or HEIC image.", 5500);
            cx.notify();
            return;
        };
        if let Some(parent) = path.parent() { self.last_dir = parent.to_path_buf(); }
        self.up_reset_result();
        self.up.source_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        self.up.source_dims = None;
        self.up.source_frames = None;
        if self.up.target == "gif" { self.up.target = "png"; }
        self.up.source = Some(path.clone());

        if let Some(backends) = self.backends.clone() {
            let probe_path = path.clone();
            let bg = cx.background_executor().spawn(async move {
                let dims = probe_image_size(&backends, &probe_path);
                let frames = if is_animated_gif(&backends, &probe_path) { probe_gif_frames(&backends, &probe_path) } else { None };
                (dims, frames)
            });
            cx.spawn(async move |this, cx| {
                let (dims, frames) = bg.await;
                let _ = this.update(cx, |this, cx| {
                    if this.up.source.as_deref() == Some(path.as_path()) {
                        this.up.source_dims = dims;
                        this.up.source_frames = frames;
                        if frames.is_some() { this.up.target = "gif"; }
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    pub(super) fn choose_upscale_image(&mut self, cx: &mut Context<Self>) {
        if self.up.is_running() {
            self.show_toast("info", "Upscale in progress", "Wait for it to finish or cancel it before choosing another image.", 5500);
            cx.notify();
            return;
        }
        if self.prompt_open { return; }
        self.prompt_open = true;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose an image to upscale".into()),
        });
        cx.spawn(async move |this, cx| match rx.await {
            Ok(Ok(Some(paths))) => {
                let _ = this.update(cx, |this, cx| {
                    this.prompt_open = false;
                    this.up_set_source(paths, cx);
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
        })
        .detach();
    }

    pub(super) fn cancel_upscale(&mut self, cx: &mut Context<Self>) {
        if let Some(flag) = &self.up.cancel { flag.store(true, Ordering::Relaxed); }
        if self.up.is_running() { self.up.cancelling = true; }
        cx.notify();
    }

    fn up_destination(&self) -> Option<PathBuf> {
        self.custom_output_dir.clone().or_else(|| self.up.source.as_ref().and_then(|s| s.parent().map(|p| p.to_path_buf())))
    }

    pub(super) fn on_upscale_clicked(&mut self, cx: &mut Context<Self>) {
        if self.up.is_running() {
            self.cancel_upscale(cx);
        } else {
            self.start_upscale(cx);
        }
    }

    fn start_upscale(&mut self, cx: &mut Context<Self>) {
        if self.up.is_running() { return; }
        let Some(engine) = self.up_engine() else { return };
        let Some(backends) = self.backends.clone() else { return };
        let Some(source) = self.up.source.clone() else { return };
        if !source.is_file() {
            self.show_toast("error", "Image not found", format!("{} no longer exists.", source.display()), 6500);
            cx.notify();
            return;
        }
        let Some(dest) = self.up_destination() else { return };
        if let Err(e) = std::fs::create_dir_all(&dest) {
            self.show_toast("error", "Can't use that destination folder", e.to_string(), 8500);
            cx.notify();
            return;
        }
        {
            use std::os::unix::fs::PermissionsExt;
            let writable = std::fs::metadata(&dest).map(|m| m.permissions().mode() & 0o222 != 0).unwrap_or(false);
            if !writable {
                self.show_toast("error", "Destination isn't writable", format!("Choose another folder instead of {}.", dest.display()), 8500);
                cx.notify();
                return;
            }
        }
        let stem = source.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let output = unique_upscale_output(&dest, &stem, self.up.scale, self.up.target);
        let job = UpscaleJob {
            source,
            model: self.up.model,
            scale: self.up.scale,
            target: self.up.target.to_string(),
            output,
        };

        self.up.phase = UpPhase::Running;
        self.up.progress = 0.0;
        self.up.stage = "Starting…".into();
        self.up.error = None;
        self.up.output = None;
        self.up.output_dims = None;
        self.up.show_original = false;
        self.up.cancelling = false;
        self.open_dropdown = None;
        let cancel = Arc::new(AtomicBool::new(false));
        self.up.cancel = Some(cancel.clone());

        let rx = spawn_upscale(engine, backends, job, cancel);
        let task = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(60)).await;
            let mut events: Vec<UpscaleEvent> = Vec::new();
            let mut disconnected = false;
            loop {
                match rx.try_recv() {
                    Ok(ev) => events.push(ev),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => { disconnected = true; break; }
                }
            }
            if disconnected && !events.iter().any(|e| matches!(e, UpscaleEvent::Finished { .. })) {
                events.push(UpscaleEvent::Finished { success: false, output: None, error: "The upscaler stopped unexpectedly.".into(), cancelled: false, duration_ms: 0 });
            }
            if events.is_empty() { continue; }
            let done = events.iter().any(|e| matches!(e, UpscaleEvent::Finished { .. }));
            let updated = this.update(cx, |this, cx| {
                for ev in events { this.handle_up_event(ev, cx); }
                cx.notify();
            });
            if updated.is_err() || done { break; }
        });
        self.up.task = Some(task);
        cx.notify();
    }

    fn handle_up_event(&mut self, ev: UpscaleEvent, _cx: &mut Context<Self>) {
        match ev {
            UpscaleEvent::Stage(s) => self.up.stage = s,
            UpscaleEvent::Progress(p) => {
                if self.up.is_running() && p > self.up.progress { self.up.progress = p; }
            }
            UpscaleEvent::Finished { success, output, error, cancelled, duration_ms } => {
                self.up.cancel = None;
                self.up.cancelling = false;
                let Some(source) = self.up.source.clone() else { self.up.phase = UpPhase::Idle; return };
                let src_fmt = formats::format_for_path(&source).map(|f| f.id.to_string()).unwrap_or_default();
                let target_fmt = format!("upscale-{}x-{}", self.up.scale, self.up.target);
                if cancelled {
                    self.up.phase = UpPhase::Idle;
                    self.up.progress = 0.0;
                    self.up.stage.clear();
                    self.show_toast("info", "Upscale cancelled", "Nothing was saved.", 4500);
                } else if success {
                    let size = output.as_ref().and_then(|o| std::fs::metadata(o).ok()).map(|m| m.len()).unwrap_or(0);
                    self.up.phase = UpPhase::Done;
                    self.up.progress = 1.0;
                    self.up.stage = "Done".into();
                    self.up.output_bytes = size;
                    self.up.output_dims = self.up.source_dims.map(|(w, h)| output_dimensions(w, h, self.up.scale));
                    self.up.output = output.clone();
                    self.up.show_original = false;
                    self.record_upscale_history(&source, &src_fmt, &target_fmt, output.as_deref(), HIST_SUCCESS, "", duration_ms, size);
                    let name = output.as_deref().map(probe_name).unwrap_or_default();
                    self.show_toast("success", "Upscale complete", format!("Saved {name}"), 6000);
                } else {
                    let message = if error.is_empty() { "Upscaling failed.".to_string() } else { error };
                    self.up.phase = UpPhase::Failed;
                    self.up.error = Some(message.clone());
                    self.record_upscale_history(&source, &src_fmt, &target_fmt, None, HIST_FAILED, &message, duration_ms, 0);
                    self.show_toast("error", "Couldn't upscale the image", shorten(&message, 280), 10000);
                }
                self.reload_history();
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record_upscale_history(&mut self, source: &Path, src_fmt: &str, target_fmt: &str, output: Option<&Path>, status: &str, error: &str, duration_ms: u64, size: u64) {
        let Some(store) = &self.store else { return };
        let _ = store.record(&RecordParams {
            source_path: source,
            source_format: src_fmt,
            target_format: target_fmt,
            output_path: output,
            status,
            error,
            duration_ms: duration_ms as i64,
            output_size: size as i64,
            created_at: None,
        });
    }

    fn install_engine(&mut self, cx: &mut Context<Self>) {
        if self.up.installing { return; }
        self.up.installing = true;
        self.up.install_error = None;
        self.up.install_status = "Starting download…".into();
        let (tx, rx) = mpsc::channel::<InstallMsg>();
        std::thread::spawn(move || {
            let status_tx = tx.clone();
            let result = install_upscaler(&|s| { let _ = status_tx.send(InstallMsg::Status(s.to_string())); });
            let _ = tx.send(InstallMsg::Finished(result));
        });
        let task = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(120)).await;
            let mut msgs: Vec<InstallMsg> = Vec::new();
            let mut disconnected = false;
            loop {
                match rx.try_recv() {
                    Ok(m) => msgs.push(m),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => { disconnected = true; break; }
                }
            }
            if disconnected && !msgs.iter().any(|m| matches!(m, InstallMsg::Finished(_))) {
                msgs.push(InstallMsg::Finished(Err("The installer stopped unexpectedly.".into())));
            }
            if msgs.is_empty() { continue; }
            let done = msgs.iter().any(|m| matches!(m, InstallMsg::Finished(_)));
            let updated = this.update(cx, |this, cx| {
                for m in msgs {
                    match m {
                        InstallMsg::Status(s) => this.up.install_status = s,
                        InstallMsg::Finished(Ok(engine)) => {
                            this.up.installing = false;
                            this.up.engine = EngineState::Ready(engine);
                            this.show_toast("success", "AI engine installed", "Real-ESRGAN is ready to upscale images.", 5500);
                        }
                        InstallMsg::Finished(Err(e)) => {
                            this.up.installing = false;
                            this.up.install_error = Some(e.clone());
                            this.show_toast("error", "Couldn't install the AI engine", shorten(&e, 240), 9000);
                        }
                    }
                }
                cx.notify();
            });
            if updated.is_err() || done { break; }
        });
        self.up.install_task = Some(task);
        cx.notify();
    }

    /// Re-detect after the user installs the engine by other means.
    #[allow(dead_code)]
    pub(super) fn up_redetect(&mut self) {
        self.up_set_engine(detect_upscaler());
    }

    // ------------------------------------------------------------- widgets

    fn segmented<F>(&self, id: &'static str, options: Vec<(String, bool)>, enabled: bool, cx: &mut Context<Self>, on_pick: F) -> Div
    where F: Fn(&mut Self, usize, &mut Context<Self>) + Clone + 'static {
        let mut row = div().flex().gap(px(4.0)).p(px(3.0)).rounded(px(9.0)).bg(INSET).border_1().border_color(INSET_BORDER);
        for (idx, (label, selected)) in options.into_iter().enumerate() {
            let f = on_pick.clone();
            let mut seg = div()
                .id(format!("{id}-{idx}"))
                .flex_1().h(px(32.0)).flex().items_center().justify_center()
                .rounded(px(7.0)).text_sm()
                .when(selected, |t| t.bg(ACCENT).text_color(ACCENT_INK).font_weight(gpui::FontWeight::SEMIBOLD))
                .when(!selected, |t| t.text_color(if enabled { MUTED } else { FAINT }));
            if enabled && !selected {
                seg = seg.cursor_pointer().hover(|t| t.bg(CARD).text_color(TEXT))
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| f(this, idx, cx)));
            }
            row = row.child(seg.child(label));
        }
        row
    }

    fn field_label(text: &str) -> Div {
        div().text_xs().text_color(FAINT).child(text.to_uppercase())
    }

    fn up_preview(&self, path: &Path) -> gpui::Img {
        img(path.to_path_buf())
            .object_fit(ObjectFit::Contain)
            .size_full()
            .with_fallback(|| {
                div().size_full().flex().flex_col().items_center().justify_center().gap(px(8.0))
                    .child(icon("image", FAINT, 40.0))
                    .child(div().text_sm().text_color(FAINT).child("No preview for this format"))
                    .into_any_element()
            })
    }

    // ------------------------------------------------------------- page

    pub(super) fn render_upscale(&self, cx: &mut Context<Self>) -> Div {
        div()
            .size_full()
            .flex().flex_row().gap(px(18.0))
            .p(px(24.0))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _w, cx| {
                this.up_set_source(paths.paths().to_vec(), cx);
            }))
            .child(
                div().flex_1().min_w(px(0.0)).flex().flex_col()
                    .child(if self.up.source.is_some() { self.render_up_canvas(cx) } else { self.render_up_dropzone(cx).into_any_element() }),
            )
            .child(
                div().id("up-side").w(px(364.0)).flex_shrink_0().flex().flex_col().gap(px(12.0))
                    .overflow_y_scroll()
                    .child(self.render_up_controls(cx)),
            )
    }

    fn render_up_dropzone(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let locked = self.up.is_running();
        let mut b = div()
            .id("up-browse")
            .h(px(42.0)).flex().items_center().justify_center().gap(px(8.0))
            .px(px(18.0)).rounded(px(9.0)).text_sm().font_weight(gpui::FontWeight::SEMIBOLD)
            .bg(ACCENT).text_color(ACCENT_INK).cursor_pointer().hover(|this| this.bg(ACCENT_HOVER))
            .child(icon("folder-open", ACCENT_INK, 16.0))
            .child("Choose image");
        if !locked {
            b = b.on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.choose_upscale_image(cx)));
        }
        div()
            .id("up-dropzone")
            .flex_1().min_h(px(300.0))
            .rounded(px(14.0))
            .border_1().border_dashed().border_color(INSET_BORDER)
            .bg(INSET)
            .cursor_pointer()
            .drag_over::<ExternalPaths>(|style, _p, _w, _cx| style.border_color(ACCENT).bg(rgb(0x0E2A27)))
            .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.choose_upscale_image(cx)))
            .child(
                div().size_full().flex().flex_col().items_center().justify_center().p(px(28.0)).gap(px(6.0))
                    .child(
                        div().size(px(68.0)).rounded(px(16.0)).bg(CARD).border_1().border_color(INSET_BORDER)
                            .flex().items_center().justify_center().child(icon("sparkles", ACCENT, 30.0)),
                    )
                    .child(div().mt(px(10.0)).text_xl().font_weight(gpui::FontWeight::BOLD).text_color(TEXT_STRONG).child("Drop an image to upscale"))
                    .child(div().text_sm().text_color(MUTED).child("AI super-resolution rebuilds real detail instead of stretching pixels."))
                    .child(div().mt(px(12.0)).child(b))
                    .child(div().mt(px(14.0)).text_xs().text_color(FAINT).child("PNG · JPG · WebP · TIFF · BMP · GIF · AVIF · HEIC")),
            )
    }

    fn render_up_canvas(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let source = self.up.source.clone().unwrap_or_default();
        let name = probe_name(&source);
        let done = self.up.phase == UpPhase::Done && self.up.output.is_some();
        let showing_original = !done || self.up.show_original;
        let shown_path: PathBuf = if showing_original { source.clone() } else { self.up.output.clone().unwrap_or_else(|| source.clone()) };
        let locked = self.up.is_running();

        let mut meta = Vec::new();
        if showing_original {
            if let Some(d) = self.up.source_dims { meta.push(dims_label(d)); }
            meta.push(human_size(self.up.source_bytes));
        } else {
            if let Some(d) = self.up.output_dims { meta.push(dims_label(d)); }
            meta.push(human_size(self.up.output_bytes));
        }

        let mut header = div().flex().items_center().gap(px(10.0)).pb(px(10.0))
            .child(
                div().flex().flex_col().min_w(px(0.0)).flex_1()
                    .child(div().text_base().font_weight(gpui::FontWeight::SEMIBOLD).text_color(TEXT_STRONG).truncate().child(
                        if showing_original { name.clone() } else { probe_name(self.up.output.as_deref().unwrap_or(&source)) },
                    ))
                    .child(div().text_xs().text_color(FAINT).child(format!(
                        "{}  ·  {}",
                        if showing_original { "Original" } else { "Upscaled" },
                        meta.join("  ·  ")
                    ))),
            );
        if done {
            header = header.child(self.segmented(
                "up-compare",
                vec![("Original".into(), self.up.show_original), ("Upscaled".into(), !self.up.show_original)],
                true,
                cx,
                |this, idx, cx| { this.up.show_original = idx == 0; cx.notify(); },
            ).w(px(210.0)));
        }
        header = header.child(self.ghost_button("up-change", "Change image", !locked, cx, |this, _w, cx| this.choose_upscale_image(cx)));

        let mut stage = div()
            .id("up-stage")
            .flex_1().min_h(px(0.0)).relative()
            .rounded(px(10.0)).bg(INSET).border_1().border_color(INSET_BORDER)
            .overflow_hidden()
            .drag_over::<ExternalPaths>(|style, _p, _w, _cx| style.border_color(ACCENT))
            .p(px(8.0))
            .child(self.up_preview(&shown_path));
        if locked {
            let pct = (self.up.progress * 100.0).round() as i64;
            stage = stage.child(
                div().absolute().left(px(0.0)).right(px(0.0)).bottom(px(18.0)).flex().justify_center()
                    .child(
                        div().flex().items_center().gap(px(10.0)).px(px(16.0)).py(px(10.0)).rounded(px(10.0))
                            .bg(CARD).border_1().border_color(INSET_BORDER).shadow_lg()
                            .child(icon("sparkles", ACCENT, 16.0))
                            .child(div().text_sm().text_color(TEXT).child(self.up.stage.clone()))
                            .child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).text_color(ACCENT).child(format!("{pct}%"))),
                    ),
            );
        }
        div().flex_1().min_h(px(0.0)).flex().flex_col()
            .rounded(px(12.0)).bg(CARD).border_1().border_color(CARD_BORDER).p(px(14.0))
            .child(header)
            .child(stage)
            .into_any_element()
    }

    fn render_up_controls(&self, cx: &mut Context<Self>) -> Div {
        let mut col = div().flex().flex_col().gap(px(12.0));
        match &self.up.engine {
            EngineState::Detecting => {
                col = col.child(
                    div().rounded(px(12.0)).bg(CARD).border_1().border_color(CARD_BORDER).p(px(20.0))
                        .child(div().text_sm().text_color(MUTED).child("Checking for the AI engine…")),
                );
                return col;
            }
            EngineState::Missing => return col.child(self.render_up_install(cx)),
            EngineState::Ready(_) => {}
        }
        col.child(self.render_up_settings(cx))
            .child(self.render_up_destination(cx))
            .child(self.render_up_action(cx))
    }

    fn render_up_install(&self, cx: &mut Context<Self>) -> Div {
        let installing = self.up.installing;
        let mut btn = div()
            .id("up-install")
            .w_full().h(px(46.0)).flex().items_center().justify_center().gap(px(8.0))
            .rounded(px(10.0)).text_sm().font_weight(gpui::FontWeight::BOLD)
            .child(icon("download", if installing { FAINT } else { ACCENT_INK }, 17.0))
            .child(if installing { "Installing…" } else { "Download AI engine" });
        btn = if installing {
            btn.bg(rgb(0x1F3A37)).text_color(FAINT)
        } else {
            btn.bg(ACCENT).text_color(ACCENT_INK).cursor_pointer().hover(|t| t.bg(ACCENT_HOVER))
                .on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.install_engine(cx)))
        };
        let mut card = div()
            .rounded(px(12.0)).bg(CARD).border_1().border_color(CARD_BORDER)
            .p(px(20.0)).flex().flex_col().gap(px(12.0))
            .child(
                div().flex().items_center().gap(px(10.0))
                    .child(div().size(px(34.0)).rounded(px(8.0)).bg(INSET).border_1().border_color(INSET_BORDER)
                        .flex().items_center().justify_center().child(icon("sparkles", ACCENT, 17.0)))
                    .child(
                        div().flex().flex_col()
                            .child(div().text_base().font_weight(gpui::FontWeight::SEMIBOLD).text_color(TEXT_STRONG).child("AI engine needed"))
                            .child(div().text_xs().text_color(FAINT).child("Real-ESRGAN · runs on your GPU")),
                    ),
            )
            .child(div().text_sm().text_color(MUTED).child(
                "Upscaling uses Real-ESRGAN, a neural network that runs on your GPU through Vulkan. It's a one-time download of about 45 MB, kept in ~/.local/share/transmute.",
            ))
            .child(btn);
        if installing {
            card = card.child(div().text_xs().text_color(MUTED).child(self.up.install_status.clone()));
        }
        if let Some(e) = &self.up.install_error {
            card = card.child(
                div().flex().gap(px(8.0)).rounded(px(9.0)).p(px(11.0)).bg(DANGER.alpha(0.10)).border_1().border_color(DANGER.alpha(0.45))
                    .child(div().pt(px(1.0)).child(icon("alert-triangle", DANGER, 16.0)))
                    .child(div().flex_1().min_w(px(0.0)).text_xs().text_color(TEXT).child(shorten(e, 220))),
            );
        }
        card.child(div().text_xs().text_color(FAINT).child("Or run ./scripts/install-backends.sh from the source folder."))
    }

    fn render_up_settings(&self, cx: &mut Context<Self>) -> Div {
        let locked = self.up.is_running();
        let model_opts: Vec<(String, bool)> = UpscaleModel::ALL.iter().map(|m| (m.label().to_string(), *m == self.up.model)).collect();
        let scale_opts: Vec<(String, bool)> = UPSCALE_SCALES.iter().map(|s| (format!("{s}×"), *s == self.up.scale)).collect();
        let animated = self.up.source_frames.is_some();
        let fmt_opts: Vec<(String, bool)> = if animated {
            vec![("Animated GIF".to_string(), true)]
        } else {
            UPSCALE_TARGETS.iter().map(|t| (t.to_uppercase(), *t == self.up.target)).collect()
        };

        let result_line = match self.up.source_dims {
            Some((w, h)) => {
                let (ow, oh) = output_dimensions(w, h, self.up.scale);
                format!("{}  →  {}", dims_label((w, h)), dims_label((ow, oh)))
            }
            None if self.up.source.is_some() => "Reading image size…".to_string(),
            None => format!("Output is {}× larger in each direction", self.up.scale),
        };

        div()
            .rounded(px(12.0)).bg(CARD).border_1().border_color(CARD_BORDER)
            .p(px(16.0)).flex().flex_col().gap(px(8.0))
            .child(
                div().flex().items_center().gap(px(10.0))
                    .child(div().size(px(34.0)).rounded(px(8.0)).bg(INSET).border_1().border_color(INSET_BORDER)
                        .flex().items_center().justify_center().child(icon("sparkles", ACCENT, 17.0)))
                    .child(
                        div().flex().flex_col()
                            .child(div().text_base().font_weight(gpui::FontWeight::SEMIBOLD).text_color(TEXT_STRONG).child("AI Upscale"))
                            .child(div().text_xs().text_color(FAINT).child("Real-ESRGAN · runs on your GPU")),
                    ),
            )
            .child(Self::field_label("Image type"))
            .child(self.segmented("up-model", model_opts, !locked, cx, |this, idx, cx| {
                this.up.model = UpscaleModel::ALL[idx];
                this.up_reset_result();
                cx.notify();
            }))
            .child(div().text_xs().text_color(FAINT).child(self.up.model.hint()))
            .child(div().h(px(2.0)))
            .child(Self::field_label("Upscale by"))
            .child(self.segmented("up-scale", scale_opts, !locked, cx, |this, idx, cx| {
                this.up.scale = UPSCALE_SCALES[idx];
                this.up_reset_result();
                cx.notify();
            }))
            .child(div().h(px(2.0)))
            .child(Self::field_label("Save as"))
            .child(self.segmented("up-format", fmt_opts, !locked && !animated, cx, |this, idx, cx| {
                this.up.target = UPSCALE_TARGETS[idx];
                this.up_reset_result();
                cx.notify();
            }))
            .when(animated, |this| {
                this.child(div().text_xs().text_color(FAINT).child(format!(
                    "{} frames · every frame is upscaled, so it takes longer",
                    self.up.source_frames.unwrap_or(0)
                )))
            })
            .child(
                div().mt(px(4.0)).rounded(px(9.0)).bg(INSET).border_1().border_color(INSET_BORDER).px(px(12.0)).py(px(9.0))
                    .flex().items_center().gap(px(8.0))
                    .child(icon("image", MUTED, 15.0))
                    .child(div().text_sm().text_color(TEXT).child(result_line)),
            )
    }

    fn render_up_destination(&self, cx: &mut Context<Self>) -> Div {
        let custom = self.custom_output_dir.is_some();
        let text = match (&self.custom_output_dir, self.up_destination()) {
            (Some(d), _) => d.display().to_string(),
            (None, Some(d)) => d.display().to_string(),
            (None, None) => "Beside the original image".to_string(),
        };
        let label = if custom { "SAVE TO · CUSTOM" } else { "SAVE TO" };
        let locked = self.up.is_running();
        div()
            .rounded(px(12.0)).bg(CARD).border_1().border_color(CARD_BORDER)
            .p(px(12.0)).flex().items_center().gap(px(10.0))
            .child(icon("folder", ACCENT, 18.0))
            .child(
                div().flex_1().min_w(px(0.0)).flex().flex_col()
                    .child(div().text_xs().text_color(FAINT).child(label))
                    .child(div().text_xs().text_color(TEXT).truncate().child(text)),
            )
            .child(div().w(px(100.0)).flex().child(self.secondary_button("up-choose-folder", "Choose", "folder-open", !locked, cx, |this, _w, cx| this.choose_output_dir(cx))))
            .child(self.icon_button("up-reset-folder", "rotate-ccw", custom && !locked, cx, |this, _w, cx| this.reset_output_dir(cx)))
    }

    fn render_up_action(&self, cx: &mut Context<Self>) -> Div {
        let has_source = self.up.source.is_some();
        let running = self.up.is_running();
        let (text, icon_name, enabled): (String, &str, bool) = match self.up.phase {
            _ if running && self.up.cancelling => ("Cancelling…".into(), "x", false),
            _ if running => ("Cancel".into(), "x", true),
            _ if !has_source => ("Choose an image first".into(), "sparkles", false),
            UpPhase::Done => ("Upscale again".into(), "sparkles", true),
            UpPhase::Failed => ("Retry".into(), "rotate-ccw", true),
            UpPhase::Idle => (format!("Upscale {}×", self.up.scale), "sparkles", true),
            UpPhase::Running => ("Cancel".into(), "x", true),
        };
        let danger = running && !self.up.cancelling;
        let bar_color = match self.up.phase {
            UpPhase::Done => SUCCESS,
            UpPhase::Failed => DANGER,
            _ => ACCENT,
        };
        let (title, meta) = match self.up.phase {
            UpPhase::Idle if !has_source => ("Ready when you are".to_string(), "Choose an image to begin".to_string()),
            UpPhase::Idle => ("Ready to upscale".to_string(), format!("{} model  ·  {}×  ·  {}", self.up.model.label(), self.up.scale, self.up.target.to_uppercase())),
            UpPhase::Running => ("Upscaling…".to_string(), self.up.stage.clone()),
            UpPhase::Done => (
                "All done".to_string(),
                format!(
                    "{}{}",
                    self.up.output_dims.map(|d| format!("{}  ·  ", dims_label(d))).unwrap_or_default(),
                    human_size(self.up.output_bytes)
                ),
            ),
            UpPhase::Failed => ("Upscale failed".to_string(), "See the details below".to_string()),
        };
        let pct = (self.up.progress * 100.0).round() as i64;

        let mut card = div()
            .rounded(px(12.0)).bg(CARD).border_1().border_color(CARD_BORDER)
            .p(px(16.0)).flex().flex_col().gap(px(8.0))
            .child(
                div().flex().items_start().gap(px(8.0))
                    .child(
                        div().flex_1().min_w(px(0.0)).flex().flex_col()
                            .child(div().text_sm().text_color(TEXT).child(title))
                            .child(div().text_xs().text_color(FAINT).truncate().child(meta)),
                    )
                    .child(div().text_sm().text_color(MUTED).child(format!("{pct}%"))),
            )
            .child(
                div().w_full().h(px(10.0)).rounded_full().bg(INSET).overflow_hidden()
                    .child(div().h_full().w(relative(self.up.progress as f32)).rounded_full().bg(bar_color)),
            );
        if let Some(err) = &self.up.error {
            card = card.child(
                div().flex().gap(px(8.0)).rounded(px(9.0)).p(px(11.0))
                    .bg(DANGER.alpha(0.10)).border_1().border_color(DANGER.alpha(0.45))
                    .child(div().pt(px(1.0)).child(icon("alert-triangle", DANGER, 16.0)))
                    .child(div().flex_1().min_w(px(0.0)).text_xs().text_color(TEXT).child(shorten(err, 260))),
            );
        }
        let mut button = div()
            .id("up-run")
            .w_full().h(px(48.0)).flex().items_center().justify_center().gap(px(8.0))
            .rounded(px(10.0)).text_sm().font_weight(gpui::FontWeight::BOLD);
        button = if danger {
            button.bg(rgb(0x3A1F22)).border_1().border_color(DANGER.alpha(0.6)).text_color(DANGER_SOFT)
        } else if enabled {
            button.bg(ACCENT).text_color(ACCENT_INK).cursor_pointer().hover(|t| t.bg(ACCENT_HOVER))
        } else {
            button.bg(rgb(0x1F3A37)).text_color(FAINT)
        };
        button = button
            .child(icon(icon_name, if danger { DANGER_SOFT } else if enabled { ACCENT_INK } else { FAINT }, 17.0))
            .child(text);
        if enabled {
            button = button.on_click(cx.listener(|this, _ev: &ClickEvent, _w, cx| this.on_upscale_clicked(cx)));
        }
        card = card.child(button);
        if self.up.phase == UpPhase::Done {
            if let Some(folder) = self.up.output.as_ref().and_then(|o| o.parent().map(|p| p.to_path_buf())) {
                card = card.child(self.secondary_button("up-open-folder", "Open folder", "folder-open", true, cx, move |this, _w, cx| {
                    this.open_folder(&folder);
                    cx.notify();
                }));
            }
        }
        card
    }
}
