//! The crate's own guard: where its tests stand.

use std::path::Path;

/// No file of this crate holds a test module with a body
/// ([`assert_tests_apart`](crate::fsx::assert_tests_apart) says why).
#[test]
fn test_modules_are_files_of_their_own() {
    crate::fsx::assert_tests_apart(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
}
