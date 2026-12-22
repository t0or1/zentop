use std::io::{Error, ErrorKind};
#[derive(Default)]
pub(super) struct ScanErrors {
    denied: usize,
    first: Option<Error>,
}
impl ScanErrors {
    pub fn record(&mut self, e: Error) {
        if e.kind() == ErrorKind::PermissionDenied {
            self.denied += 1;
        } else {
            self.first.get_or_insert(e);
        }
    }
    pub fn merge(&mut self, other: Self) {
        self.denied += other.denied;
        self.first = self.first.take().or(other.first);
    }
    pub fn finish(self) -> Option<Error> {
        self.first.or_else(|| {
            (self.denied > 0).then(|| {
                Error::new(
                    ErrorKind::PermissionDenied,
                    format!(
                        "{} protected {} skipped",
                        self.denied,
                        if self.denied == 1 { "item" } else { "items" }
                    ),
                )
            })
        })
    }
}
#[test]
fn protected_items_are_counted_without_masking_other_failures() {
    let mut issues = ScanErrors::default();
    issues.record(ErrorKind::PermissionDenied.into());
    let mut worker = ScanErrors::default();
    worker.record(ErrorKind::PermissionDenied.into());
    issues.merge(worker);
    assert!(issues.finish().unwrap().to_string().contains("2 protected"));
    let mut mixed = ScanErrors::default();
    mixed.record(ErrorKind::PermissionDenied.into());
    mixed.record(Error::other("drive unavailable"));
    assert!(
        mixed
            .finish()
            .unwrap()
            .to_string()
            .contains("drive unavailable")
    );
    assert!(ScanErrors::default().finish().is_none());
}
