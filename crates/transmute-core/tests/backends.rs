use std::collections::HashSet;
use std::path::{Path, PathBuf};
use transmute_core::commands::*;
use transmute_core::discover::{BackendInfo, BackendSet};

fn info(key: &str, name: &str, available: bool) -> BackendInfo {
    if available {
        BackendInfo { key: key.into(), name: name.into(), path: Some(PathBuf::from(format!("/opt/fake/{key}"))), version: "1.0".into(), available: true, error: String::new() }
    } else {
        BackendInfo::missing(key, name, "not found")
    }
}

fn fake(ffmpeg: bool, magick: bool, pandoc: bool, pdf_engine: bool, im: Option<HashSet<String>>) -> BackendSet {
    let mut pdf = info("pdf_engine", "Typst", pdf_engine);
    if pdf_engine { pdf.path = Some(PathBuf::from("/opt/fake/typst")); }
    BackendSet {
        ffmpeg: info("ffmpeg", "FFmpeg", ffmpeg),
        ffprobe: info("ffprobe", "ffprobe", ffmpeg),
        magick: info("imagemagick", "ImageMagick", magick),
        pandoc: info("pandoc", "Pandoc", pandoc),
        pdf_engine: pdf,
        image_write_formats: im,
    }
}

fn im_writable() -> Option<HashSet<String>> {
    Some(["PNG", "JPG", "JPEG", "WEBP", "GIF", "BMP", "TIFF", "ICO", "AVIF"].iter().map(|s| s.to_string()).collect())
}

fn tmpdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("transmute-core-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn backend_info_tooltips() {
    assert!(info("ffmpeg", "FFmpeg", true).tooltip().contains("FFmpeg 1.0"));
    assert!(info("ffmpeg", "FFmpeg", true).tooltip().contains("/opt/fake/ffmpeg"));
    let missing = info("pandoc", "Pandoc", false).tooltip();
    assert!(missing.contains("was not found") && missing.contains("install-backends.sh"));
    let b = fake(true, true, true, true, im_writable());
    let names: Vec<&str> = b.engines().iter().map(|e| e.key.as_str()).collect();
    assert_eq!(names, ["ffmpeg", "imagemagick", "pandoc"]);
}

#[test]
fn target_capabilities() {
    let b = fake(true, true, true, true, im_writable());
    let targets = b.targets_for("png");
    assert!(!targets.contains(&"png".to_string()));
    assert!(!targets.contains(&"heic".to_string()));
    assert!(!targets.contains(&"svg".to_string()));
    assert_eq!(targets[0], "jpg");

    let mut heic_ok = im_writable().unwrap();
    heic_ok.insert("HEIC".into());
    assert!(fake(true, true, true, true, Some(heic_ok)).targets_for("jpg").contains(&"heic".to_string()));

    let unprobed = fake(true, true, true, true, None).targets_for("jpg");
    assert!(unprobed.contains(&"png".to_string()) && !unprobed.contains(&"heic".to_string()));

    let no_ffmpeg = fake(false, true, true, true, im_writable());
    assert!(no_ffmpeg.targets_for("wav").is_empty() && no_ffmpeg.targets_for("mp4").is_empty());
    assert!(!no_ffmpeg.targets_for("png").is_empty());

    assert_eq!(fake(true, true, true, true, im_writable()).targets_for("md")[0], "pdf");
    let no_pdf = fake(true, true, true, false, im_writable()).targets_for("md");
    assert!(!no_pdf.contains(&"pdf".to_string()) && no_pdf.contains(&"docx".to_string()));
    assert!(fake(true, true, false, true, im_writable()).targets_for("md").is_empty());
    assert!(b.targets_for("nope").is_empty());

    let none = fake(false, false, false, true, im_writable());
    assert_eq!(none.missing_backend_for("wav"), Some("FFmpeg"));
    assert_eq!(none.missing_backend_for("mp4"), Some("FFmpeg"));
    assert_eq!(none.missing_backend_for("png"), Some("ImageMagick"));
    assert_eq!(none.missing_backend_for("md"), Some("Pandoc"));
    assert_eq!(none.missing_backend_for("nope"), None);
    assert_eq!(b.missing_backend_for("png"), None);
}

#[test]
fn output_naming() {
    let dir = tmpdir("naming");
    let reserved = HashSet::new();
    assert_eq!(unique_output_path(&dir, "holiday", "webp", &reserved), dir.join("holiday.webp"));
    std::fs::write(dir.join("holiday.webp"), b"existing").unwrap();
    let first = unique_output_path(&dir, "holiday", "webp", &reserved);
    assert_eq!(first.file_name().unwrap(), "holiday (1).webp");
    let _ = std::fs::write(&first, b"new");
    assert_eq!(unique_output_path(&dir, "holiday", "webp", &reserved).file_name().unwrap(), "holiday (2).webp");

    let mut reserved2 = HashSet::new();
    let a = unique_output_path(&dir, "clip", "mp4", &reserved2);
    reserved2.insert(path_key(&a));
    let b = unique_output_path(&dir, "clip", "mp4", &reserved2);
    assert_eq!(a.file_name().unwrap(), "clip.mp4");
    assert_eq!(b.file_name().unwrap(), "clip (1).mp4");
    assert_eq!(unique_output_path(&dir, "   ", "png", &reserved).file_name().unwrap(), "converted.png");

    let out = dir.join("result.webp");
    let t1 = make_temp_path(&out);
    let t2 = make_temp_path(&out);
    assert_ne!(t1, t2);
    assert_eq!(t1.parent(), out.parent());
    assert_eq!(t1.extension().unwrap(), "webp");
    assert!(t1.file_name().unwrap().to_string_lossy().starts_with(".transmute-"));
    let _ = std::fs::remove_dir_all(&dir);
}

fn job(dir: &Path, source_name: &str, source_fmt: &str, target: &str, out_name: &str) -> ConversionJob {
    let output = dir.join(out_name);
    let temp = make_temp_path(&output);
    ConversionJob { source: dir.join(source_name), source_fmt: source_fmt.into(), target: target.into(), output, temp, gif: GifOptions::default() }
}

fn has(argv: &[String], s: &str) -> bool { argv.iter().any(|a| a == s) }
fn contains_sub(argv: &[String], s: &str) -> bool { argv.iter().any(|a| a.contains(s)) }

#[test]
fn image_commands() {
    let dir = tmpdir("imgcmd");
    let b = fake(true, true, true, true, im_writable());
    let j = job(&dir, "photo.png", "png", "webp", "photo.webp");
    let spec = &build_commands(&j, &b).unwrap()[0];
    assert_eq!(spec.backend_key, "imagemagick");
    assert_eq!(spec.progress_mode, ProgressMode::Synthetic);
    assert_eq!(spec.argv[1], format!("{}[0]", j.source.display()));
    assert!(has(&spec.argv, "-auto-orient") && has(&spec.argv, "-quality"));
    assert_eq!(spec.argv.last().unwrap(), &j.temp.to_string_lossy());

    let jpg = build_commands(&job(&dir, "a.png", "png", "jpg", "a.jpg"), &b).unwrap()[0].argv.clone();
    assert!(has(&jpg, "-background") && has(&jpg, "#ffffff"));
    let gifj = job(&dir, "anim.gif", "gif", "gif", "anim-out.gif");
    let gif = build_commands(&gifj, &b).unwrap()[0].argv.clone();
    assert_eq!(gif[1], gifj.source.to_string_lossy());
    assert!(has(&gif, "-layers"));
    let ico = build_commands(&job(&dir, "a.png", "png", "ico", "a.ico"), &b).unwrap()[0].argv.clone();
    assert!(has(&ico, "icon:auto-resize=256,128,64,48,32,16"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn audio_video_commands() {
    let dir = tmpdir("avcmd");
    let b = fake(true, true, true, true, im_writable());
    let wav = build_commands(&job(&dir, "sound.wav", "wav", "mp3", "sound.mp3"), &b).unwrap()[0].argv.clone();
    assert!(has(&wav, "-progress") && has(&wav, "pipe:1") && has(&wav, "libmp3lame") && has(&wav, "-vn"));
    let webm = build_commands(&job(&dir, "clip.mp4", "mp4", "webm", "clip.webm"), &b).unwrap()[0].argv.clone();
    assert!(has(&webm, "libvpx-vp9") && has(&webm, "libopus") && has(&webm, "0:a:0?"));
    let mp4 = build_commands(&job(&dir, "clip.webm", "webm", "mp4", "clip.mp4"), &b).unwrap()[0].argv.clone();
    assert!(has(&mp4, "libx264") && has(&mp4, "+faststart"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn gif_two_pass_with_quality_fix() {
    let dir = tmpdir("gif");
    let b = fake(true, true, true, true, im_writable());
    let j = job(&dir, "clip.mp4", "mp4", "gif", "clip.gif");
    // Source fps 24: default Source mode must keep 24 (not the old hard 15).
    let steps = build_commands_with(&j, &b, Some((24, 1)), false).unwrap();
    assert_eq!(steps.len(), 2);
    let pass1 = &steps[0].argv;
    assert!(contains_sub(pass1, "palettegen=max_colors=256:stats_mode=full:reserve_transparent=0"));
    assert!(contains_sub(pass1, "fps=24"));
    assert!(contains_sub(pass1, "scale='min(1280,iw)':-2:flags=lanczos,setsar=1"));
    assert!(!contains_sub(pass1, "stats_mode=diff"));
    let pass2 = &steps[1].argv;
    assert!(contains_sub(pass2, "paletteuse=dither=sierra2_4a:diff_mode=rectangle"));
    assert!(has(pass2, "-loop"));
    // 60fps source caps at 30; explicit options win.
    let capped = build_commands_with(&j, &b, Some((60, 1)), false).unwrap();
    assert!(contains_sub(&capped[0].argv, "fps=30"));
    let pal = palette_path(&j);
    assert!(pal.to_string_lossy().ends_with(".palette.png"));
    assert!(pass1.iter().any(|a| a == &pal.to_string_lossy()));

    let mut j15 = job(&dir, "clip.mp4", "mp4", "gif", "clip.gif");
    j15.gif = GifOptions { fps: GifFps::Fixed(15), width: GifWidth::Fixed(480) };
    let fixed = build_commands_with(&j15, &b, Some((24, 1)), false).unwrap();
    assert!(contains_sub(&fixed[0].argv, "fps=15") && contains_sub(&fixed[0].argv, "min(480,iw)"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn document_commands_and_errors() {
    let dir = tmpdir("doc");
    let b = fake(true, true, true, true, im_writable());
    let j = job(&dir, "notes.md", "md", "pdf", "notes.pdf");
    let argv = build_commands(&j, &b).unwrap()[0].argv.clone();
    assert_eq!(argv[1], j.source.to_string_lossy());
    assert!(has(&argv, "markdown"));
    assert!(has(&argv, &format!("--resource-path={}", dir.display())));
    assert!(has(&argv, "--pdf-engine=/opt/fake/typst"));
    assert!(!has(&argv, "--embed-resources"));
    assert_eq!(argv[argv.iter().position(|a| a == "-o").unwrap() + 1], j.temp.to_string_lossy());

    let html = build_commands(&job(&dir, "notes.md", "md", "html", "notes.html"), &b).unwrap()[0].argv.clone();
    assert!(has(&html, "html5") && has(&html, "-s") && has(&html, "--embed-resources"));
    let md = build_commands(&job(&dir, "notes.docx", "docx", "md", "notes.md"), &b).unwrap()[0].argv.clone();
    assert!(has(&md, "gfm") && has(&md, "--wrap=none") && !has(&md, "--embed-resources"));

    assert!(build_commands(&job(&dir, "notes.md", "md", "pdf", "n.pdf"), &fake(true, true, true, false, im_writable())).is_err());
    assert!(build_commands(&job(&dir, "a.png", "png", "webp", "a.webp"), &fake(true, false, true, true, im_writable())).is_err());
    assert!(build_commands(&job(&dir, "a.wav", "wav", "mp3", "a.mp3"), &fake(false, true, true, true, im_writable())).is_err());
    assert!(build_commands(&job(&dir, "a.md", "md", "html", "a.html"), &fake(true, true, false, true, im_writable())).is_err());
    assert!(build_commands(&job(&dir, "a.bin", "bin", "png", "a.png"), &b).is_err());
    assert!(build_commands(&job(&dir, "a.wav", "wav", "png", "a.png"), &b).is_err());

    let created = ConversionJob::create(dir.join("song.wav"), "mp3", dir.join("song.mp3"));
    assert_eq!(created.source_fmt, "wav");
    assert!(created.temp.file_name().unwrap().to_string_lossy().starts_with(".transmute-"));
    assert!(ffprobe_duration(None, &dir.join("missing.wav")).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clean_error_behaviour() {
    let stderr = "frame=   12 fps=0.0 q=28.0 size=0kB time=00:00:00.50 bitrate=N/A speed=1.0x\nout_time_us=500000\nprogress=continue\n\x1b[AVideo: Invalid data found when processing input\x1b[0m\n";
    assert_eq!(clean_error(stderr, Some(1), "FFmpeg"), "Video: Invalid data found when processing input");
    assert!(clean_error("\u{fffd}bad thing: boom\n", Some(1), "Pandoc").contains("boom"));
    assert_eq!(clean_error("", Some(3), "FFmpeg"), "FFmpeg exited with status 3.");
    assert_eq!(clean_error("", Some(0), "Pandoc"), "Pandoc could not complete the conversion.");
    let long = clean_error_max(&"x".repeat(900), Some(1), "ImageMagick", 80);
    assert_eq!(long.chars().count(), 80);
    assert!(long.ends_with('…'));
    assert_eq!(clean_error("[png @ 0x1] first hint\n[png @ 0x1] real error message\n", Some(1), "FFmpeg"), "[png @ 0x1] real error message");
}
