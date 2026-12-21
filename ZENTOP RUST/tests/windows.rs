#![cfg(windows)]

use std::{fs, sync::atomic::AtomicBool};
use zentop::{
    filesystems_data::scan, process_scan::ProcessCache, resources_data::ResourcesSampler,
};

#[test]
fn kernel_snapshot_tracks_our_own_process() {
    let mut cache = ProcessCache::new();
    let mut own = || {
        cache
            .refresh()
            .into_iter()
            .find(|row| row.pid == std::process::id() as i32)
            .unwrap()
    };
    let first = own();
    let next = own();
    assert!(first.start_ticks > 0);
    assert_eq!(first.start_ticks, next.start_ticks);
    assert!(!first.name.is_empty());
    assert!(next.cputime >= first.cputime);
    assert!(next.mem > 0);
}
#[test]
fn memory_and_core_arrays_are_consistent() {
    let mut sampler = ResourcesSampler::new();
    sampler.sample_cpu();
    sampler.sample_freqs();
    let mem = sampler.sample_memory();
    assert!(mem.total > 0 && mem.used <= mem.total);
    assert!(mem.swap_used <= mem.swap_total);
    assert!(!sampler.core_ids().is_empty());
    assert_eq!(sampler.core_ids().len(), sampler.cpu_cores.len());
    assert_eq!(sampler.core_ids().len(), sampler.core_mhz.len());
}
#[test]
fn scan_uses_logical_size_and_preserves_unicode() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Música");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("canción"), [1, 2, 3]).unwrap();
    let files = scan(dir.path(), &AtomicBool::new(false)).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "Música");
    assert_eq!(files[0].size, 3);
    assert!(files[0].is_dir);
}

#[test]
fn live_sampling_resolves_the_current_instance_over_multiple_ticks() {
    let mut cache = ProcessCache::new();
    let mut sampler = ResourcesSampler::new();
    let mut identity = None;
    let mut observed = false;
    for _ in 0..5 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        sampler.sample_cpu();
        if sampler.cpu_total.is_finite() {
            assert!((0.0..=100.0).contains(&sampler.cpu_total));
            observed = true;
        }
        let rows = cache.refresh();
        let mut own = rows.iter().filter(|r| r.pid == std::process::id() as i32);
        let r = own.next().expect("test process must remain present");
        assert!(own.next().is_none());
        assert_eq!(*identity.get_or_insert(r.start_ticks), r.start_ticks);
        assert!(r.cpu.is_finite() && r.cpu >= 0.);
    }
    assert!(observed, "no usable CPU sample in 500 ms");
}

#[test]
fn cancelled_directory_scan_does_not_read_subtrees() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("test");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("payload"), [17; 128]).unwrap();
    assert!(scan(dir.path(), &AtomicBool::new(true)).unwrap().is_empty());
    assert_eq!(
        scan(dir.path(), &AtomicBool::new(false)).unwrap()[0].size,
        128
    );
}
