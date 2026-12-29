use serde_json::json;

use super::*;
use crate::{
    actors::Actor,
    hub::{removals, workspaces::Standing},
    store,
};

fn status(name: &str, since: i64) -> HostStatus {
    serde_json::from_value(json!({ "name": name, "connected": false, "since": since })).unwrap()
}

fn names(conn: &Connection) -> Vec<String> {
    all(conn).unwrap().into_iter().map(|m| m.name).collect()
}

#[test]
fn a_machine_is_one_from_its_first_report_until_it_is_forgotten() {
    let conn = store::memory();
    // something names it before it reports
    let id = reserve(&conn, "desk", 10).unwrap();
    assert_eq!(reserve(&conn, "desk", 11).unwrap(), id);
    assert!(names(&conn).is_empty());
    save(&conn, "laptop", &status("laptop", 1), 20).unwrap();
    save(&conn, "desk", &status("desk", 1), 20).unwrap();
    save(&conn, "desk", &status("desk", 2), 21).unwrap();
    assert_eq!(names(&conn), ["desk", "laptop"]);
    assert_eq!(all(&conn).unwrap()[0].since, 2);
    assert_eq!(id_of(&conn, "desk").unwrap(), Some(id));

    forget(&conn, "desk", 30).unwrap();
    forget(&conn, "nowhere", 30).unwrap();
    assert_eq!(names(&conn), ["laptop"]);
    // it comes back as the same one
    save(&conn, "desk", &status("desk", 3), 40).unwrap();
    assert_eq!(names(&conn), ["desk", "laptop"]);
    assert_eq!(id_of(&conn, "desk").unwrap(), Some(id));
}

#[test]
fn a_status_that_does_not_read_leaves_the_others() {
    let conn = store::memory();
    for name in ["desk", "laptop"] {
        save(&conn, name, &status(name, 1), 10).unwrap();
    }
    conn.execute("UPDATE machines SET status = '{}' WHERE name = 'desk'", [])
        .unwrap();
    assert_eq!(names(&conn), ["laptop"]);
}

#[test]
fn what_was_on_a_forgotten_machine_was_there() {
    let conn = store::memory();
    let used = |path: &str| Standing::Used {
        path: path.into(),
        real: None,
        seen_at: Some(1),
    };
    for id in ["acme", "beta"] {
        workspaces::add(
            &conn,
            (id, id),
            "~/x",
            workspaces::Origin::Existing,
            &Actor::Panel(None),
            1,
        )
        .unwrap();
    }
    workspaces::stand(&conn, "acme", "desk", Some(&used("/acme")), 5).unwrap();
    workspaces::stand(&conn, "acme", "laptop", Some(&used("/acme")), 5).unwrap();
    workspaces::stand(&conn, "beta", "desk", Some(&Standing::LeftOut), 5).unwrap();
    forget(&conn, "desk", 30).unwrap();
    let on: Vec<_> = workspaces::bound(&conn)
        .unwrap()
        .into_iter()
        .map(|b| (b.workspace, b.host))
        .collect();
    assert_eq!(on, [("acme".to_owned(), "laptop".to_owned())]);
    let kept = workspaces::kept(&conn).unwrap();
    let acme = kept.iter().find(|k| k.id == "acme").unwrap();
    let left = acme
        .dirs
        .iter()
        .find(|d| d.host.as_deref() == Some("desk"))
        .unwrap();
    assert_eq!((left.path.as_str(), left.until), ("/acme", Some(30)));
}

#[test]
fn what_waits_for_a_machine_is_told_by_its_name() {
    let conn = store::memory();
    workspaces::reserve(&conn, "acme", 1).unwrap();
    crate::hub::projects::reserve(&conn, "acme", "shop", 1).unwrap();
    for host in ["laptop", "desk"] {
        removals::add(&conn, "acme", "shop", host, true, 5).unwrap();
    }
    let waits = removals::of_project(&conn, "acme", "shop").unwrap();
    assert_eq!(
        waits,
        [("desk".to_owned(), None), ("laptop".to_owned(), None)]
    );
    assert_eq!(removals::of_host(&conn, "desk").unwrap().len(), 1);
    assert!(removals::of_host(&conn, "nowhere").unwrap().is_empty());
}
