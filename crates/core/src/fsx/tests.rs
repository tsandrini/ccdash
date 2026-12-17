use super::*;

#[test]
fn a_directory_takes_a_time() {
    let dir = std::env::temp_dir().join(format!("ccdash-fsx-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let then = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    set_dir_modified(&dir, then).unwrap();
    assert_eq!(std::fs::metadata(&dir).unwrap().modified().unwrap(), then);
    assert!(set_dir_modified(&dir.join("missing"), then).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
