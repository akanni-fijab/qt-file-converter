mod app;
mod theme;

use app::TransmuteView;
use gpui::prelude::*;
use gpui::{px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
use std::borrow::Cow;
use std::path::PathBuf;

fn launch_files(args: &[String]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for arg in args {
        if arg.is_empty() || arg.starts_with('-') {
            continue;
        }
        let expanded = if let Some(rest) = arg.strip_prefix("~/") {
            transmute_core::discover::home_dir().join(rest)
        } else {
            PathBuf::from(arg)
        };
        if expanded.exists() {
            files.push(expanded.canonicalize().unwrap_or(expanded));
        }
    }
    files
}

struct StderrLogger;
impl log::Log for StderrLogger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Warn
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("[{} {}] {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}

fn main() {
    let _ = log::set_logger(&StderrLogger).map(|()| log::set_max_level(log::LevelFilter::Warn));
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version") {
        println!("Transmute {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "Transmute — file conversion studio\n\nUsage: transmute [--version] [--help] [--upscale] [FILES…]\n\nConvert images, audio, video and documents with FFmpeg, ImageMagick and Pandoc.\nFiles given on the command line are added to the queue at startup.\nWith --upscale the app opens on the AI Upscale page with the first image loaded.\nDrop files onto the window or press Ctrl+O to get started.\n"
        );
        return;
    }
    let files = launch_files(&args[1..]);
    let upscale_page = args.iter().any(|a| a == "--upscale");

    gpui_platform::application().run(move |cx: &mut App| {
        let fonts = vec![
            Cow::Borrowed(include_bytes!("../../../assets/fonts/Inter.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../../../assets/fonts/PlusJakartaSans.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../../../assets/fonts/JetBrainsMono.ttf").as_slice()),
        ];
        if let Err(e) = cx.text_system().add_fonts(fonts) {
            eprintln!("warning: failed to load bundled fonts: {e}");
        }
        TransmuteView::init(cx);
        cx.on_window_closed(|cx, _window_id| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1320.0), px(860.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1160.0), px(760.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Transmute — File Conversion Studio".into()),
                    ..Default::default()
                }),
                app_id: Some("transmute".into()),
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| TransmuteView::new(window, cx, files, upscale_page)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
