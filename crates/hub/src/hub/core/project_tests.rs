//! Projects as rows of the registry, seen from the hub's core: what a
//! session may file under, and what it asks the owner for.

use std::{path::Path, time::Duration};

use serde_json::json;
use tokio::sync::mpsc;

use super::{
    tests::{envelope, hub_on_navi, navi_at, next},
    *,
};
use crate::{
    ask::Answer,
    hub::projects::{self as registry, Standing},
    knowledge::NoteOp,
    messages,
    model::{AskKind, ProjectAsk},
    protocol::{Call, REQUEST_BUDGET_MS, Reply, ToCollector, Who},
    settings::{self, Scope},
    wire::Source,
};

const ONE: &str = "aaaa7777-0000-4000-8000-000000000000";
const TWO: &str = "bbbb7777-0000-4000-8000-000000000000";

/// A hub whose machine `navi` has the directories `p` (a project), `cv` and
/// `old` under the workspace `w`, with the sessions `ids` at its root.
async fn hub_with(
    name: &str,
    ids: &[&str],
) -> (Hub, mpsc::Receiver<ToCollector>, std::path::PathBuf) {
    let (hub, rx, dir) = hub_on_navi(name).await;
    hub.send(Cmd::Dirs {
        host: "navi".into(),
        dirs: Dirs::from([(
            "w".to_owned(),
            vec!["p".to_owned(), "cv".to_owned(), "old".to_owned()],
        )]),
    })
    .await
    .unwrap();
    for id in ids {
        hook(&hub, id, "SessionStart").await;
    }
    (hub, rx, dir)
}

async fn hook(hub: &Hub, session: &str, event: &str) {
    let env = envelope(
        Source::Hook,
        None,
        json!({"session_id": session, "cwd": "/w", "hook_event_name": event,
            "source": "startup", "prompt": "go on", "reason": "exit"}),
    );
    hub.send(Cmd::Input("navi".into(), Input::Envelope(env)))
        .await
        .unwrap();
}

fn who(session: &str) -> Who {
    Who {
        session: Some(session.to_owned()),
        pid: None,
        cwd: Some("/w".to_owned()),
    }
}

async fn call(hub: &Hub, id: u64, call: Call) {
    hub.send(Cmd::Call {
        host: "navi".into(),
        id,
        call,
    })
    .await
    .unwrap();
}

async fn result(rx: &mut mpsc::Receiver<ToCollector>, want: u64) -> Result<Reply, String> {
    match next(
        rx,
        |m| matches!(m, ToCollector::Result { id, .. } if *id == want),
    )
    .await
    {
        ToCollector::Result { result, .. } => result,
        _ => unreachable!(),
    }
}

/// What a session is told of the call it just made, when the hub holds it:
/// nothing yet.
async fn waits(hub: &Hub, rx: &mut mpsc::Receiver<ToCollector>, id: u64) {
    // NOTE: a round trip through the store and the core, so an answer would be there
    for _ in 0..5 {
        hub.snapshot().await.unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    while let Ok(msg) = rx.try_recv() {
        assert!(
            !matches!(&msg, ToCollector::Result { id: got, .. } if *got == id),
            "call {id} is answered before the owner did: {msg:?}"
        );
    }
}

fn remember(session: &str, slug: &str, project: Option<&str>) -> Call {
    Call::Note {
        who: who(session),
        op: NoteOp::Remember {
            title: format!("About {slug}"),
            body: "what there is to know".into(),
            slug: Some(slug.into()),
            project: project.map(str::to_owned),
            summary: None,
            supersedes: None,
            status: None,
        },
    }
}

fn request(session: &str, project: &str) -> Call {
    Call::ProjectRequest {
        who: who(session),
        project: project.into(),
        why: Some("its notes belong under it".into()),
    }
}

fn standing(dir: &Path, name: &str) -> Standing {
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    registry::standing(&conn, "w", name).unwrap()
}

async fn claude_adds(hub: &Hub, dir: &Path, on: bool) {
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    settings::set(
        &conn,
        "projects.claude_adds",
        &Scope::workspace("w"),
        json!(on),
        None,
        1,
    )
    .unwrap()
    .unwrap();
    hub.settings_changed().await.unwrap();
    hub.snapshot().await.unwrap();
}

/// The request's prompt on `session`, if it shows one.
async fn prompt(hub: &Hub, session: &str) -> Option<(String, ProjectAsk)> {
    let s = hub.resolve(session).await.unwrap()?;
    s.asks.iter().find_map(|a| match &a.kind {
        AskKind::Project { request, .. } => Some((a.id.clone(), *request)),
        _ => None,
    })
}

#[tokio::test]
async fn a_directory_is_a_project_only_as_a_row() {
    let (hub, mut rx, dir) = hub_with("registry-rows", &[ONE]).await;

    // a note, a claim and a session's place: under a project, never under a mere directory
    call(&hub, 1, remember(ONE, "in-p", Some("p"))).await;
    assert!(matches!(result(&mut rx, 1).await, Ok(Reply::Written(_))));
    call(&hub, 2, remember(ONE, "in-cv", Some("cv"))).await;
    let refused = result(&mut rx, 2).await.unwrap_err();
    assert!(
        refused.contains("cv is not a project in ccdash") && refused.contains("project_request"),
        "{refused}"
    );
    call(&hub, 3, remember(ONE, "in-nope", Some("nope"))).await;
    let refused = result(&mut rx, 3).await.unwrap_err();
    assert!(refused.contains("not a project of w"), "{refused}");
    call(
        &hub,
        4,
        Call::Claim {
            who: who(ONE),
            what: "the cv".into(),
            paths: Vec::new(),
            until: None,
            project: Some("cv".into()),
            issue: None,
        },
    )
    .await;
    let refused = result(&mut rx, 4).await.unwrap_err();
    assert!(
        refused.contains("cv is not a project in ccdash"),
        "{refused}"
    );
    let refused = hub
        .set_project(ONE, Some("cv".into()))
        .await
        .unwrap()
        .unwrap_err();
    assert!(
        refused.contains("cv is not a project in ccdash"),
        "{refused}"
    );
    // the refused note was not kept
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    assert!(
        crate::knowledge::get(&conn, "w", "in-cv")
            .unwrap()
            .is_none()
    );
    // an empty project is the workspace's own
    call(&hub, 5, remember(ONE, "wide", Some(""))).await;
    assert!(matches!(result(&mut rx, 5).await, Ok(Reply::Written(_))));
    assert_eq!(
        crate::knowledge::get(&conn, "w", "wide")
            .unwrap()
            .unwrap()
            .project,
        None
    );

    // a write made while the hub was away has nobody to refuse: it is kept, the
    // directory no project by it
    hub.send(Cmd::Queued {
        host: "navi".into(),
        call: remember(ONE, "offline", Some("cv")),
        at: now_ms(),
    })
    .await
    .unwrap();
    for _ in 0..50 {
        if crate::knowledge::get(&conn, "w", "offline")
            .unwrap()
            .is_some()
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        crate::knowledge::get(&conn, "w", "offline")
            .unwrap()
            .expect("the queued note")
            .project
            .as_deref(),
        Some("cv")
    );
    assert_eq!(standing(&dir, "cv"), Standing::None);

    // the workspace lets Claude add projects: the write lists the directory
    claude_adds(&hub, &dir, true).await;
    call(&hub, 6, remember(ONE, "in-cv", Some("cv"))).await;
    assert!(matches!(result(&mut rx, 6).await, Ok(Reply::Written(_))));
    assert_eq!(standing(&dir, "cv"), Standing::Listed);
    let (by, origin): (String, String) = conn
        .query_row(
            "SELECT added_by, origin FROM projects WHERE workspace = 'w' AND name = 'cv'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((by, origin.as_str()), (format!("session:{ONE}"), "session"));
    // what is no directory stays none, whatever the setting
    call(&hub, 7, remember(ONE, "in-nope", Some("nope"))).await;
    assert!(result(&mut rx, 7).await.is_err());
    assert_eq!(standing(&dir, "nope"), Standing::None);
    assert!(hub.requests().await.unwrap().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_removed_project_comes_back_only_by_the_owner() {
    let (hub, mut rx, dir) = hub_with("registry-tombstone", &[ONE]).await;
    {
        let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
        registry::add(&conn, "w", "old", "test", registry::Origin::Created, 1).unwrap();
    }
    call(&hub, 1, remember(ONE, "kept", Some("old"))).await;
    assert!(matches!(result(&mut rx, 1).await, Ok(Reply::Written(_))));
    {
        let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
        conn.execute(
            "UPDATE notes SET status = 'archived' WHERE slug = 'kept'",
            [],
        )
        .unwrap();
        registry::remove(&conn, "w", "old", &["kept".to_owned()], 5).unwrap();
    }
    hub.projects_changed("w").await.unwrap();

    // no write brings it back, with the setting on neither
    claude_adds(&hub, &dir, true).await;
    call(&hub, 2, remember(ONE, "again", Some("old"))).await;
    let refused = result(&mut rx, 2).await.unwrap_err();
    assert!(
        refused.contains("old was removed from ccdash") && refused.contains("project_request"),
        "{refused}"
    );
    assert_eq!(standing(&dir, "old"), Standing::Removed);

    // the request waits for the owner, the setting on or not
    call(&hub, 3, request(ONE, "old")).await;
    waits(&hub, &mut rx, 3).await;
    let (ask, kind) = prompt(&hub, ONE).await.expect("the prompt on the session");
    assert_eq!(kind, ProjectAsk::Restore);
    let open = hub.requests().await.unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(
        (open[0].name.as_str(), open[0].removed_at, open[0].notes),
        ("old", Some(5), 1)
    );
    assert_eq!(open[0].ask, ask);

    let session = hub
        .answer_request(&ask, Answer::Allow, "panel:test".into())
        .await
        .unwrap()
        .unwrap();
    assert!(session.asks.is_empty(), "{:?}", session.asks);
    let said = match result(&mut rx, 3).await {
        Ok(Reply::Said(text)) => text,
        other => panic!("{other:?}"),
    };
    assert!(
        said.contains("restored the project old") && said.contains("1 of its notes"),
        "{said}"
    );
    assert_eq!(standing(&dir, "old"), Standing::Listed);
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    let status: String = conn
        .query_row("SELECT status FROM notes WHERE slug = 'kept'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(status, "active");
    assert!(hub.requests().await.unwrap().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn two_sessions_wait_on_one_request_and_its_prompt_outlives_the_turn() {
    let (hub, mut rx, dir) = hub_with("registry-request", &[ONE, TWO]).await;
    call(&hub, 1, request(ONE, "cv")).await;
    waits(&hub, &mut rx, 1).await;
    call(&hub, 2, request(TWO, "cv")).await;
    waits(&hub, &mut rx, 2).await;
    let open = hub.requests().await.unwrap();
    assert_eq!(open.len(), 1, "{open:?}");
    assert_eq!(open[0].session, ONE);
    assert_eq!(open[0].why.as_deref(), Some("its notes belong under it"));
    let (ask, kind) = prompt(&hub, ONE).await.expect("the prompt on the first");
    assert_eq!(kind, ProjectAsk::Add);
    assert_eq!(prompt(&hub, TWO).await, None, "one prompt, on the first");

    // what the machine reports of the session closes its own prompts, never the hub's
    for event in ["UserPromptSubmit", "Stop", "UserPromptSubmit"] {
        hook(&hub, ONE, event).await;
    }
    hub.snapshot().await.unwrap();
    assert_eq!(
        prompt(&hub, ONE).await,
        Some((ask.clone(), ProjectAsk::Add))
    );

    // the session's own machine does not answer it
    call(
        &hub,
        3,
        Call::Answer {
            session: ONE.into(),
            ask: ask.clone(),
            answer: Answer::Allow,
        },
    )
    .await;
    let refused = result(&mut rx, 3).await.unwrap_err();
    assert!(refused.contains("answered in the panel"), "{refused}");
    assert_eq!(standing(&dir, "cv"), Standing::None);
    // an answer of another prompt's kind does not fit
    let odd = hub
        .answer_request(
            &ask,
            Answer::Project {
                private: None,
                notes: None,
            },
            "panel:test".into(),
        )
        .await
        .unwrap();
    assert!(odd.is_ok(), "an answer with nothing set adds it: {odd:?}");
    for id in [1, 2] {
        match result(&mut rx, id).await {
            Ok(Reply::Said(text)) => assert!(text.contains("The owner added cv"), "{text}"),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(standing(&dir, "cv"), Standing::Listed);
    assert_eq!(prompt(&hub, ONE).await, None);
    assert!(hub.requests().await.unwrap().is_empty());
    // answered once: the prompt is gone for a second answer
    let again = hub
        .answer_request(&ask, Answer::Allow, "panel:test".into())
        .await
        .unwrap();
    assert!(again.is_err());

    // asked for what is a project by now: answered at once
    call(&hub, 4, request(TWO, "cv")).await;
    match result(&mut rx, 4).await {
        Ok(Reply::Said(text)) => assert!(text.contains("is a project in ccdash already"), "{text}"),
        other => panic!("{other:?}"),
    }
    // and for what is no directory: refused at once
    call(&hub, 5, request(TWO, "nope")).await;
    assert!(result(&mut rx, 5).await.is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_refusal_and_a_private_project_are_the_owner_s_to_say() {
    let (hub, mut rx, dir) = hub_with("registry-refuse", &[ONE]).await;
    call(&hub, 1, request(ONE, "cv")).await;
    waits(&hub, &mut rx, 1).await;
    let (ask, _) = prompt(&hub, ONE).await.unwrap();
    hub.answer_request(
        &ask,
        Answer::Deny {
            message: Some("not this one".into()),
        },
        "panel:test".into(),
    )
    .await
    .unwrap()
    .unwrap();
    let refused = result(&mut rx, 1).await.unwrap_err();
    assert!(
        refused.contains("The owner refused") && refused.contains("not this one"),
        "{refused}"
    );
    assert_eq!(standing(&dir, "cv"), Standing::None);
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    let (state, by): (String, String) = conn
        .query_row(
            "SELECT state, answered_by FROM project_requests WHERE name = 'cv'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((state.as_str(), by.as_str()), ("refused", "panel:test"));

    // asked again, added as private: its mark is set with its row
    call(&hub, 2, request(ONE, "cv")).await;
    waits(&hub, &mut rx, 2).await;
    let (ask, _) = prompt(&hub, ONE).await.unwrap();
    hub.answer_request(
        &ask,
        Answer::Project {
            private: Some(true),
            notes: None,
        },
        "panel:test".into(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(matches!(result(&mut rx, 2).await, Ok(Reply::Said(_))));
    assert_eq!(standing(&dir, "cv"), Standing::Listed);
    assert!(hub.private().holds("w", Some("cv")));

    // with the setting on a session's request adds the directory by itself
    claude_adds(&hub, &dir, true).await;
    call(&hub, 3, request(ONE, "old")).await;
    match result(&mut rx, 3).await {
        Ok(Reply::Said(text)) => assert!(text.contains("old is a project in ccdash now"), "{text}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(standing(&dir, "old"), Standing::Listed);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_request_passes_on_or_is_withdrawn_when_its_session_ends() {
    let (hub, mut rx, dir) = hub_with("registry-withdraw", &[ONE, TWO]).await;
    call(&hub, 1, request(ONE, "cv")).await;
    waits(&hub, &mut rx, 1).await;
    call(&hub, 2, request(TWO, "cv")).await;
    waits(&hub, &mut rx, 2).await;

    // the first ends: the second, which asked for the same, holds it now
    hook(&hub, ONE, "SessionEnd").await;
    hub.snapshot().await.unwrap();
    let open = hub.requests().await.unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].session, TWO);
    assert!(prompt(&hub, TWO).await.is_some());

    // the second ends too: nobody is left to hear the answer
    hook(&hub, TWO, "SessionEnd").await;
    let withdrawn = result(&mut rx, 2).await.unwrap_err();
    assert!(withdrawn.contains("withdrawn"), "{withdrawn}");
    assert!(hub.requests().await.unwrap().is_empty());
    hub.snapshot().await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    let state: String = conn
        .query_row("SELECT state FROM project_requests", [], |r| r.get(0))
        .unwrap();
    assert_eq!(state, "withdrawn");
    assert_eq!(standing(&dir, "cv"), Standing::None);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_call_gives_up_after_its_budget_and_the_answer_comes_as_a_message() {
    let (hub, mut rx, dir) = hub_with("registry-budget", &[ONE]).await;
    call(&hub, 1, request(ONE, "cv")).await;
    waits(&hub, &mut rx, 1).await;
    hub.send(Cmd::Tick(now_ms() + REQUEST_BUDGET_MS + 1_000))
        .await
        .unwrap();
    match result(&mut rx, 1).await {
        Ok(Reply::Said(text)) => assert!(text.contains("No answer yet"), "{text}"),
        other => panic!("{other:?}"),
    }
    // the request stays open on the session
    let (ask, _) = prompt(&hub, ONE).await.expect("still asked");
    assert_eq!(hub.requests().await.unwrap().len(), 1);

    // the owner makes it a project elsewhere: the request has its answer
    {
        let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
        registry::add(&conn, "w", "cv", "panel", registry::Origin::Existing, 9).unwrap();
    }
    hub.projects_changed("w").await.unwrap();
    for _ in 0..50 {
        if hub.requests().await.unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(hub.requests().await.unwrap().is_empty());
    assert_eq!(prompt(&hub, ONE).await, None, "{ask} is closed");
    tokio::time::sleep(Duration::from_millis(50)).await;
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    let told = messages::pending(&conn, ONE).unwrap();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].text.contains("About your project_request")
            && told[0].text.contains("cv is a project in ccdash now"),
        "{}",
        told[0].text
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_request_outlives_a_hub_restart() {
    let (hub, mut rx, dir) = hub_with("registry-restart", &[ONE]).await;
    call(&hub, 1, request(ONE, "cv")).await;
    waits(&hub, &mut rx, 1).await;
    let (ask, _) = prompt(&hub, ONE).await.unwrap();
    drop((hub, rx));
    tokio::time::sleep(Duration::from_millis(100)).await;

    // the hub starts again and the machine reports its session: the prompt is back on it
    let (hub, mut rx) = navi_at(&dir).await;
    hub.send(Cmd::Dirs {
        host: "navi".into(),
        dirs: Dirs::from([("w".to_owned(), vec!["p".to_owned(), "cv".to_owned()])]),
    })
    .await
    .unwrap();
    assert_eq!(hub.requests().await.unwrap().len(), 1);
    hook(&hub, ONE, "SessionStart").await;
    hub.snapshot().await.unwrap();
    assert_eq!(
        prompt(&hub, ONE).await,
        Some((ask.clone(), ProjectAsk::Add))
    );
    hub.answer_request(&ask, Answer::Allow, "panel:test".into())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(standing(&dir, "cv"), Standing::Listed);
    // the call the old hub held is gone with it: the session hears it with its next prompt
    while rx.try_recv().is_ok() {}
    tokio::time::sleep(Duration::from_millis(50)).await;
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    let told = messages::pending(&conn, ONE).unwrap();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].text.contains("The owner added cv"),
        "{}",
        told[0].text
    );
    let _ = std::fs::remove_dir_all(dir);
}
