use super::*;

fn report(path: &str, copy: &str, size: u64) -> ConflictReport {
    ConflictReport {
        path: path.into(),
        size,
        copy: copy.into(),
        details: None,
        former_hub: false,
    }
}

#[test]
fn conflicts_follow_the_machine_and_resolve() {
    let conn = crate::store::memory();
    let sid = "1ee78b00-59c7-4bf5-b462-ef39161f7d8d";
    let t = format!("projects/-w/{sid}.jsonl");
    let a = report(&t, &format!("ccdash-conflicts/1/{t}"), 30);
    let id = add(&conn, "flat", &a, 5).unwrap();
    let listed = open(&conn).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].session.as_deref(), Some(sid));
    // hiding keeps it out of the list
    let b = report("plans/p.md", "ccdash-conflicts/1/plans/p.md", 3);
    let hidden = add(&conn, "flat", &b, 5).unwrap();
    assert!(dismiss(&conn, hidden, 6).unwrap());
    assert!(!dismiss(&conn, hidden, 7).unwrap());
    assert_eq!(open(&conn).unwrap().len(), 1);

    // the machine reports what it holds: details land, an unknown copy
    // gets a record, the hidden one stays hidden
    let mut with = a.clone();
    with.details = Some(ConflictDetails {
        shared: 10,
        copy_lines: 2,
        ..ConflictDetails::default()
    });
    let c = report("tasks/t.json", "ccdash-conflicts/2/tasks/t.json", 1);
    let state = ConflictState {
        copies: vec![with, b.clone(), c],
    };
    follow(&conn, "flat", &state, 8).unwrap();
    let listed = open(&conn).unwrap();
    assert_eq!(listed.len(), 2, "{listed:?}");
    let first = listed.iter().find(|x| x.id == id).unwrap();
    assert_eq!(first.details.as_ref().map(|d| d.shared), Some(10));

    // using the copy: pending until the machine answers, then the copy is
    // the hub's former version and the conflict stays open
    assert!(request(&conn, id, Keep::Copy, 8).unwrap().is_ok());
    assert!(
        request(&conn, id, Keep::Hub, 8).unwrap().is_err(),
        "one at a time"
    );
    assert_eq!(open(&conn).unwrap()[1].pending, Some(Keep::Copy));
    resolved(&conn, "flat", id, None, Some("ccdash-conflicts/3-hub/x"), 9).unwrap();
    let first = open(&conn)
        .unwrap()
        .into_iter()
        .find(|x| x.id == id)
        .unwrap();
    assert!(first.former_hub && first.pending.is_none());
    assert_eq!(first.copy, "ccdash-conflicts/3-hub/x");
    // keeping the hub's version resolves it; a failure says why and stays
    assert!(request(&conn, id, Keep::Hub, 8).unwrap().is_ok());
    resolved(&conn, "flat", id, Some("disk full"), None, 10).unwrap();
    let first = open(&conn)
        .unwrap()
        .into_iter()
        .find(|x| x.id == id)
        .unwrap();
    assert_eq!(first.error.as_deref(), Some("disk full"));
    assert!(request(&conn, id, Keep::Hub, 8).unwrap().is_ok());
    resolved(&conn, "flat", id, None, None, 11).unwrap();
    assert_eq!(open(&conn).unwrap().len(), 1);
    // a copy deleted by hand resolves its conflict at the next report
    follow(&conn, "flat", &ConflictState { copies: vec![] }, 12).unwrap();
    assert!(open(&conn).unwrap().is_empty());
}
