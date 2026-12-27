//! Projects as rows of the registry, seen from the hub's core: what a
//! session may file under, and what it asks the owner for.

use std::{path::Path, time::Duration};

use serde_json::json;
use tokio::sync::{broadcast, mpsc};

use super::{
    tests::{envelope, hub_on_navi, navi_at, next},
    *,
};
use crate::{
    ask::Answer,
    hub::projects::{self as registry, Standing},
    knowledge::NoteOp,
    messages,
    model::{Ask, AskKind, HostFeatures, ProjectAsk},
    projects::{ProjectFacts, ProjectOp, ProjectReply},
    protocol::{CREATE_ASKS, Call, REQUEST_BUDGET_MS, Reply, ToCollector, Who},
    settings::{self, Scope},
    wire::Source,
};

const ONE: &str = "aaaa7777-0000-4000-8000-000000000000";
const TWO: &str = "bbbb7777-0000-4000-8000-000000000000";
/// How long a test waits for what the store does off the core's task: far
/// past what a loaded machine takes, since nothing else orders it.
const PATIENCE: Duration = Duration::from_secs(30);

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

/// Makes the call `id`, a request for `project`, and waits until the hub
/// holds it for the owner: the request open, the caller waiting on it,
/// nothing answered yet.
async fn held(
    hub: &Hub,
    rx: &mut mpsc::Receiver<ToCollector>,
    id: u64,
    session: &str,
    project: &str,
) {
    let mut updates = hub.subscribe();
    call(hub, id, request(session, project)).await;
    // NOTE: sent once the caller waits on the request, a second caller of one too
    let waiting = async {
        loop {
            match updates.recv().await {
                Ok(Update::Notes { workspace }) if workspace == "w" => break,
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(e) => panic!("the hub's updates ended: {e}"),
            }
        }
    };
    if tokio::time::timeout(PATIENCE, waiting).await.is_err() {
        panic!("call {id} for {project} was never held");
    }
    let patience = tokio::time::Instant::now() + PATIENCE;
    while !hub
        .requests()
        .await
        .unwrap()
        .iter()
        .any(|r| r.name == project)
    {
        assert!(
            tokio::time::Instant::now() < patience,
            "no request for {project}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    while let Ok(msg) = rx.try_recv() {
        assert!(
            !matches!(&msg, ToCollector::Result { id: got, .. } if *got == id),
            "call {id} is answered before the owner did: {msg:?}"
        );
    }
}

/// Waits until `ready` has a value: for what the store writes after the
/// core has answered.
async fn until<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
    let patience = tokio::time::Instant::now() + PATIENCE;
    loop {
        if let Some(value) = ready() {
            return value;
        }
        assert!(tokio::time::Instant::now() < patience, "never: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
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

/// The owner's `answer` to the prompt `ask`, given while the test goes on
/// as the machine the hub then asks.
fn answering(
    hub: &Hub,
    ask: &str,
    answer: Answer,
) -> tokio::task::JoinHandle<Result<Session, String>> {
    let (hub, ask) = (hub.clone(), ask.to_owned());
    tokio::spawn(async move {
        hub.answer_request(&ask, answer, "panel:test".into())
            .await
            .unwrap()
    })
}

/// What the hub asks the machine next about a project's directory: the
/// ask's id, the project and what is to be done.
async fn asked(rx: &mut mpsc::Receiver<ToCollector>) -> (String, String, ProjectOp) {
    match next(rx, |m| matches!(m, ToCollector::ProjectAsk { .. })).await {
        ToCollector::ProjectAsk {
            id,
            workspace,
            name,
            op,
        } => {
            assert_eq!(workspace, "w");
            (id, name, op)
        }
        _ => unreachable!(),
    }
}

/// The machine's answer to the ask `id`.
async fn answers(hub: &Hub, id: String, reply: Result<ProjectReply, String>) {
    let (facts, done, error) = match reply {
        Ok(ProjectReply::Facts(facts)) => (Some(facts), None, None),
        Ok(ProjectReply::Done(done)) => (None, Some(done), None),
        Err(why) => (None, None, Some(why)),
    };
    hub.send(Cmd::ProjectAnswer {
        host: "navi".into(),
        id,
        facts,
        done,
        error,
    })
    .await
    .unwrap();
}

/// The machine says whether it has the directory it is asked about.
async fn looks(hub: &Hub, rx: &mut mpsc::Receiver<ToCollector>, name: &str, exists: bool) {
    let (id, about, op) = asked(rx).await;
    assert_eq!((about.as_str(), op), (name, ProjectOp::Inspect));
    let facts = ProjectFacts {
        exists,
        ..ProjectFacts::default()
    };
    answers(hub, id, Ok(ProjectReply::Facts(facts))).await;
}

/// How `name` got into the registry: its origin and who added it.
fn row(dir: &Path, name: &str) -> (String, String) {
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    conn.query_row(
        "SELECT origin, added_by FROM projects WHERE workspace = 'w' AND name = ?1",
        [name],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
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
    let queued = until("the queued note is kept", || {
        crate::knowledge::get(&conn, "w", "offline").unwrap()
    })
    .await;
    assert_eq!(queued.project.as_deref(), Some("cv"));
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
    held(&hub, &mut rx, 3, ONE, "old").await;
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
    held(&hub, &mut rx, 1, ONE, "cv").await;
    held(&hub, &mut rx, 2, TWO, "cv").await;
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
    // and for what nothing has yet: the owner is asked to make it
    held(&hub, &mut rx, 5, TWO, "nope").await;
    assert_eq!(
        prompt(&hub, TWO).await.map(|(_, kind)| kind),
        Some(ProjectAsk::Create)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_refusal_and_a_private_project_are_the_owner_s_to_say() {
    let (hub, mut rx, dir) = hub_with("registry-refuse", &[ONE]).await;
    held(&hub, &mut rx, 1, ONE, "cv").await;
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
    held(&hub, &mut rx, 2, ONE, "cv").await;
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
    held(&hub, &mut rx, 1, ONE, "cv").await;
    held(&hub, &mut rx, 2, TWO, "cv").await;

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
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    until("the request is withdrawn in the store", || {
        let state: String = conn
            .query_row("SELECT state FROM project_requests", [], |r| r.get(0))
            .unwrap();
        (state == "withdrawn").then_some(())
    })
    .await;
    assert_eq!(standing(&dir, "cv"), Standing::None);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_call_gives_up_after_its_budget_and_the_answer_comes_as_a_message() {
    let (hub, mut rx, dir) = hub_with("registry-budget", &[ONE]).await;
    held(&hub, &mut rx, 1, ONE, "cv").await;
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
    let patience = tokio::time::Instant::now() + PATIENCE;
    while !hub.requests().await.unwrap().is_empty() {
        assert!(
            tokio::time::Instant::now() < patience,
            "the request stays open"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(prompt(&hub, ONE).await, None, "{ask} is closed");
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    let told = until("the session is left a message", || {
        Some(messages::pending(&conn, ONE).unwrap()).filter(|told| !told.is_empty())
    })
    .await;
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
    held(&hub, &mut rx, 1, ONE, "cv").await;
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
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    let told = until("the session is left a message", || {
        Some(messages::pending(&conn, ONE).unwrap()).filter(|told| !told.is_empty())
    })
    .await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].text.contains("The owner added cv"),
        "{}",
        told[0].text
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_new_project_is_always_the_owner_s_to_make() {
    let (hub, mut rx, dir) = hub_with("registry-create", &[ONE]).await;
    // even where Claude adds a directory by itself
    claude_adds(&hub, &dir, true).await;
    call(&hub, 1, request(ONE, "../fresh")).await;
    let odd = result(&mut rx, 1).await.unwrap_err();
    assert!(odd.contains("is no project name"), "{odd}");

    held(&hub, &mut rx, 2, ONE, "fresh").await;
    let (ask, kind) = prompt(&hub, ONE).await.unwrap();
    assert_eq!(kind, ProjectAsk::Create);
    assert_eq!(standing(&dir, "fresh"), Standing::None);

    // the owner's yes: the session's machine makes the directory, then it is a project
    let said = answering(&hub, &ask, Answer::Allow);
    looks(&hub, &mut rx, "fresh", false).await;
    let (id, name, op) = asked(&mut rx).await;
    assert_eq!((name.as_str(), op), ("fresh", ProjectOp::Create));
    assert_eq!(standing(&dir, "fresh"), Standing::None);
    assert!(prompt(&hub, ONE).await.is_some());
    let made = "/w/fresh made, with an empty git repository";
    answers(&hub, id, Ok(ProjectReply::Done(made.into()))).await;
    let session = said.await.unwrap().unwrap();
    assert!(session.asks.is_empty(), "{:?}", session.asks);
    match result(&mut rx, 2).await {
        Ok(Reply::Said(text)) => assert!(
            text.contains("navi make the new project fresh") && text.contains(made),
            "{text}"
        ),
        other => panic!("{other:?}"),
    }
    assert_eq!(standing(&dir, "fresh"), Standing::Listed);
    assert_eq!(
        row(&dir, "fresh"),
        ("created".to_owned(), format!("session:{ONE}"))
    );
    assert!(hub.requests().await.unwrap().is_empty());
    assert!(!hub.private().holds("w", Some("fresh")));

    // a note under it is taken now
    call(&hub, 3, remember(ONE, "about-fresh", Some("fresh"))).await;
    assert!(result(&mut rx, 3).await.is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_machine_that_has_not_reported_its_directories_cannot_tell_a_new_name() {
    let (hub, _navi, dir) = hub_with("registry-create-unreported", &[]).await;
    let (tx, mut rx) = mpsc::channel(64);
    hub.send(Cmd::CollectorOpen {
        protocol: crate::protocol::VERSION,
        unknown_keys: Vec::new(),
        host: "late".into(),
        conn: 7,
        terminals: Vec::new(),
        features: HostFeatures::default(),
        place: Place::default(),
        addr: None,
        tx,
    })
    .await
    .unwrap();
    let start = envelope(
        Source::Hook,
        None,
        json!({"session_id": ONE, "cwd": "/w", "hook_event_name": "SessionStart",
            "source": "startup"}),
    );
    hub.send(Cmd::Input("late".into(), Input::Envelope(start)))
        .await
        .unwrap();
    let ask = |id| Cmd::Call {
        host: "late".into(),
        id,
        call: request(ONE, "fresh"),
    };
    hub.send(ask(1)).await.unwrap();
    let early = result(&mut rx, 1).await.unwrap_err();
    assert!(early.contains("late has not said yet"), "{early}");
    assert!(hub.requests().await.unwrap().is_empty());
    // what is a project is one, report or not
    hub.send(Cmd::Call {
        host: "late".into(),
        id: 2,
        call: request(ONE, "p"),
    })
    .await
    .unwrap();
    assert!(result(&mut rx, 2).await.is_ok());

    hub.send(Cmd::Dirs {
        host: "late".into(),
        dirs: Dirs::from([("w".to_owned(), vec!["p".to_owned()])]),
    })
    .await
    .unwrap();
    hub.send(ask(3)).await.unwrap();
    let patience = tokio::time::Instant::now() + PATIENCE;
    let open = loop {
        let open = hub.requests().await.unwrap();
        if !open.is_empty() {
            break open;
        }
        assert!(tokio::time::Instant::now() < patience, "no request");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    assert_eq!(
        (open[0].kind, open[0].host.as_str()),
        (ProjectAsk::Create, "late")
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_project_the_machine_does_not_make_stays_asked_for() {
    let (hub, mut rx, dir) = hub_with("registry-unmade", &[ONE]).await;
    held(&hub, &mut rx, 1, ONE, "fresh").await;
    let (ask, _) = prompt(&hub, ONE).await.unwrap();
    let private = Answer::Project {
        private: Some(true),
        notes: None,
    };
    let said = answering(&hub, &ask, private.clone());
    looks(&hub, &mut rx, "fresh", false).await;
    let (id, _, op) = asked(&mut rx).await;
    assert_eq!(op, ProjectOp::Create);
    // private before its directory exists
    assert!(hub.private().holds("w", Some("fresh")));
    answers(&hub, id, Err("git init failed in /w/fresh".into())).await;
    let why = said.await.unwrap().unwrap_err();
    assert!(why.contains("not made on navi: git init failed"), "{why}");
    // nothing is a project or private, and the request waits for another answer
    assert_eq!(standing(&dir, "fresh"), Standing::None);
    assert!(!hub.private().holds("w", Some("fresh")));
    assert_eq!(prompt(&hub, ONE).await.unwrap().0, ask);
    let pending: String = rusqlite::Connection::open(dir.join("t.db"))
        .unwrap()
        .query_row(
            "SELECT state FROM project_requests WHERE name = 'fresh'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(pending, "pending");

    // the directory is there by now (the session made it): added, and not made again
    let said = answering(&hub, &ask, private);
    looks(&hub, &mut rx, "fresh", true).await;
    said.await.unwrap().unwrap();
    // NOTE: the next thing the machine hears is the call's answer, no second ask
    let heard = next(&mut rx, |m| {
        matches!(
            m,
            ToCollector::ProjectAsk { .. } | ToCollector::Result { .. }
        )
    })
    .await;
    match heard {
        ToCollector::Result {
            id: 1,
            result: Ok(Reply::Said(text)),
        } => assert!(
            text.contains("whose directory is there by now") && text.contains("a private project"),
            "{text}"
        ),
        other => panic!("the machine is asked again, or the call failed: {other:?}"),
    }
    assert_eq!(standing(&dir, "fresh"), Standing::Listed);
    assert_eq!(row(&dir, "fresh").0, "session");
    assert!(hub.private().holds("w", Some("fresh")));

    // a refusal says that nothing is made
    held(&hub, &mut rx, 2, ONE, "other").await;
    let (ask, kind) = prompt(&hub, ONE).await.unwrap();
    assert_eq!(kind, ProjectAsk::Create);
    hub.answer_request(&ask, Answer::Deny { message: None }, "panel:test".into())
        .await
        .unwrap()
        .unwrap();
    let refused = result(&mut rx, 2).await.unwrap_err();
    assert!(
        refused.contains("the project other is not made"),
        "{refused}"
    );
    assert_eq!(standing(&dir, "other"), Standing::None);

    // a machine that is away makes nothing: the owner hears it, the request stays
    held(&hub, &mut rx, 3, ONE, "third").await;
    let (ask, _) = prompt(&hub, ONE).await.unwrap();
    hub.send(Cmd::CollectorClosed {
        host: "navi".into(),
        conn: 1,
    })
    .await
    .unwrap();
    let why = hub
        .answer_request(&ask, Answer::Allow, "panel:test".into())
        .await
        .unwrap()
        .unwrap_err();
    assert!(
        why.contains("not made on navi: navi is not connected"),
        "{why}"
    );
    assert_eq!(standing(&dir, "third"), Standing::None);
    assert!(
        hub.requests()
            .await
            .unwrap()
            .iter()
            .any(|r| r.name == "third" && r.kind == ProjectAsk::Create)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_project_asked_for_is_not_made_beside_another_machine_s_directory() {
    let (hub, mut rx, dir) = hub_with("registry-create-elsewhere", &[ONE]).await;
    let (tx, mut lap) = mpsc::channel(64);
    hub.send(Cmd::CollectorOpen {
        protocol: crate::protocol::VERSION,
        unknown_keys: Vec::new(),
        host: "lap".into(),
        conn: 8,
        terminals: Vec::new(),
        features: HostFeatures::default(),
        place: Place::default(),
        addr: None,
        tx,
    })
    .await
    .unwrap();
    held(&hub, &mut rx, 1, ONE, "fresh").await;
    let (ask, _) = prompt(&hub, ONE).await.unwrap();
    let said = answering(&hub, &ask, Answer::Allow);
    looks(&hub, &mut rx, "fresh", false).await;
    // no report of lap names it: it is asked, and has one
    let (id, about, op) = asked(&mut lap).await;
    assert_eq!((about.as_str(), op), ("fresh", ProjectOp::Inspect));
    hub.send(Cmd::ProjectAnswer {
        host: "lap".into(),
        id,
        facts: Some(ProjectFacts {
            exists: true,
            ..ProjectFacts::default()
        }),
        done: None,
        error: None,
    })
    .await
    .unwrap();
    let why = said.await.unwrap().unwrap_err();
    assert!(why.contains("lap has a directory fresh in w"), "{why}");
    assert_eq!(standing(&dir, "fresh"), Standing::None);
    assert_eq!(
        prompt(&hub, ONE).await.unwrap().0,
        ask,
        "it stays asked for"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_collector_from_before_is_sent_its_session_without_the_prompt_to_make() {
    let (hub, mut first, dir) = hub_with("registry-create-old", &[ONE]).await;
    held(&hub, &mut first, 1, ONE, "fresh").await;
    held(&hub, &mut first, 2, ONE, "cv").await;
    let kinds = |asks: &[Ask]| -> Vec<ProjectAsk> {
        asks.iter()
            .filter_map(|a| match &a.kind {
                AskKind::Project { request, .. } => Some(*request),
                _ => None,
            })
            .collect()
    };
    let both = hub.resolve(ONE).await.unwrap().unwrap();
    let mut shown = kinds(&both.asks);
    shown.sort_by_key(|k| k.name());
    assert_eq!(shown, [ProjectAsk::Add, ProjectAsk::Create]);

    // navi comes back as a collector one protocol behind: it has no name for "create"
    let (tx, mut rx) = mpsc::channel(64);
    hub.send(Cmd::CollectorOpen {
        protocol: CREATE_ASKS - 1,
        unknown_keys: Vec::new(),
        host: "navi".into(),
        conn: 2,
        terminals: Vec::new(),
        features: HostFeatures::default(),
        place: Place::default(),
        addr: None,
        tx,
    })
    .await
    .unwrap();
    match next(&mut rx, |m| matches!(m, ToCollector::Snapshot { .. })).await {
        ToCollector::Snapshot { sessions, .. } => {
            let one = sessions.iter().find(|s| s.id == ONE).unwrap();
            assert_eq!(kinds(&one.asks), [ProjectAsk::Add]);
        }
        _ => unreachable!(),
    }
    // and so is every later state of the session
    hook(&hub, ONE, "UserPromptSubmit").await;
    let sent = next(
        &mut rx,
        |m| matches!(m, ToCollector::Update { update } if matches!(&**update, Update::Session { .. })),
    )
    .await;
    match sent {
        ToCollector::Update { update } => match *update {
            Update::Session { session } => assert_eq!(kinds(&session.asks), [ProjectAsk::Add]),
            _ => unreachable!(),
        },
        _ => unreachable!(),
    }
    // the hub holds both still, for the panel
    let still = hub.resolve(ONE).await.unwrap().unwrap();
    assert_eq!(kinds(&still.asks).len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}
