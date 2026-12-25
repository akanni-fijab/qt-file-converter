//! Format registry and conversion rules. Port of `transmute/formats.py`.

use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    Image,
    Audio,
    Video,
    Document,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::Image => "Image",
            Category::Audio => "Audio",
            Category::Video => "Video",
            Category::Document => "Document",
        }
    }
    pub fn plural(self) -> &'static str {
        match self {
            Category::Image => "images",
            Category::Audio => "audio files",
            Category::Video => "videos",
            Category::Document => "documents",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Format {
    pub id: &'static str,
    pub label: &'static str,
    pub category: Category,
    pub extensions: &'static [&'static str],
    pub can_input: bool,
    pub can_output: bool,
    pub output_ext: Option<&'static str>,
}

impl Format {
    pub fn ext(&self) -> &'static str {
        self.output_ext.unwrap_or(self.id)
    }
}

const fn f(id: &'static str, label: &'static str, category: Category, extensions: &'static [&'static str]) -> Format {
    Format { id, label, category, extensions, can_input: true, can_output: true, output_ext: None }
}

pub static FORMATS: &[Format] = &[
    // Images
    Format { id: "png", label: "PNG", category: Category::Image, extensions: &["png"], can_input: true, can_output: true, output_ext: None },
    f("jpg", "JPG", Category::Image, &["jpg", "jpeg", "jpe", "jfif"]),
    f("webp", "WebP", Category::Image, &["webp"]),
    f("gif", "GIF", Category::Image, &["gif"]),
    f("bmp", "BMP", Category::Image, &["bmp"]),
    f("tiff", "TIFF", Category::Image, &["tif", "tiff"]),
    f("ico", "ICO", Category::Image, &["ico"]),
    f("avif", "AVIF", Category::Image, &["avif"]),
    f("heic", "HEIC", Category::Image, &["heic", "heif"]),
    Format { id: "svg", label: "SVG", category: Category::Image, extensions: &["svg"], can_input: true, can_output: false, output_ext: None },
    // Audio
    f("mp3", "MP3", Category::Audio, &["mp3"]),
    f("wav", "WAV", Category::Audio, &["wav", "wave"]),
    f("flac", "FLAC", Category::Audio, &["flac"]),
    f("ogg", "OGG", Category::Audio, &["ogg", "oga"]),
    f("opus", "Opus", Category::Audio, &["opus"]),
    f("m4a", "M4A", Category::Audio, &["m4a"]),
    f("aac", "AAC", Category::Audio, &["aac"]),
    f("wma", "WMA", Category::Audio, &["wma"]),
    f("aiff", "AIFF", Category::Audio, &["aiff", "aif", "aifc"]),
    // Video
    f("mp4", "MP4", Category::Video, &["mp4", "m4v"]),
    f("mkv", "MKV", Category::Video, &["mkv", "mk3d"]),
    f("mov", "MOV", Category::Video, &["mov"]),
    f("webm", "WebM", Category::Video, &["webm"]),
    f("avi", "AVI", Category::Video, &["avi"]),
    Format { id: "flv", label: "FLV", category: Category::Video, extensions: &["flv"], can_input: true, can_output: false, output_ext: None },
    Format { id: "wmv", label: "WMV", category: Category::Video, extensions: &["wmv"], can_input: true, can_output: false, output_ext: None },
    Format { id: "mpg", label: "MPEG", category: Category::Video, extensions: &["mpg", "mpeg"], can_input: true, can_output: false, output_ext: None },
    Format { id: "ts", label: "TS", category: Category::Video, extensions: &["ts", "mts", "m2ts"], can_input: true, can_output: false, output_ext: None },
    Format { id: "3gp", label: "3GP", category: Category::Video, extensions: &["3gp"], can_input: true, can_output: false, output_ext: None },
    // Documents
    Format { id: "pdf", label: "PDF", category: Category::Document, extensions: &["pdf"], can_input: false, can_output: true, output_ext: None },
    f("docx", "DOCX", Category::Document, &["docx"]),
    f("odt", "ODT", Category::Document, &["odt"]),
    f("html", "HTML", Category::Document, &["html", "htm", "xhtml"]),
    Format { id: "md", label: "Markdown", category: Category::Document, extensions: &["md", "markdown", "mdown", "mkd"], can_input: true, can_output: true, output_ext: Some("md") },
    f("txt", "TXT", Category::Document, &["txt", "text"]),
    f("epub", "EPUB", Category::Document, &["epub"]),
    f("rtf", "RTF", Category::Document, &["rtf"]),
    f("tex", "LaTeX", Category::Document, &["tex", "latex", "ltx"]),
];

const IMAGE_TARGETS: &[&str] = &["png", "jpg", "webp", "avif", "gif", "bmp", "tiff", "ico", "heic"];
const AUDIO_TARGETS: &[&str] = &["mp3", "wav", "flac", "ogg", "opus", "m4a", "aac", "wma", "aiff"];
const VIDEO_TARGETS: &[&str] = &["mp4", "mkv", "mov", "webm", "avi", "gif"];
const DOCUMENT_TARGETS: &[&str] = &["pdf", "docx", "odt", "html", "md", "txt", "epub", "rtf", "tex"];

pub fn get_format(id: &str) -> Option<&'static Format> {
    FORMATS.iter().find(|x| x.id == id)
}

pub fn normalize_extension(ext: &str) -> String {
    ext.trim_start_matches('.').to_ascii_lowercase()
}

pub fn format_for_extension(ext: &str) -> Option<&'static Format> {
    let ext = normalize_extension(ext);
    FORMATS.iter().find(|x| x.can_input && x.extensions.contains(&ext.as_str()))
}

pub fn format_for_path(path: &Path) -> Option<&'static Format> {
    format_for_extension(path.extension()?.to_str()?)
}

pub fn supported_input_extensions() -> Vec<String> {
    let mut v: Vec<String> = FORMATS.iter().filter(|x| x.can_input)
        .flat_map(|x| x.extensions.iter().map(|e| e.to_string())).collect();
    v.sort();
    v.dedup();
    v
}

pub fn base_targets(source_id: &str) -> Vec<String> {
    let Some(src) = get_format(source_id) else { return Vec::new() };
    let mut candidates: Vec<&str> = match src.category {
        Category::Image => IMAGE_TARGETS.to_vec(),
        Category::Audio => AUDIO_TARGETS.to_vec(),
        Category::Video => {
            let mut v = VIDEO_TARGETS.to_vec();
            v.extend(AUDIO_TARGETS.iter().copied().filter(|t| !VIDEO_TARGETS.contains(t)));
            v
        }
        Category::Document => DOCUMENT_TARGETS.to_vec(),
    };
    let mut result: Vec<String> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    candidates.retain(|t| {
        if *t == source_id || seen.contains(t) { return false; }
        match get_format(t) {
            Some(fmt) if fmt.can_output => { seen.push(t); true }
            _ => false,
        }
    });
    result.extend(candidates.iter().map(|s| s.to_string()));
    result
}

pub fn preferred_target(source_id: &str, available: &[String]) -> Option<String> {
    if available.is_empty() { return None; }
    let src = get_format(source_id)?;
    let has = |id: &str| available.iter().any(|a| a == id);
    let pick = |id: &str| if has(id) { Some(id.to_string()) } else { None };
    let first_of = |ids: &[&str]| ids.iter().find(|id| has(id)).map(|s| s.to_string()).or_else(|| available.first().cloned());
    match src.category {
        Category::Image => {
            let wanted = match source_id {
                "png" => "webp", "jpg" => "png", "webp" => "png", "gif" => "png",
                "bmp" => "png", "tiff" => "png", "ico" => "png", "avif" => "png",
                "heic" => "png", "svg" => "png", _ => "png",
            };
            pick(wanted).or_else(|| available.first().cloned())
        }
        Category::Audio => {
            let wanted = if source_id == "mp3" { "wav" } else { "mp3" };
            pick(wanted).or_else(|| first_of(&["mp3", "wav", "flac", "ogg"]))
        }
        Category::Video => {
            let wanted = if source_id == "mp4" { "webm" } else { "mp4" };
            pick(wanted).or_else(|| first_of(&["mp4", "mkv", "mov", "avi"]))
        }
        Category::Document => {
            if has("pdf") { return Some("pdf".into()); }
            if source_id != "docx" { if let Some(p) = pick("docx") { return Some(p); } }
            if source_id != "html" { if let Some(p) = pick("html") { return Some(p); } }
            available.first().cloned()
        }
    }
}

pub fn target_category(target_id: &str) -> Option<Category> {
    get_format(target_id).map(|f| f.category)
}

pub fn all_target_formats() -> Vec<&'static Format> {
    FORMATS.iter().filter(|x| x.can_output).collect()
}

pub fn conversion_reader(source_id: &str) -> Option<&'static str> {
    Some(match source_id {
        "md" | "txt" => "markdown",
        "html" => "html",
        "docx" => "docx",
        "odt" => "odt",
        "rtf" => "rtf",
        "epub" => "epub",
        "tex" => "latex",
        _ => return None,
    })
}

pub fn conversion_writer(target_id: &str) -> Option<&'static str> {
    Some(match target_id {
        "docx" => "docx",
        "odt" => "odt",
        "html" => "html5",
        "md" => "gfm",
        "txt" => "plain",
        "epub" => "epub3",
        "rtf" => "rtf",
        "tex" => "latex",
        "pdf" => "pdf",
        _ => return None,
    })
}
