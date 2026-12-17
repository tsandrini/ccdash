use super::*;

#[test]
fn paths_and_sessions() {
    let id = "1ee78b00-59c7-4bf5-b462-ef39161f7d8d";
    assert!(valid_path("projects/-home-x/a.jsonl"));
    for bad in ["", "/etc/passwd", "a/../b", "a//b", "./a", "a/", "a/./b"] {
        assert!(!valid_path(bad), "{bad}");
    }
    assert_eq!(
        session_of(&format!("projects/-home-x/{id}.jsonl")),
        Some(id)
    );
    assert_eq!(
        session_of(&format!("projects/-home-x/{id}/subagents/agent-1.jsonl")),
        Some(id)
    );
    assert_eq!(session_of(&format!("file-history/{id}/abc@v2")), Some(id));
    assert_eq!(session_of("plans/a-plan.md"), None);
    assert_eq!(session_of(HISTORY), None);
}

#[test]
fn globs_span_directories() {
    assert!(glob("projects/*", "projects/-home-x/a.jsonl"));
    assert!(glob("history.jsonl", "history.jsonl"));
    assert!(glob("projects/-tmp-*", "projects/-tmp-abc/s.jsonl"));
    assert!(!glob("projects/-tmp-*", "projects/-home-x/s.jsonl"));
    assert!(!glob("plans/*", "projects/x"));
    assert!(glob("a?c", "abc"));
}

#[test]
fn fingerprints_tell_appends_from_rewrites() {
    let dir = std::env::temp_dir().join(format!("ccdash-fp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("f");
    let base: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&path, &base).unwrap();
    let before = fp_of(&path, base.len() as u64).unwrap();
    let mut grown = base.clone();
    grown.extend_from_slice(b"more");
    std::fs::write(&path, &grown).unwrap();
    assert_eq!(fp_of(&path, base.len() as u64).unwrap(), before);
    let mut rewritten = base.clone();
    rewritten[99_990] ^= 1;
    std::fs::write(&path, &rewritten).unwrap();
    assert_ne!(fp_of(&path, base.len() as u64).unwrap(), before);
    assert!(fp_of(&path, 1 << 30).is_err());
    assert_eq!(fp_of(&path, 0).unwrap(), hex(digest(&SHA256, b"").as_ref()));
    std::fs::remove_dir_all(&dir).unwrap();
}
