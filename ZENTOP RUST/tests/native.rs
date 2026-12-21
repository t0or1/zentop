#[cfg(unix)]
use std::process::Command;
#[cfg(unix)]
use zentop::native::set_affinity;
use zentop::native::{get_affinity, get_exe_path};

#[test]
fn resolves_executable_and_handles_missing_pid() {
    assert_eq!(
        get_exe_path(std::process::id() as i32),
        std::env::current_exe().ok(),
    );
    assert_eq!(get_exe_path(-1), None);
    assert!(get_affinity(-1, 1024).is_empty());
}

#[cfg(unix)]
#[test]
fn changes_only_the_child_affinity_and_rejects_invalid_mask() {
    let mut child = Command::new("/bin/sleep").arg("30").spawn().unwrap();
    let pid = child.id() as i32;
    let original = get_affinity(pid, 1024);
    let core = original.first().copied();
    let changed = core.is_some_and(|core| set_affinity(pid, &[core]));
    let observed = get_affinity(pid, 1024);
    let empty_accepted = set_affinity(pid, &[]);
    let invalid_accepted = set_affinity(pid, &[usize::MAX]);
    child.kill().unwrap();
    child.wait().unwrap();

    assert!(changed);
    assert_eq!(observed, core.into_iter().collect::<Vec<_>>());
    assert!(!empty_accepted);
    assert!(!invalid_accepted);
}
