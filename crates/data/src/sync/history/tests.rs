use super::*;

#[test]
fn history_lines_merge_once() {
    let conn = crate::store::memory();
    let lines = vec!["{\"a\":1}".to_owned(), "{\"b\":2}".to_owned()];
    assert_eq!(add(&conn, "navi", &lines, 1).unwrap(), 2);
    assert_eq!(add(&conn, "flat", &lines, 2).unwrap(), 0);
    let first = page(&conn, 0, 1).unwrap();
    assert_eq!(first.lines, vec![(1, lines[0].clone())]);
    assert!(first.more);
    assert_eq!(page(&conn, 1, 10).unwrap().lines.len(), 1);
}

#[test]
fn a_line_that_is_forgotten_leaves_its_number_unused() {
    let conn = crate::store::memory();
    let line = |session: &str| format!("{{\"sessionId\":\"{session}\"}}");
    let lines = [line("kept"), line("private"), "no json".to_owned()];
    assert_eq!(add(&conn, "navi", &lines, 1).unwrap(), 3);
    assert_eq!(forget(&conn, "private").unwrap(), 1);
    assert_eq!(forget(&conn, "private").unwrap(), 0);
    conn.execute("DELETE FROM sync_history WHERE id = 3", [])
        .unwrap();
    // a machine that has the three asks for what came after them
    add(&conn, "flat", &[line("next")], 2).unwrap();
    assert_eq!(page(&conn, 3, 10).unwrap().lines, [(4, line("next"))]);
}
