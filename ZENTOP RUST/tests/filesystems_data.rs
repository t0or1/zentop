#![cfg(unix)]

use rustix::fs::statvfs;
use rustix::process::{Resource, Rlimit, setrlimit};
use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use tempfile::tempdir;
use zentop::filesystems_data::{PartitionReader, ScanEntry, scan};

fn allocated(path: impl AsRef<Path>) -> u64 {
    fs::metadata(path).unwrap().blocks() * 512
}

#[test]
fn scan_counts_allocated_blocks_once_and_excludes_links_to_other_paths() {
    let tmp = tempdir().unwrap();
    let root = tmp.path().join("disk with spaces");
    let first = root.join("first");
    let deep = first.join("nested");
    let second = root.join("second");
    fs::create_dir_all(&deep).unwrap();
    fs::create_dir(&second).unwrap();

    let payload = deep.join("real");
    fs::write(&payload, [b'x'; 9000]).unwrap();
    fs::hard_link(&payload, first.join("hard-link")).unwrap();
    let sparse = second.join("sparse");
    let mut file = File::create(&sparse).unwrap();
    file.seek(SeekFrom::Start(512 * 1024 * 1024)).unwrap();
    file.write_all(b"allocated").unwrap();
    let loose = root.join("loose");
    fs::write(&loose, [b'y'; 9000]).unwrap();
    fs::hard_link(&loose, second.join("same-loose")).unwrap();
    symlink(&first, root.join("symlink")).unwrap();
    symlink(&payload, deep.join("payload-symlink")).unwrap();
    File::create(root.join("zero-blocks")).unwrap();

    let mut actual = scan(&root, &AtomicBool::new(false)).unwrap();
    actual.sort_by(|a, b| a.name.cmp(&b.name));
    let mut expected = vec![
        ScanEntry::new(
            "first",
            allocated(&first) + allocated(&deep) + allocated(&payload),
            true,
        ),
        ScanEntry::new("loose", allocated(&loose), false),
        ScanEntry::new("second", allocated(&second) + allocated(&sparse), true),
        ScanEntry::new("zero-blocks", allocated(root.join("zero-blocks")), false),
    ];
    expected.retain(|entry| entry.size > 0);
    assert_eq!(actual, expected);
}

#[test]
fn scans_several_subtrees_without_counting_a_shared_inode_twice() {
    let dir = tempdir().unwrap();
    let mut directories = Vec::new();
    for i in 0..32 {
        let subtree = dir.path().join(i.to_string()).join("nested");
        fs::create_dir_all(&subtree).unwrap();
        directories.push(subtree);
    }
    let payload = directories[0].join("payload");
    fs::write(&payload, [b'x'; 9000]).unwrap();
    for nested in &directories[1..] {
        fs::hard_link(&payload, nested.join("duplicate")).unwrap();
    }
    let sizes: u64 = scan(dir.path(), &AtomicBool::new(false))
        .unwrap()
        .iter()
        .map(|entry| entry.size)
        .sum();
    let directories_size: u64 = directories
        .iter()
        .map(|nested| allocated(nested) + allocated(nested.parent().unwrap()))
        .sum();
    assert_eq!(sizes, directories_size + allocated(&payload));
}

#[test]
fn cancellation_and_an_unreadable_root_are_distinct() {
    let tmp = tempdir().unwrap();
    let file = tmp.path().join("file");
    fs::write(&file, b"content").unwrap();

    assert!(scan(tmp.path(), &AtomicBool::new(true)).unwrap().is_empty());
    assert!(scan(&file, &AtomicBool::new(false)).is_err());
    assert!(scan(tmp.path().join("missing"), &AtomicBool::new(false)).is_err());
}

#[test]
fn wide_tree_under_descriptor_limit() {
    const ROOT: &str = "ZENTOP_TEST_WIDE_SCAN_ROOT";
    const DIRS: usize = 200;
    if let Some(root) = std::env::var_os(ROOT) {
        setrlimit(
            Resource::Nofile,
            Rlimit {
                current: Some(64),
                maximum: Some(64),
            },
        )
        .unwrap();
        let entries = scan(Path::new(&root), &AtomicBool::new(false)).unwrap();
        assert_eq!(entries.len(), DIRS);
        let expected: u64 = (0..DIRS)
            .map(|i| {
                let child = Path::new(&root).join(i.to_string());
                allocated(&child) + allocated(child.join("payload"))
            })
            .sum();
        assert_eq!(
            entries.iter().map(|entry| entry.size).sum::<u64>(),
            expected
        );
        return;
    }

    let root = tempdir().unwrap();
    for i in 0..DIRS {
        let child = root.path().join(i.to_string());
        fs::create_dir(&child).unwrap();
        fs::write(child.join("payload"), [1_u8; 8192]).unwrap();
    }
    run_scan_subprocess("wide_tree_under_descriptor_limit", ROOT, root.path());
}

#[test]
fn directory_read_failure_is_not_end_of_directory() {
    const ROOT: &str = "ZENTOP_TEST_SCAN_READ_ERROR_ROOT";
    if let Some(root) = std::env::var_os(ROOT) {
        fail_directory_reads();
        let error = scan(Path::new(&root), &AtomicBool::new(false)).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::EIO));
        return;
    }

    let root = tempdir().unwrap();
    fs::write(root.path().join("payload"), [1_u8; 8192]).unwrap();
    run_scan_subprocess(
        "directory_read_failure_is_not_end_of_directory",
        ROOT,
        root.path(),
    );
}

fn run_scan_subprocess(test: &str, root_var: &str, root: &Path) {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(root_var, root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn fail_directory_reads() {
    let mut filter = [
        libc::sock_filter {
            code: (libc::BPF_LD | libc::BPF_W | libc::BPF_ABS) as u16,
            jt: 0,
            jf: 0,
            k: 0,
        },
        libc::sock_filter {
            code: (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16,
            jt: 0,
            jf: 1,
            k: libc::SYS_getdents64 as u32,
        },
        libc::sock_filter {
            code: (libc::BPF_RET | libc::BPF_K) as u16,
            jt: 0,
            jf: 0,
            k: libc::SECCOMP_RET_ERRNO | libc::EIO as u32,
        },
        libc::sock_filter {
            code: (libc::BPF_RET | libc::BPF_K) as u16,
            jt: 0,
            jf: 0,
            k: libc::SECCOMP_RET_ALLOW,
        },
    ];
    let program = libc::sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_mut_ptr(),
    };
    // SAFETY: these prctl calls install a live, four-instruction filter on the subprocess's test thread.
    unsafe {
        assert_eq!(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0), 0);
        assert_eq!(
            libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &program),
            0
        );
    }
}

#[test]
fn partition_usage_matches_live_capacity_and_available_block_formula() {
    for p in PartitionReader::default().partitions() {
        assert_ne!(p.device, Path::new("none"));
        assert_eq!(p.total, {
            let stat = statvfs(&p.mountpoint).unwrap();
            stat.f_blocks * stat.f_frsize
        });
        let denominator = p.used + p.free;
        let expected = if denominator == 0 {
            0.0
        } else {
            p.used as f64 / denominator as f64 * 100.0
        };
        assert_eq!(p.percent, expected);
    }
}
