//! Binary discovery and capability probing. Port of the detection half of
//! `transmute/backends.py`, keeping its search-dir priority (portable
//! `~/.local/share/transmute/backends/bin` first among the defaults).

use crate::formats::{self, Category};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct BackendInfo {
    pub key: String,
    pub name: String,
    pub path: Option<PathBuf>,
    pub version: String,
    pub available: bool,
    pub error: String,
}

impl BackendInfo {
    pub fn missing(key: &str, name: &str, error: &str) -> Self {
        Self { key: key.into(), name: name.into(), path: None, version: String::new(), available: false, error: error.into() }
    }
    pub fn display_version(&self) -> String {
        if !self.name.is_empty() && !self.version.is_empty() {
            format!("{} {}", self.name, self.version)
        } else { self.name.clone() }
    }
    pub fn tooltip(&self) -> String {
        if self.available {
            if let Some(p) = &self.path {
                return format!("{}\n{}", self.display_version(), p.display());
            }
        }
        let hint = match self.key.as_str() {
            "ffmpeg" => "FFmpeg (e.g. sudo pacman -S ffmpeg, sudo apt install ffmpeg)",
            "imagemagick" => "ImageMagick (e.g. sudo pacman -S imagemagick, sudo apt install imagemagick)",
            "pandoc" => "Pandoc (e.g. sudo pacman -S pandoc, sudo apt install pandoc)",
            _ => &self.name,
        };
        format!("{} was not found.\nInstall {}\nor run ./scripts/install-backends.sh.", self.name, hint)
    }
}

#[derive(Clone, Debug)]
pub struct BackendSet {
    pub ffmpeg: BackendInfo,
    pub ffprobe: BackendInfo,
    pub magick: BackendInfo,
    pub pandoc: BackendInfo,
    pub pdf_engine: BackendInfo,
    pub image_write_formats: Option<HashSet<String>>,
}

impl BackendSet {
    pub fn engines(&self) -> Vec<&BackendInfo> {
        vec![&self.ffmpeg, &self.magick, &self.pandoc]
    }
    pub fn image_can_write(&self, target_id: &str) -> bool {
        let Some(set) = &self.image_write_formats else { return target_id != "heic" };
        let Some(t) = formats::get_format(target_id) else { return false };
        set.contains(&t.id.to_uppercase()) || t.extensions.iter().any(|e| set.contains(&e.to_uppercase()))
    }
    pub fn targets_for(&self, source_id: &str) -> Vec<String> {
        let Some(source) = formats::get_format(source_id) else { return Vec::new() };
        let base = formats::base_targets(source_id);
        match source.category {
            Category::Image => {
                if !self.magick.available { return Vec::new(); }
                base.into_iter().filter(|t| self.image_can_write(t)).collect()
            }
            Category::Audio | Category::Video => {
                if !self.ffmpeg.available { return Vec::new() }
                base
            }
            Category::Document => {
                if !self.pandoc.available { return Vec::new(); }
                if self.pdf_engine.available { base } else { base.into_iter().filter(|t| t != "pdf").collect() }
            }
        }
    }
    pub fn missing_backend_for(&self, source_id: &str) -> Option<&'static str> {
        let source = formats::get_format(source_id)?;
        match source.category {
            Category::Image if !self.magick.available => Some("ImageMagick"),
            Category::Audio | Category::Video if !self.ffmpeg.available => Some("FFmpeg"),
            Category::Document if !self.pandoc.available => Some("Pandoc"),
            _ => None,
        }
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

fn expand_user(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix("~/") {
        home_dir().join(rest)
    } else if s == "~" {
        home_dir()
    } else { p.to_path_buf() }
}

pub fn backend_search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(d) = std::env::var("TRANSMUTE_BACKEND_DIR") {
        if !d.is_empty() { dirs.push(expand_user(Path::new(&d))); }
    }
    dirs.push(home_dir().join(".local/share/transmute/backends/bin"));
    if let Ok(cwd) = std::env::current_dir() { dirs.push(cwd.join("vendor/bin")); }
    dirs.push(home_dir().join(".local/bin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    dirs.push(PathBuf::from("/usr/bin"));
    dirs.push(PathBuf::from("/bin"));
    let mut seen = HashSet::new();
    let mut unique: Vec<PathBuf> = Vec::new();
    for d in dirs {
        if seen.insert(d.clone()) && d.is_dir() { unique.push(d); }
    }
    if let Ok(path) = std::env::var("PATH") {
        for p in std::env::split_paths(&path) { unique.push(p); }
    }
    unique
}

fn is_executable_file(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata().map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

fn resolved(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

pub fn find_binary(name: &str, env_var: Option<&str>) -> Option<PathBuf> {
    if let Some(var) = env_var {
        if let Ok(override_) = std::env::var(var) {
            if !override_.is_empty() {
                let mut cand = expand_user(Path::new(&override_));
                if cand.is_dir() { cand = cand.join(name); }
                if is_executable_file(&cand) { return Some(resolved(&cand)); }
            }
        }
    }
    if name.contains('/') {
        let cand = expand_user(Path::new(name));
        return is_executable_file(&cand).then(|| resolved(&cand));
    }
    for d in backend_search_dirs() {
        let cand = d.join(name);
        if is_executable_file(&cand) { return Some(resolved(&cand)); }
    }
    None
}

/// Run a command capturing output, killing it after `timeout`. Probe outputs
/// are small, so reading after exit cannot deadlock on a full pipe.
pub fn run_capture(binary: &Path, args: &[&str], timeout: Duration) -> Option<Output> {
    let mut child = Command::new(binary).args(args)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().ok(),
            Ok(None) => {
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => return None,
        }
    }
}

pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // Skip CSI sequence: ESC [ params final-byte(@-~)
            let mut peekable = chars.clone();
            if peekable.next() == Some('[') {
                chars.next();
                for c2 in chars.by_ref() {
                    if ('@'..='~').contains(&c2) { break; }
                }
                continue;
            }
        }
        out.push(c);
    }
    out
}

fn first_version_line(binary: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    let out = run_capture(binary, args, timeout).ok_or_else(|| format!("failed to run {}", binary.display()))?;
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    for line in text.lines() {
        let line = strip_ansi(line).trim().to_string();
        if !line.is_empty() { return Ok(line); }
    }
    Ok(String::new())
}

fn token_after(text: &str, marker: &str) -> String {
    let Some(idx) = text.find(marker) else { return String::new() };
    text[idx + marker.len()..].split_whitespace().next().unwrap_or("").trim_end_matches(',').to_string()
}

fn detect_ffmpeg_tool(key: &str, name: &str, binary: &str, env_var: &str) -> BackendInfo {
    let Some(path) = find_binary(binary, Some(env_var)) else {
        return BackendInfo::missing(key, name, "not found");
    };
    match first_version_line(&path, &["-version"], Duration::from_secs(8)) {
        Ok(line) => {
            let mut version = token_after(&line, "version");
            if version.is_empty() { version = line.split_whitespace().last().unwrap_or("").to_string(); }
            BackendInfo { key: key.into(), name: name.into(), path: Some(path), version, available: true, error: String::new() }
        }
        Err(e) => BackendInfo { key: key.into(), name: name.into(), path: Some(path), version: String::new(), available: false, error: e },
    }
}

fn detect_magick() -> BackendInfo {
    let key = "imagemagick"; let name = "ImageMagick";
    let mut path = find_binary("magick", Some("TRANSMUTE_MAGICK"));
    let mut converter = false;
    if path.is_none() {
        if let Some(cand) = find_binary("convert", Some("TRANSMUTE_MAGICK")) {
            let line = first_version_line(&cand, &["-version"], Duration::from_secs(8)).unwrap_or_default();
            if line.contains("ImageMagick") { path = Some(cand); converter = true; }
        }
    }
    let Some(path) = path else { return BackendInfo::missing(key, name, "not found") };
    match first_version_line(&path, &["-version"], Duration::from_secs(8)) {
        Ok(line) => {
            let mut version = token_after(&line, "ImageMagick");
            if converter { version.push_str(" (convert)"); }
            BackendInfo { key: key.into(), name: name.into(), path: Some(path), version, available: true, error: String::new() }
        }
        Err(e) => BackendInfo { key: key.into(), name: name.into(), path: Some(path), version: String::new(), available: false, error: e },
    }
}

fn probe_magick_formats(binary: &Path) -> Option<HashSet<String>> {
    let out = run_capture(binary, &["-list", "format"], Duration::from_secs(15))?;
    if !out.status.success() { return None; }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut writable = HashSet::new();
    let mut saw_any = false;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(name_raw), Some(mode)) = (parts.next(), parts.next()) else { continue };
        let name = name_raw.trim_end_matches('*');
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') { continue; }
        let mode_chars: Vec<char> = mode.chars().collect();
        if mode_chars.len() < 3 || !(mode_chars[0] == 'r' || mode_chars[0] == '-') || !(mode_chars[1] == 'w' || mode_chars[1] == '-') || !(mode_chars[2] == '+' || mode_chars[2] == '-') { continue; }
        saw_any = true;
        if mode_chars[1] == 'w' { writable.insert(name.to_uppercase()); }
    }
    saw_any.then_some(writable)
}

fn detect_pandoc() -> BackendInfo {
    let Some(path) = find_binary("pandoc", Some("TRANSMUTE_PANDOC")) else {
        return BackendInfo::missing("pandoc", "Pandoc", "not found");
    };
    match first_version_line(&path, &["--version"], Duration::from_secs(8)) {
        Ok(line) => {
            let mut version = token_after(&line, "pandoc");
            if let Some(rest) = version.strip_prefix(".exe") { version = rest.to_string(); }
            if version.is_empty() { version = line.clone(); }
            BackendInfo { key: "pandoc".into(), name: "Pandoc".into(), path: Some(path), version, available: true, error: String::new() }
        }
        Err(e) => BackendInfo { key: "pandoc".into(), name: "Pandoc".into(), path: Some(path), version: String::new(), available: false, error: e },
    }
}

const PDF_ENGINE_NAMES: &[(&str, &str)] = &[
    ("typst", "Typst"), ("xelatex", "XeLaTeX"), ("lualatex", "LuaLaTeX"),
    ("pdflatex", "pdfLaTeX"), ("tectonic", "Tectonic"), ("wkhtmltopdf", "wkhtmltopdf"),
    ("weasyprint", "WeasyPrint"), ("prince", "Prince"), ("context", "ConTeXt"),
];

fn pdf_engine_label(name: &str) -> String {
    PDF_ENGINE_NAMES.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string()).unwrap_or_else(|| name.to_string())
}

fn first_dotted_version(text: &str) -> String {
    for tok in text.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
        let t = tok.trim_matches('.');
        if t.contains('.') && t.chars().all(|c| c.is_ascii_digit() || c == '.') { return t.to_string(); }
    }
    String::new()
}

fn detect_pdf_engine() -> BackendInfo {
    let mut candidates: Vec<(String, Option<PathBuf>)> = Vec::new();
    if let Ok(override_) = std::env::var("TRANSMUTE_PDF_ENGINE") {
        if !override_.is_empty() {
            let raw = Path::new(&override_).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let name = if PDF_ENGINE_NAMES.iter().any(|(k, _)| *k == raw) { raw } else { "typst".to_string() };
            candidates.push((name.clone(), find_binary(&name, Some("TRANSMUTE_PDF_ENGINE"))));
        }
    }
    for (name, _) in PDF_ENGINE_NAMES {
        if !candidates.iter().any(|(n, _)| n == name) {
            candidates.push((name.to_string(), find_binary(name, None)));
        }
    }
    for (name, path) in candidates {
        let Some(path) = path else { continue };
        match first_version_line(&path, &["--version"], Duration::from_secs(8)) {
            Ok(line) => {
                let version = match name.as_str() {
                    "typst" => token_after(&line, "typst"),
                    "xelatex" | "lualatex" | "pdflatex" => {
                        if let Some(i) = line.find("(TeX Live") {
                            line[i..].trim_start_matches("(TeX Live ").trim_end_matches(')').to_string()
                        } else {
                            let mut it = line.split_whitespace();
                            match (it.next(), it.next()) { (Some(a), Some(b)) => format!("{a} {b}"), (Some(a), None) => a.to_string(), _ => String::new() }
                        }
                    }
                    "tectonic" => { let v = token_after(&line, "Tectonic"); if v.is_empty() { line.clone() } else { v } }
                    "weasyprint" => token_after(&line, "WeasyPrint"),
                    _ => first_dotted_version(&line),
                };
                return BackendInfo { key: "pdf_engine".into(), name: pdf_engine_label(&name), path: Some(path), version, available: true, error: String::new() };
            }
            Err(e) => return BackendInfo { key: "pdf_engine".into(), name: pdf_engine_label(&name), path: Some(path), version: String::new(), available: false, error: e },
        }
    }
    BackendInfo::missing("pdf_engine", "PDF engine", "none found")
}

pub fn detect_backends() -> BackendSet {
    let ffmpeg = detect_ffmpeg_tool("ffmpeg", "FFmpeg", "ffmpeg", "TRANSMUTE_FFMPEG");
    let ffprobe = detect_ffmpeg_tool("ffprobe", "ffprobe", "ffprobe", "TRANSMUTE_FFPROBE");
    let magick = detect_magick();
    let pandoc = detect_pandoc();
    let pdf_engine = detect_pdf_engine();
    let image_write_formats = if magick.available {
        magick.path.as_deref().and_then(probe_magick_formats)
    } else { None };
    BackendSet { ffmpeg, ffprobe, magick, pandoc, pdf_engine, image_write_formats }
}
