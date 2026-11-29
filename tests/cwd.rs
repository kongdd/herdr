use super::*;

#[test]
fn fragmented_cwd_report() {
    let path = std::env::current_dir().unwrap();
    let bytes = format!("\x1b]9;9;{}\x1b\\", path.display());
    let mut report = CwdReport::default();
    for b in bytes.as_bytes() {
        report.observe(&[*b]);
    }
    assert_eq!(report.latest(), Some(path.as_path()));
}
