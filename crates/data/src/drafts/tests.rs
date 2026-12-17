use super::*;

fn conn() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn
}

#[test]
fn keys() {
    assert!(valid_key("start"));
    assert!(valid_key("session:5e3f1c2a-0000-4000-8000-000000000001"));
    assert!(valid_key("issue:ccdash--panel-closes-live-sessions"));
    assert!(valid_key("resume:abc.def_1"));
    assert!(!valid_key(""));
    assert!(!valid_key("session:"));
    assert!(!valid_key("draft:x"));
    assert!(!valid_key("session:a/b"));
    assert!(!valid_key("session:a b"));
    assert!(!valid_key(&format!("session:{}", "a".repeat(200))));
}

#[test]
fn put_read_remove_and_expire() {
    let conn = conn();
    put(&conn, "start", "hello", 1_000).unwrap();
    put(&conn, "session:s1", "first", 2_000).unwrap();
    put(&conn, "session:s1", "second", 3_000).unwrap();
    let kept = all(&conn).unwrap();
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].key, "start");
    assert_eq!(kept[1].text, "second");
    assert_eq!(kept[1].updated_at, 3_000);
    assert!(put(&conn, "bogus", "x", 1).is_err());
    assert!(put(&conn, "start", &"x".repeat(MAX_TEXT + 1), 1).is_err());
    remove(&conn, "start").unwrap();
    assert_eq!(all(&conn).unwrap().len(), 1);
    // a write much later drops what nobody touched
    put(&conn, "resume:r", "later", 3_000 + KEEP_MS + 1).unwrap();
    let keys: Vec<String> = all(&conn).unwrap().into_iter().map(|d| d.key).collect();
    assert_eq!(keys, ["resume:r"]);
}
