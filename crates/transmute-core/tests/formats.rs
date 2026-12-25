use transmute_core::formats::*;

#[test]
fn extension_lookup() {
    assert_eq!(format_for_extension("jpeg").unwrap().id, "jpg");
    assert_eq!(format_for_extension(".JPG").unwrap().id, "jpg");
    assert_eq!(format_for_extension("tif").unwrap().id, "tiff");
    assert_eq!(format_for_extension("markdown").unwrap().id, "md");
    assert_eq!(format_for_extension("m2ts").unwrap().id, "ts");
    // PDF is output-only, SVG output-only
    assert!(format_for_extension("pdf").is_none());
    assert!(format_for_extension("xyz").is_none());
    assert!(!get_format("svg").unwrap().can_output);
    assert!(!get_format("pdf").unwrap().can_input);
    assert!(get_format("flv").unwrap().can_input && !get_format("flv").unwrap().can_output);
}

#[test]
fn base_targets_exclude_self_and_non_outputs() {
    let png = base_targets("png");
    assert!(!png.contains(&"png".to_string()));
    assert!(!png.contains(&"svg".to_string()));
    assert!(png.contains(&"webp".to_string()));
    let mp4 = base_targets("mp4");
    assert!(mp4.contains(&"gif".to_string()));
    assert!(mp4.contains(&"mp3".to_string())); // audio extract
    assert!(!mp4.contains(&"mp4".to_string()));
    let md = base_targets("md");
    assert_eq!(md[0], "pdf");
    assert!(base_targets("nope").is_empty());
}

#[test]
fn preferred_targets() {
    let pick = |src: &str, avail: &[&str]| preferred_target(src, &avail.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
    assert_eq!(pick("png", &["png", "webp", "jpg"]), "webp");
    assert_eq!(pick("jpg", &["webp", "bmp"]), "webp"); // wanted png unavailable -> first available
    assert_eq!(pick("mp3", &["mp3", "wav"]), "wav");
    assert_eq!(pick("wav", &["wav", "mp3"]), "mp3");
    assert_eq!(pick("mp4", &["mp4", "webm", "mkv"]), "webm");
    assert_eq!(pick("webm", &["mp4", "webm"]), "mp4");
    assert_eq!(pick("md", &["docx", "pdf"]), "pdf");
    assert_eq!(pick("md", &["html", "docx"]), "docx");
    assert!(preferred_target("png", &[]).is_none());
}

#[test]
fn pandoc_maps() {
    assert_eq!(conversion_reader("txt"), Some("markdown"));
    assert_eq!(conversion_reader("tex"), Some("latex"));
    assert_eq!(conversion_writer("html"), Some("html5"));
    assert_eq!(conversion_writer("md"), Some("gfm"));
    assert_eq!(conversion_writer("pdf"), Some("pdf"));
    assert!(conversion_reader("png").is_none());
    assert_eq!(target_category("gif"), Some(Category::Image));
    assert!(supported_input_extensions().contains(&"docx".to_string()));
}
