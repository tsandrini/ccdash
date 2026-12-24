use serde_json::json;

use super::*;
use crate::{
    knowledge::{
        NoteOp, Priority, Written,
        lists::{Covers, PROGRESS, progress},
    },
    list::List,
    model::Claim,
    time_range::RangeParams,
};

// NOTE: the tests below see everything unless they say otherwise
fn apply(
    conn: &Connection,
    workspace: &str,
    project: Option<&str>,
    by: Option<&str>,
    op: &NoteOp,
    now: i64,
) -> Result<Written> {
    crate::knowledge::apply(conn, workspace, project, by, op, &Sight::everything(), now)
}

fn build(
    conn: &Connection,
    workspace: &str,
    sessions: &[Session],
    now: i64,
) -> Result<WorkspaceProjects> {
    super::build(conn, workspace, sessions, &Sight::everything(), now)
}

fn graph(conn: &Connection, workspace: &str, statuses: &[Status]) -> Result<Graph> {
    super::graph(conn, workspace, statuses, &Sight::everything())
}

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(crate::store::SCHEMA).unwrap();
    conn.execute_batch(super::super::SCHEMA).unwrap();
    conn.execute_batch(registry::SCHEMA).unwrap();
    registry::add(&conn, "ws", "repo", "panel", registry::Origin::Created, 0).unwrap();
    conn
}

fn session(id: &str, claim: Option<&str>) -> Session {
    let mut s = Session::stub("navi", id, "/ws/repo");
    s.workspace = Some("ws".into());
    s.project = Some("repo".into());
    s.title = Some(format!("session {id}"));
    s.activity = Activity::Working;
    s.claim = claim.map(|issue| Claim {
        what: "x".into(),
        paths: Vec::new(),
        issue: Some(issue.into()),
        since: 0,
        until: None,
    });
    s
}

fn add_issue(conn: &Connection, title: &str, by: &str, at: i64) -> String {
    apply(
        conn,
        "ws",
        Some("repo"),
        Some(by),
        &NoteOp::IssueAdd {
            title: title.into(),
            body: None,
            project: None,
            priority: Some(Priority::Normal),
        },
        at,
    )
    .unwrap()
    .slug
}

#[test]
fn progress_names_its_issue_and_the_session_that_logged_it() {
    let conn = db();
    let now = 100 * DAY_MS;
    let issue = add_issue(&conn, "Ship it", "s1", now - DAY_MS);
    let log = |by: &str, issue: Option<&str>, at: i64| {
        apply(
            &conn,
            "ws",
            Some("repo"),
            Some(by),
            &NoteOp::Progress {
                text: format!("by {by}"),
                issue: issue.map(str::to_owned),
                project: None,
            },
            at,
        )
        .unwrap();
    };
    log("s7", Some(&issue), now - 3000);
    log("s8", None, now - 2000);
    log("panel", None, now - 1000);
    apply(
        &conn,
        "ws",
        Some("repo"),
        Some("s7"),
        &NoteOp::IssueUpdate {
            slug: issue.clone(),
            status: Some("closed".into()),
            title: None,
            body: None,
            priority: None,
            comment: None,
            project: None,
        },
        now - 500,
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sessions (id, host, cwd, title, kind, started_at)
                VALUES ('s7', 'flat', '/ws/repo', 'Old one', 'interactive', 0)",
        [],
    )
    .unwrap();

    let covers = Covers {
        among: vec!["ws".into()],
        ..Covers::default()
    };
    let list = List::asked(&PROGRESS, &[]);
    let open = RangeParams::default().resolve(now).unwrap();
    let everything = Sight::everything();
    let page = progress(&conn, &covers, None, &open, &list, &[], &everything).unwrap();
    let logged = &page.items;
    // the board shows the last of them
    let view = build(&conn, "ws", &[], now).unwrap();
    let latest = view.projects.last().unwrap().latest.as_ref();
    assert_eq!(latest, Some(&logged[0]));
    let by: Vec<Option<(&str, Option<&str>, bool)>> = logged
        .iter()
        .map(|e| {
            e.by.as_ref()
                .map(|a| (a.label.as_str(), a.host.as_deref(), a.live))
        })
        .collect();
    assert_eq!(
        by,
        [
            None,
            Some(("s8", None, false)),
            Some(("Old one", Some("flat"), false))
        ],
        "the owner signs nothing; unknown sessions show their id"
    );
    let on = logged[2].on.as_ref().unwrap();
    assert_eq!(
        (on.title.as_deref(), on.status),
        (Some("Ship it"), Some(Status::Archived)),
        "a closed issue keeps its title"
    );
    assert!(logged[1].on.is_none());
}

#[test]
fn a_viewer_that_reads_no_sessions_is_told_which_wrote_and_no_more() {
    let conn = db();
    let now = 100 * DAY_MS;
    let issue = add_issue(&conn, "Ship it", "s1", now - DAY_MS);
    apply(
        &conn,
        "ws",
        Some("repo"),
        Some("session-seven"),
        &NoteOp::Progress {
            text: "half way".into(),
            issue: Some(issue.clone()),
            project: None,
        },
        now - 1000,
    )
    .unwrap();
    let mut at_work = session("session-seven", Some(&issue));
    at_work.title = Some("The checkout rewrite".into());

    let mut view = build(&conn, "ws", &[at_work], now).unwrap();
    let project = view.projects.last().unwrap();
    assert_eq!(
        project.issues[0].working.as_ref().unwrap().label,
        "The checkout rewrite"
    );
    let by = project.latest.as_ref().unwrap().by.as_ref().unwrap();
    assert_eq!(
        (by.label.as_str(), by.host.as_deref(), by.live),
        ("The checkout rewrite", Some("navi"), true)
    );

    view.leave_out_sessions();
    let project = view.projects.last().unwrap();
    // the board still says the issue is being worked on, not by whom
    assert!(project.issues[0].in_progress);
    assert_eq!(project.issues[0].working, None);
    let by = project.latest.as_ref().unwrap().by.as_ref().unwrap();
    assert_eq!(
        (
            by.session.as_str(),
            by.label.as_str(),
            by.host.as_deref(),
            by.live
        ),
        ("session-seven", "session-", None, false)
    );
    assert!(
        !serde_json::to_string(&view)
            .unwrap()
            .contains("checkout rewrite")
    );
}

#[test]
fn issues_derive_their_state_from_what_sessions_do() {
    let conn = db();
    let now = 100 * DAY_MS;
    let claimed = add_issue(&conn, "claimed", "s1", now - 10 * DAY_MS);
    let progressed = add_issue(&conn, "progressed", "s1", now - 10 * DAY_MS);
    let commented = add_issue(&conn, "commented", "s1", now - 10 * DAY_MS);
    let fresh = add_issue(&conn, "fresh", "s3", now - 1000);
    let stale = add_issue(&conn, "stale progress", "s1", now - 10 * DAY_MS);
    let panel = add_issue(&conn, "panel edit", "s1", now - 10 * DAY_MS);
    let done = add_issue(&conn, "done", "s1", now - 10 * DAY_MS);
    let old_done = add_issue(&conn, "old done", "s1", now - 20 * DAY_MS);
    let log = |issue: &str, by: &str, at: i64| {
        apply(
            &conn,
            "ws",
            Some("repo"),
            Some(by),
            &NoteOp::Progress {
                text: format!("worked on {issue}"),
                issue: Some(issue.into()),
                project: None,
            },
            at,
        )
        .unwrap();
    };
    log(&progressed, "s2", now - 2 * 3_600_000);
    log(&stale, "s2", now - 3 * DAY_MS);
    let comment = |issue: &str, by: Option<&str>, at: i64, status: Option<&str>| {
        apply(
            &conn,
            "ws",
            Some("repo"),
            by,
            &NoteOp::IssueUpdate {
                slug: issue.into(),
                status: status.map(str::to_owned),
                title: None,
                body: None,
                priority: None,
                comment: Some("a note".into()),
                project: None,
            },
            at,
        )
        .unwrap();
    };
    comment(&commented, Some("s9"), now - 3_600_000, None);
    comment(&panel, Some("panel"), now - 3_600_000, None);
    comment(&done, Some("s1"), now - DAY_MS, Some("closed"));
    comment(&old_done, Some("s1"), now - 8 * DAY_MS, Some("closed"));
    let ticked = crate::knowledge::Upsert {
        slug: "ticked".into(),
        kind: NoteKind::Issue,
        project: Some("repo".into()),
        title: "A box already ticked in the plan".into(),
        summary: None,
        status: Status::Archived,
        extra: json!({}),
        body: "done long ago".into(),
        links: Vec::new(),
        created_at: Some(now - DAY_MS),
        updated_at: Some(now - DAY_MS),
        verified: false,
    };
    crate::knowledge::upsert(&conn, "ws", &ticked, Some("import"), now - DAY_MS).unwrap();
    apply(
        &conn,
        "ws",
        None,
        Some("s1"),
        &NoteOp::DocWrite {
            slug: "plan".into(),
            title: None,
            body: "# Plan".into(),
            base_version: None,
        },
        now - 30 * DAY_MS,
    )
    .unwrap();
    conn.execute(
        "UPDATE notes SET recalled_at = ?1 WHERE slug = 'plan'",
        [now - DAY_MS],
    )
    .unwrap();

    let sessions = [session("s1", Some(&claimed)), session("s2", None)];
    let view = build(&conn, "ws", &sessions, now).unwrap();
    assert_eq!(view.total, 9, "6 open issues, 2 progress entries, 1 doc");
    assert_eq!(view.projects.len(), 2);
    assert_eq!(view.projects[0].project, None);
    assert!(view.projects[0].docs[0].hot);
    let repo = &view.projects[1];
    assert_eq!(repo.project.as_deref(), Some("repo"));
    let by_slug: HashMap<&str, &Issue> = repo
        .issues
        .iter()
        .map(|i| (i.card.slug.as_str(), i))
        .collect();
    assert_eq!(by_slug.len(), 6);
    let claimed = by_slug[claimed.as_str()];
    assert!(claimed.in_progress);
    assert_eq!(
        claimed.working,
        Some(Working {
            session: "s1".into(),
            host: "navi".into(),
            label: "session s1".into(),
            claimed: true
        })
    );
    let progressed = by_slug[progressed.as_str()];
    assert!(progressed.in_progress);
    assert_eq!(progressed.working.as_ref().unwrap().session, "s2");
    assert!(!progressed.working.as_ref().unwrap().claimed);
    assert_eq!(
        progressed.last_progress.as_ref().unwrap().issue.as_deref(),
        Some(progressed.card.slug.as_str())
    );
    let commented = by_slug[commented.as_str()];
    assert!(commented.in_progress);
    assert_eq!(commented.working, None, "s9 is not live");
    assert!(
        !by_slug[fresh.as_str()].in_progress,
        "filing is not working"
    );
    assert!(!by_slug[stale.as_str()].in_progress);
    assert!(by_slug[stale.as_str()].last_progress.is_some());
    assert!(
        !by_slug[panel.as_str()].in_progress,
        "the owner's edits do not count"
    );
    assert_eq!(repo.closed.len(), 1, "not the box imported as ticked");
    assert_eq!(repo.closed[0].card.slug, done);
    assert_eq!(repo.closed[0].closed_at, Some(now - DAY_MS));
    assert!(!repo.closed[0].in_progress);
    let entry = repo.latest.as_ref().unwrap();
    assert_eq!(
        entry.card.issue.as_deref(),
        Some(progressed.card.slug.as_str())
    );
    assert_eq!(entry.logged_at, now - 2 * 3_600_000);
    let on = entry.on.as_ref().unwrap();
    assert_eq!(
        (on.title.as_deref(), on.status),
        (Some("progressed"), Some(Status::Active))
    );
    assert_eq!(
        entry.by,
        Some(Author {
            session: "s2".into(),
            host: Some("navi".into()),
            label: "session s2".into(),
            live: true
        })
    );

    let graph = graph(&conn, "ws", &[Status::Active, Status::Stale]).unwrap();
    assert_eq!(graph.nodes.len(), 9);
    assert_eq!(graph.edges.len(), 2, "progress relates to its issue");
    assert!(graph.edges.iter().all(|e| e.kind == LinkKind::Relates));
    let all = graph_all(&conn);
    assert_eq!(all.nodes.len(), 12);
    assert_eq!(all.nodes[0].slug, "plan", "oldest first");
    assert!(all.nodes.iter().any(|n| n.slug == old_done));
}

fn graph_all(conn: &Connection) -> Graph {
    graph(
        conn,
        "ws",
        &[
            Status::Active,
            Status::Stale,
            Status::Superseded,
            Status::Archived,
        ],
    )
    .unwrap()
}

#[test]
fn graph_drops_dangling_links() {
    let conn = db();
    apply(
        &conn,
        "ws",
        None,
        None,
        &NoteOp::Remember {
            title: "a".into(),
            body: "see [[b]] and [[nothing]]".into(),
            slug: Some("a".into()),
            project: None,
            summary: None,
            supersedes: None,
            status: None,
        },
        1,
    )
    .unwrap();
    apply(
        &conn,
        "ws",
        None,
        None,
        &NoteOp::Remember {
            title: "b".into(),
            body: "back to [[a]]".into(),
            slug: Some("b".into()),
            project: None,
            summary: None,
            supersedes: None,
            status: None,
        },
        2,
    )
    .unwrap();
    let g = graph_all(&conn);
    assert_eq!(g.nodes.len(), 2);
    let (a, b) = (g.nodes[0].id, g.nodes[1].id);
    assert_eq!(
        g.edges,
        [
            GraphEdge {
                src: a,
                dst: b,
                kind: LinkKind::Mentions
            },
            GraphEdge {
                src: b,
                dst: a,
                kind: LinkKind::Mentions
            }
        ]
    );
    let _ = json!({});
}
