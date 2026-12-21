use serde_json::{Value, json};
use std::fs;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use zentop::filesystems_data::ScanEntry;
use zentop::scan_cache::ScanCache;

#[test]
fn reads_vala_cache_and_preserves_the_disk_schema() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disk_scans.json");
    fs::write(
        &path,
        r#"{"version":1,"last":"/demo disk","scans":{"/demo disk":{"scanned_at":100,"seconds":1.25,"used":4096,"entries":[["é",512,false]]}}}"#,
    )
    .unwrap();
    let mut cache = ScanCache::from_path(&path);
    assert_eq!(cache.last.as_deref(), Some(Path::new("/demo disk")));
    let old = cache.get_scan("/demo disk").unwrap();
    assert_eq!(old.entries, [ScanEntry::new("é", 512, false)]);
    assert_eq!(old.item_count(), 1);
    assert_eq!(old.used_then, 4096);
    assert_eq!(old.scanned_at, 100);

    let new = ScanEntry::new("folder\n\"\\δ", u64::MAX, true);
    cache
        .put("/other", std::slice::from_ref(&new), 2.5, 8192)
        .unwrap();
    let raw: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(raw["version"], 1);
    assert_eq!(raw["last"], "/other");
    assert!(raw["scans"]["/demo disk"].get("item_count").is_none());
    assert_eq!(
        raw["scans"]["/other"]["entries"],
        json!([["folder\n\"\\δ", -1, true]])
    );

    let reopened = ScanCache::from_path(path);
    assert_eq!(reopened.get_scan("/other").unwrap().entries, [new]);
    assert!(reopened.get_scan("/demo disk").is_some());
}

#[test]
fn keeps_two_thousand_largest_items_and_sums_the_tail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new/disk_scans.json");
    let sorted: Vec<_> = (1..=2002)
        .rev()
        .map(|size| ScanEntry::new(size.to_string(), size, false))
        .collect();
    let mut cache = ScanCache::from_path(&path);
    cache.put("/demo", &sorted, 0.75, 2048).unwrap();

    let cache = ScanCache::from_path(path);
    let scan = cache.get_scan("/demo").unwrap();
    assert_eq!(scan.item_count(), 2002);
    let entries = &scan.entries;
    assert_eq!(&entries[..2000], &sorted[..2000]);
    assert_eq!(entries.len(), 2001);
    assert_eq!(entries[2000], ScanEntry::new("2 smaller items", 3, false));
}

#[test]
fn falls_back_to_the_stored_rows_when_item_count_is_invalid() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disk_scans.json");
    fs::write(
        &path,
        r#"{"version":1,"scans":{"/demo":{"item_count":1,"entries":[["a",8,true],["b",4,false]]}}}"#,
    )
    .unwrap();

    let cache = ScanCache::from_path(path);
    assert_eq!(cache.get_scan("/demo").unwrap().item_count(), 2);
}

#[test]
fn writes_an_equivalent_mountpoint_using_the_latest_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disk_scans.json");
    let mut cache = ScanCache::from_path(&path);
    cache.put("/demo/disk", &[], 1.0, 100).unwrap();
    cache.put("/demo/./disk", &[], 2.0, 200).unwrap();

    let json: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(json["last"], "/demo/./disk");
    assert_eq!(json["scans"]["/demo/./disk"]["used"], 200);
    assert!(json["scans"].get("/demo/disk").is_none());
}

#[test]
fn drops_the_oldest_disk_when_adding_a_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disk_scans.json");
    let mut root = json!({"version": 1, "scans": {}});
    for i in 0..32 {
        root["scans"][format!("/disk{i}")] = json!({"scanned_at": i, "entries": []});
    }
    fs::write(&path, root.to_string()).unwrap();
    let mut cache = ScanCache::from_path(&path);
    cache.put("/new", &[], 0.5, 2048).unwrap();

    let cache = ScanCache::from_path(path);
    assert!(cache.get_scan("/disk0").is_none());
    assert!(cache.get_scan("/disk1").is_some());
    assert!(cache.get_scan("/disk31").is_some());
    assert!(cache.get_scan("/new").is_some());
    assert_eq!(cache.last.as_deref(), Some(Path::new("/new")));
}

#[test]
fn starts_empty_if_the_cache_is_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disk_scans.json");
    fs::write(&path, b"{ incomplete").unwrap();
    let mut cache = ScanCache::from_path(&path);
    assert!(cache.last.is_none());
    assert!(cache.get_scan("/demo").is_none());
    cache.put("/demo", &[], 0.0, 0).unwrap();
    assert!(ScanCache::from_path(path).get_scan("/demo").is_some());
}

#[cfg(unix)]
#[test]
fn keeps_raw_mountpoint_bytes_and_distinct_utf8_paths() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disk_scans.json");
    let raw_mount = Path::new(std::ffi::OsStr::from_bytes(b"/disk-\xff"));
    let utf8_mount = Path::new("/disk-�");
    let mut cache = ScanCache::from_path(&path);
    cache
        .put(utf8_mount, &[ScanEntry::new("utf8", 100, false)], 1.0, 100)
        .unwrap();
    cache
        .put(raw_mount, &[ScanEntry::new("raw", 200, false)], 2.0, 200)
        .unwrap();

    let reopened = ScanCache::from_path(&path);
    assert_eq!(reopened.last.as_deref(), Some(raw_mount));
    assert_eq!(reopened.get_scan(raw_mount).unwrap().entries[0].name, "raw");
    assert_eq!(
        reopened.get_scan(utf8_mount).unwrap().entries[0].name,
        "utf8"
    );
    let json: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(json["version"], 1);
    assert_eq!(json["scans"]["/disk-�"]["entries"][0][0], "utf8");
    assert_eq!(json["raw_scans"][0]["item_count"], 1);
}

#[test]
fn preserves_valid_rows_if_a_legacy_cache_needs_the_tolerant_decoder() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cache.json");
    let contents = r#"{"last":"/a","scans":{"/a":{"entries":[["é",-1,true],["broken"],["ok",18446744073709551615,false,5]]},"/b":{"entries":[["b",1,false]]}}}"#;
    fs::write(&path, contents).unwrap();
    let data = ScanCache::from_path(&path);
    assert_eq!(
        data.get_scan("/a").unwrap().entries,
        [
            ScanEntry::new("é", u64::MAX, true),
            ScanEntry::new("ok", u64::MAX, false)
        ]
    );
    assert_eq!(data.get_scan("/b").unwrap().entries.len(), 1);
    fs::write(
        &path,
        r#"{"last":"/a","scans":{"/a":{"entries":[]}}} trailing"#,
    )
    .unwrap();
    let data = ScanCache::from_path(&path);
    assert!(data.last.is_none() && data.get_scan("/a").is_none());
}
