//! Design tokens and small builders. Palette ported from `transmute/theme.py`.

use gpui::prelude::*;
use gpui::{div, px, Div, Rgba, Svg};

const fn c(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

pub const BG: Rgba = c(0x121212);
pub const CARD: Rgba = c(0x252526);
pub const CARD_BORDER: Rgba = c(0x303033);
pub const INSET: Rgba = c(0x1C1C1E);
pub const INSET_BORDER: Rgba = c(0x353538);
pub const TEXT: Rgba = c(0xE0E0E0);
pub const TEXT_STRONG: Rgba = c(0xF5F5F5);
pub const MUTED: Rgba = c(0x9A9AA1);
pub const FAINT: Rgba = c(0x74747B);
pub const ACCENT: Rgba = c(0x2DD4BF);
pub const ACCENT_HOVER: Rgba = c(0x5EEAD4);
pub const ACCENT_INK: Rgba = c(0x052E2B);
pub const SUCCESS: Rgba = c(0x34D399);
pub const DANGER: Rgba = c(0xF87171);
pub const DANGER_SOFT: Rgba = c(0xFCA5A5);
pub const WARNING: Rgba = c(0xFBBF24);
pub const VIOLET: Rgba = c(0xA78BFA);
pub const BLUE: Rgba = c(0x60A5FA);
pub fn human_size(num_bytes: u64) -> String {
    let mut size = num_bytes as f64;
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut index = 0;
    while size >= 1024.0 && index < units.len() - 1 {
        size /= 1024.0;
        index += 1;
    }
    if index == 0 {
        format!("{} B", size as u64)
    } else if size >= 100.0 {
        format!("{:.0} {}", size, units[index])
    } else {
        format!("{:.1} {}", size, units[index])
    }
}

pub fn pluralize(count: usize, singular: &str) -> String {
    if count == 1 { format!("{count} {singular}") } else { format!("{count} {singular}s") }
}

fn icon_body(name: &str) -> &'static str {
    match name {
        "shuffle" => "<polyline points=\"16 3 21 3 21 8\"/><line x1=\"4\" y1=\"20\" x2=\"21\" y2=\"3\"/><polyline points=\"21 16 21 21 16 21\"/><line x1=\"15\" y1=\"15\" x2=\"21\" y2=\"21\"/><line x1=\"4\" y1=\"4\" x2=\"9\" y2=\"9\"/>",
        "upload" => "<path d=\"M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4\"/><polyline points=\"17 8 12 3 7 8\"/><line x1=\"12\" y1=\"3\" x2=\"12\" y2=\"15\"/>",
        "folder" => "<path d=\"M4 20h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13c0 1.1.9 2 2 2Z\"/>",
        "folder-open" => "<path d=\"m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2\"/>",
        "history" => "<path d=\"M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8\"/><path d=\"M3 3v5h5\"/><path d=\"M12 7v5l4 2\"/>",
        "image" => "<rect width=\"18\" height=\"18\" x=\"3\" y=\"3\" rx=\"2\" ry=\"2\"/><circle cx=\"9\" cy=\"9\" r=\"2\"/><path d=\"m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21\"/>",
        "music" => "<path d=\"M9 18V5l12-2v13\"/><circle cx=\"6\" cy=\"18\" r=\"3\"/><circle cx=\"18\" cy=\"16\" r=\"3\"/>",
        "film" => "<rect width=\"18\" height=\"18\" x=\"3\" y=\"3\" rx=\"2\"/><path d=\"M7 3v18\"/><path d=\"M3 7.5h4\"/><path d=\"M3 12h18\"/><path d=\"M3 16.5h4\"/><path d=\"M17 3v18\"/><path d=\"M17 7.5h4\"/><path d=\"M17 16.5h4\"/>",
        "file-text" => "<path d=\"M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z\"/><path d=\"M14 2v4a2 2 0 0 0 2 2h4\"/><path d=\"M10 9H8\"/><path d=\"M16 13H8\"/><path d=\"M16 17H8\"/>",
        "x" => "<path d=\"M18 6 6 18\"/><path d=\"m6 6 12 12\"/>",
        "check" => "<polyline points=\"20 6 9 17 4 12\"/>",
        "check-circle" => "<path d=\"M22 11.08V12a10 10 0 1 1-5.93-9.14\"/><polyline points=\"22 4 12 14.01 9 11.01\"/>",
        "alert-triangle" => "<path d=\"m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3Z\"/><path d=\"M12 9v4\"/><path d=\"M12 17h.01\"/>",
        "alert-circle" => "<circle cx=\"12\" cy=\"12\" r=\"10\"/><line x1=\"12\" y1=\"8\" x2=\"12\" y2=\"12\"/><line x1=\"12\" y1=\"16\" x2=\"12.01\" y2=\"16\"/>",
        "info" => "<circle cx=\"12\" cy=\"12\" r=\"10\"/><path d=\"M12 16v-4\"/><path d=\"M12 8h.01\"/>",
        "arrow-right" => "<path d=\"M5 12h14\"/><path d=\"m12 5 7 7-7 7\"/>",
        "zap" => "<polygon points=\"13 2 3 14 12 14 11 22 21 10 12 10 13 2\"/>",
        "trash" => "<path d=\"M3 6h18\"/><path d=\"M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6\"/><path d=\"M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2\"/><line x1=\"10\" y1=\"11\" x2=\"10\" y2=\"17\"/><line x1=\"14\" y1=\"11\" x2=\"14\" y2=\"17\"/>",
        "rotate-ccw" => "<path d=\"M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8\"/><path d=\"M3 3v5h5\"/>",
        "layers" => "<path d=\"M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83Z\"/><path d=\"m22 17.65-9.17 4.16a2 2 0 0 1-1.66 0L2 17.65\"/><path d=\"m22 12.65-9.17 4.16a2 2 0 0 1-1.66 0L2 12.65\"/>",
        "chevron-down" => "<path d=\"m6 9 6 6 6-6\"/>",
        "sparkles" => "<path d=\"m12 3-1.912 5.813a2 2 0 0 1-1.275 1.275L3 12l5.813 1.912a2 2 0 0 1 1.275 1.275L12 21l1.912-5.813a2 2 0 0 1 1.275-1.275L21 12l-5.813-1.912a2 2 0 0 1-1.275-1.275L12 3Z\"/><path d=\"M5 3v4\"/><path d=\"M19 17v4\"/><path d=\"M3 5h4\"/><path d=\"M17 19h4\"/>",
        "download" => "<path d=\"M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4\"/><polyline points=\"7 10 12 15 17 10\"/><line x1=\"12\" y1=\"15\" x2=\"12\" y2=\"3\"/>",
        "shield-check" => "<path d=\"M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z\"/><path d=\"m9 12 2 2 4-4\"/>",
        _ => "",
    }
}

pub fn icon(name: &str, color: Rgba, size: f32) -> Svg {
    let hex = format!(
        "{:02x}{:02x}{:02x}",
        (color.r * 255.0).round() as u32,
        (color.g * 255.0).round() as u32,
        (color.b * 255.0).round() as u32
    );
    let svg_text = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"#{hex}\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\">{}</svg>",
        icon_body(name)
    );
    gpui::svg().data(svg_text.as_bytes()).size(px(size)).text_color(color)
}

/// Small pill/chip label.
pub fn chip(text: impl Into<String>, color: Rgba, bg: Rgba) -> Div {
    div()
        .px(px(8.0))
        .py(px(2.0))
        .rounded_full()
        .bg(bg)
        .text_color(color)
        .text_xs()
        .whitespace_nowrap()
        .child(text.into())
}
