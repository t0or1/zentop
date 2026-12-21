#![cfg(unix)]

use std::fs;
use zentop::proc_reader::{ProcReader, Scan};

#[test]
fn reads_from_offset_zero_and_keeps_original_descriptor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stat");
    fs::write(&path, b"abcde").unwrap();
    let mut reader = ProcReader::new(&path, 5);

    assert!(reader.read(false));
    assert_eq!(reader.bytes(), b"abcd");
    fs::write(&path, b"fg").unwrap();
    assert!(reader.read(false));
    assert_eq!(reader.bytes(), b"fg");

    fs::rename(&path, dir.path().join("old_stat")).unwrap();
    fs::write(&path, b"new").unwrap();
    assert!(reader.read(true));
    assert_eq!(reader.bytes(), b"fg");
}

#[test]
fn reopens_a_failed_descriptor_only_on_request() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stat");
    let mut reader = ProcReader::new(&path, 16);
    assert!(!reader.read(true));
    fs::create_dir(&path).unwrap();
    assert!(!reader.read(false));

    fs::rename(&path, dir.path().join("old_stat")).unwrap();
    fs::write(&path, b"cpu 12\n").unwrap();
    assert!(!reader.read(false));
    assert!(reader.bytes().is_empty());
    assert!(reader.read(true));
    assert_eq!(reader.bytes(), b"cpu 12\n");
}

#[test]
fn complete_reads_grow_and_keep_the_original_descriptor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("net-dev");
    let contents = (0..50_000)
        .map(|index| (index % 251) as u8)
        .collect::<Vec<_>>();
    fs::write(&path, &contents).unwrap();
    let mut reader = ProcReader::new(&path, 8);
    assert!(reader.read_all(false));
    assert_eq!(reader.bytes(), contents);

    fs::rename(&path, dir.path().join("old-net-dev")).unwrap();
    fs::write(&path, "new device table").unwrap();
    assert!(reader.read_all(true));
    assert_eq!(reader.bytes(), contents);
    fs::write(dir.path().join("old-net-dev"), b"short").unwrap();
    assert!(reader.read_all(true));
    assert_eq!(reader.bytes(), b"short");
}

#[test]
fn scan_respects_line_boundaries_and_optional_numbers() {
    let mut scan = Scan::new(b"cpu   18 27\nnet:  44 0\n");
    assert!(scan.starts_with(b"cpu"));
    scan.skip(3);
    assert_eq!(scan.next_uint(), Some(18));
    assert_eq!(scan.next_uint(), Some(27));
    assert_eq!(scan.next_uint(), None);
    assert!(!scan.skip_past(b':'));
    scan.next_line();
    assert!(scan.skip_past(b':'));
    assert_eq!(scan.next_uint(), Some(44));
    assert_eq!(scan.next_uint(), Some(0));
    scan.next_line();
    assert!(scan.at_end());
    assert_eq!(scan.next_uint(), None);
}
