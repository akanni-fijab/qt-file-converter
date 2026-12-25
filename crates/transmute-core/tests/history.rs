use std::path::PathBuf;
use transmute_core::history::{HistoryStore, RecordParams, FAILED, SUCCESS};

fn tmp_db(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("transmute-core-hist-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.join("history.db")
}

fn record(store: &HistoryStore, src: &str, target: &str, status: &str, when: Option<&str>) -> i64 {
    store.record(&RecordParams {
        source_path: &PathBuf::from(src),
        source_format: "png",
        target_format: target,
        output_path: Some(&PathBuf::from("/tmp/out.webp")),
        status,
        error: "",
        duration_ms: 12,
        output_size: 34,
        created_at: when.map(|s| s.to_string()),
    }).unwrap()
}

#[test]
fn record_list_counts_clear() {
    let db = tmp_db("basic");
    let store = HistoryStore::open(Some(&db)).unwrap();
    assert_eq!(store.count().unwrap(), 0);
    let id1 = record(&store, "/tmp/a.png", "webp", SUCCESS, Some("2026-12-25T10:00:00+01:00"));
    let id2 = record(&store, "/tmp/b.png", "webp", FAILED, Some("2026-12-25T11:00:00+01:00"));
    assert!(id2 > id1);

    // Reopen: persists across instances.
    let store = HistoryStore::open(Some(&db)).unwrap();
    let entries = store.list_entries(500, None).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].id, id2); // newest first
    assert_eq!(entries[0].status, FAILED);
    assert_eq!(entries[0].timestamp_label(), "25 Dec 2026 · 11:00:00");
    assert_eq!(entries[0].output_folder(), PathBuf::from("/tmp"));
    let counts = store.counts().unwrap();
    assert_eq!((counts.success, counts.failed, counts.total), (1, 1, 2));
    assert_eq!(store.list_entries(500, Some(FAILED)).unwrap().len(), 1);
    assert_eq!(store.list_entries(1, None).unwrap().len(), 1);

    store.clear().unwrap();
    assert_eq!(store.count().unwrap(), 0);

    // Default timestamp (sqlite localtime) is ISO-like and parseable by the label.
    record(&store, "/tmp/c.png", "webp", SUCCESS, None);
    let label = store.list_entries(500, None).unwrap()[0].timestamp_label();
    assert!(label.contains('·') && label.len() > 10, "label={label}");
    assert!(store.record(&RecordParams {
        source_path: &PathBuf::from("/tmp/x.png"), source_format: "png", target_format: "webp",
        output_path: None, status: "bogus", error: "", duration_ms: 0, output_size: 0, created_at: None,
    }).is_err());
    let _ = std::fs::remove_dir_all(db.parent().unwrap());
}
