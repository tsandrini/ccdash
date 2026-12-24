//! Where a session belongs: placed once, and moved by the owner alone.
//! Nothing it does, and nothing the hub goes through, takes it out of its
//! project: a private one would be on every screen.

use std::{path::Path, time::Duration};

use serde_json::json;
use tokio::sync::mpsc;

use super::{
    tests::{envelope, hub_on_navi, listed, navi_at, next},
    *,
};
use crate::{
    protocol::{Call, Reply, ToCollector, Who},
    state::AgentEntry,
    wire::Source,
};

const ONE: &str = "aaaa8888-0000-4000-8000-000000000000";
const TWO: &str = "bbbb8888-0000-4000-8000-000000000000";

/// A hook of `session` in `cwd`, run by the process `pid`, whose
/// environment asks for `project`.
struct Hook<'a> {
    session: &'a str,
    event: &'a str,
    source: &'a str,
    cwd: &'a str,
    pid: u32,
    project: Option<&'a str>,
}

const START: Hook = Hook {
    session: ONE,
    event: "SessionStart",
    source: "startup",
    cwd: "/w",
    pid: 11,
    project: None,
};

async fn hook(hub: &Hub, h: Hook<'_>) {
    let mut env = envelope(
        Source::Hook,
        None,
        json!({"session_id": h.session, "cwd": h.cwd, "hook_event_name": h.event,
            "source": h.source, "prompt": "go on", "reason": h.source,
            "tool_name": "Bash", "tool_input": {"command": "claude --bg 'look'"}}),
    );
    env.pid = Some(h.pid);
    env.project = h.project.map(str::to_owned);
    hub.send(Cmd::Input("navi".into(), Input::Envelope(env)))
        .await
        .unwrap();
}

/// The poll's word on a job at the workspace's root, asleep without `pid`.
async fn polled(hub: &Hub, id: &str, pid: Option<u32>) {
    let entry = AgentEntry {
        session_id: id.into(),
        id: Some(id[..8].into()),
        cwd: Some("/w".into()),
        kind: Some("background".into()),
        state: Some(if pid.is_some() { "working" } else { "done" }.into()),
        pid,
        ..AgentEntry::default()
    };
    hub.send(Cmd::Input(
        "navi".into(),
        Input::Agents(vec![entry], now_ms(), Vec::new()),
    ))
    .await
    .unwrap();
}

/// The workspace, the project and whether it is an explicit one.
async fn place(hub: &Hub, id: &str) -> (Option<String>, Option<String>, bool) {
    let s = hub.resolve(id).await.unwrap().unwrap();
    (s.workspace, s.project, s.project_pinned)
}

fn at(project: Option<&str>, pinned: bool) -> (Option<String>, Option<String>, bool) {
    (Some("w".into()), project.map(str::to_owned), pinned)
}

/// The hub again on the same store, once what the old one wrote is there.
async fn restarted(
    old: (Hub, mpsc::Receiver<ToCollector>),
    dir: &Path,
) -> (Hub, mpsc::Receiver<ToCollector>) {
    old.0.snapshot().await.unwrap();
    drop(old);
    tokio::time::sleep(Duration::from_millis(150)).await;
    navi_at(dir).await
}

async fn claim(
    hub: &Hub,
    rx: &mut mpsc::Receiver<ToCollector>,
    id: u64,
    project: Option<&str>,
) -> Result<Reply, String> {
    hub.send(Cmd::Call {
        host: "navi".into(),
        id,
        call: Call::Claim {
            who: Who {
                session: Some(ONE.into()),
                pid: None,
                cwd: None,
            },
            what: "the work".into(),
            paths: Vec::new(),
            until: None,
            issue: None,
            project: project.map(str::to_owned),
        },
    })
    .await
    .unwrap();
    match next(
        rx,
        |m| matches!(m, ToCollector::Result { id: got, .. } if *got == id),
    )
    .await
    {
        ToCollector::Result { result, .. } => result,
        _ => unreachable!(),
    }
}

#[tokio::test]
async fn a_sleeping_session_keeps_its_project_over_hub_restarts() {
    let (hub, rx, dir) = hub_on_navi("place-restart").await;
    let start = Hook {
        project: Some("p"),
        ..START
    };
    hook(&hub, start).await;
    polled(&hub, ONE, Some(11)).await;
    polled(&hub, ONE, None).await;
    assert_eq!(place(&hub, ONE).await, at(Some("p"), true));

    // NOTE: the first restart is not enough: it used to write the row without
    // the project it had just read, and the second one read that
    let mut now = (hub, rx);
    for restart in 1..=3 {
        now = restarted(now, &dir).await;
        polled(&now.0, ONE, None).await;
        assert_eq!(
            place(&now.0, ONE).await,
            at(Some("p"), true),
            "restart {restart}"
        );
    }

    // the owner's word to let the directory decide is kept as well
    now.0.set_project(ONE, None).await.unwrap().unwrap();
    for _ in 1..=2 {
        now = restarted(now, &dir).await;
        polled(&now.0, ONE, None).await;
        assert_eq!(place(&now.0, ONE).await, at(None, false));
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_directory_places_a_session_once() {
    let (hub, rx, dir) = hub_on_navi("place-cwd").await;
    let within = |cwd| Hook {
        event: "UserPromptSubmit",
        cwd,
        ..START
    };
    hook(
        &hub,
        Hook {
            cwd: "/w/p",
            ..START
        },
    )
    .await;
    assert_eq!(place(&hub, ONE).await, at(Some("p"), false));
    // another project, the root, and outside of every workspace
    for cwd in ["/w/q", "/w", "/tmp/x"] {
        hook(&hub, within(cwd)).await;
        assert_eq!(place(&hub, ONE).await, at(Some("p"), false), "in {cwd}");
    }
    let mut now = (hub, rx);
    for _ in 1..=2 {
        now = restarted(now, &dir).await;
        hook(&now.0, within("/tmp/x")).await;
        assert_eq!(place(&now.0, ONE).await, at(Some("p"), false));
    }
    // one from outside is placed when it comes in
    let outside = Hook {
        session: TWO,
        cwd: "/tmp",
        pid: 22,
        ..START
    };
    hook(&now.0, outside).await;
    assert_eq!(place(&now.0, TWO).await, (None, None, false));
    hook(
        &now.0,
        Hook {
            session: TWO,
            pid: 22,
            ..within("/w/p")
        },
    )
    .await;
    assert_eq!(place(&now.0, TWO).await, at(Some("p"), false));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_session_does_not_move_itself() {
    let (hub, mut rx, dir) = hub_on_navi("place-claim").await;
    listed(&dir, &["q"]);
    let start = |source, project| Hook {
        source,
        project: Some(project),
        ..START
    };
    hook(&hub, start("startup", "p")).await;
    let refused = claim(&hub, &mut rx, 1, Some("q")).await.unwrap_err();
    assert!(
        refused.contains("only the user moves a session"),
        "{refused}"
    );
    assert!(claim(&hub, &mut rx, 2, Some("p")).await.is_ok(), "its own");
    assert!(claim(&hub, &mut rx, 3, None).await.is_ok());
    // `/resume` of it in a process that was started for another project
    hook(&hub, start("resume", "q")).await;
    assert_eq!(place(&hub, ONE).await, at(Some("p"), true));
    // the owner does
    hub.set_project(ONE, Some("q".into()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(place(&hub, ONE).await, at(Some("q"), true));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn what_comes_out_of_a_session_is_in_its_project() {
    let (hub, mut rx, dir) = hub_on_navi("place-heirs").await;
    hook(
        &hub,
        Hook {
            project: Some("p"),
            ..START
        },
    )
    .await;
    // `/clear`: the same process under a new id
    let clear = |session, event| Hook {
        session,
        event,
        source: "clear",
        ..START
    };
    hook(&hub, clear(ONE, "SessionEnd")).await;
    hook(&hub, clear(TWO, "SessionStart")).await;
    assert_eq!(place(&hub, TWO).await, at(Some("p"), true));

    // another process is no part of it, started in the same minute or not
    let other = "cccc8888-0000-4000-8000-000000000000";
    hook(
        &hub,
        Hook {
            session: other,
            pid: 33,
            ..START
        },
    )
    .await;
    assert_eq!(place(&hub, other).await, at(None, false));

    // an agent it starts
    let agent = "dddd8888-0000-4000-8000-000000000000";
    hook(
        &hub,
        Hook {
            session: TWO,
            event: "PreToolUse",
            ..START
        },
    )
    .await;
    polled(&hub, agent, Some(44)).await;
    hook(
        &hub,
        Hook {
            session: agent,
            pid: 44,
            ..START
        },
    )
    .await;
    assert_eq!(place(&hub, agent).await, at(Some("p"), true));

    // a wake that comes back as a copy
    let copy = "eeee8888-0000-4000-8000-000000000000";
    let job = "ffff8888-0000-4000-8000-000000000000";
    hook(
        &hub,
        Hook {
            session: job,
            pid: 55,
            project: Some("p"),
            ..START
        },
    )
    .await;
    polled(&hub, job, Some(55)).await;
    polled(&hub, job, None).await;
    assert!(hub.reply(job, "again").await.unwrap().is_ok());
    let ToCollector::Launch { launch, .. } =
        next(&mut rx, |m| matches!(m, ToCollector::Launch { .. })).await
    else {
        unreachable!()
    };
    hub.send(Cmd::Launched {
        host: "navi".into(),
        launch,
        session: Some("eeee8888".into()),
        error: None,
    })
    .await
    .unwrap();
    polled(&hub, copy, Some(66)).await;
    let s = hub.resolve(copy).await.unwrap().unwrap();
    assert_eq!(s.continues.as_deref(), Some(job));
    assert_eq!(place(&hub, copy).await, at(Some("p"), true));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_session_whose_row_cannot_be_read_is_not_shown() {
    let (hub, rx, dir) = hub_on_navi("place-unread").await;
    let start = Hook {
        project: Some("p"),
        ..START
    };
    hook(&hub, start).await;
    polled(&hub, ONE, Some(11)).await;
    let (hub, _rx) = restarted((hub, rx), &dir).await;
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    conn.execute_batch("ALTER TABLE events RENAME TO away")
        .unwrap();
    polled(&hub, ONE, Some(11)).await;
    assert!(
        hub.snapshot().await.unwrap().sessions.is_empty(),
        "nobody knows where it belongs"
    );
    conn.execute_batch("ALTER TABLE away RENAME TO events")
        .unwrap();
    polled(&hub, ONE, Some(11)).await;
    assert_eq!(place(&hub, ONE).await, at(Some("p"), true));
    let _ = std::fs::remove_dir_all(dir);
}
