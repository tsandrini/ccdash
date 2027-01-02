use std::time::Duration;

use serde_json::json;

use super::*;
use crate::{
    actors::Actor,
    drafts,
    hub::{projects as registry, removals},
    knowledge::{self, Query},
    machine::{MachineReport, Power, Wake},
    model::{Kind, LaunchState},
    projects::ProjectOp,
    protocol::{Call, Injection, Reply},
    state::AgentEntry,
    store,
    wire::{Envelope, Source},
    workspace::{Held, Kept, SeenUnit, UnitKind, UnitState, WorkspaceStatus, setup},
    worktrees::{UnitSync, WorktreeAsk, WorktreeView},
};

pub(super) fn envelope(source: Source, launch: Option<&str>, payload: Value) -> Envelope {
    Envelope {
        v: 1,
        source,
        ts: now_ms(),
        pid: Some(std::process::id()),
        remote_id: None,
        applied_title: None,
        launch: launch.map(str::to_owned),
        project: None,
        started_by: None,
        branch: Some("main".into()),
        private: false,
        payload,
    }
}

#[test]
fn cost_counters_fold_into_deltas_and_survive_restarts() {
    let dir = std::env::temp_dir().join(format!("ccdash-wscost-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let repos = Arc::new(Repos::open(&dir, setup::Travels::UNITS).unwrap());
    let mut ws = WorkspaceCore {
        repos,
        setup: WorkspaceSetup::default(),
        reports: HashMap::new(),
        waiting: Vec::new(),
        started: 0,
        traffic: HashMap::new(),
        cost_last: HashMap::new(),
        cost_acc: HashMap::new(),
        last_flush: 0,
        held_waits: HashMap::new(),
    };
    let at = |cpu: u64, passes: u64, since: i64| Cost {
        since,
        cpu_ms: cpu,
        git_cpu_ms: cpu * 2,
        passes,
        rss_kb: 1000 + cpu,
        watches: 7,
        ..Cost::default()
    };
    // the first report is the baseline only
    ws.take_cost("navi", &at(1000, 50, 1));
    assert!(ws.cost_acc.is_empty());
    ws.take_cost("navi", &at(1300, 53, 1));
    let acc = &ws.cost_acc["navi"];
    assert_eq!((acc.cpu_ms, acc.git_cpu_ms, acc.passes), (300, 600, 3));
    assert_eq!((acc.rss_kb, acc.watches), (2300, 7));
    // the collector restarted: its counters are the delta
    ws.take_cost("navi", &at(40, 2, 2));
    let acc = &ws.cost_acc["navi"];
    assert_eq!((acc.cpu_ms, acc.passes), (340, 5));
    // another host keeps its own
    ws.take_cost("flat", &at(10, 1, 9));
    ws.take_cost("flat", &at(15, 1, 9));
    assert_eq!(ws.cost_acc["flat"].cpu_ms, 5);
    assert_eq!(ws.cost_acc["navi"].cpu_ms, 340);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The next message of a kind the test waits for, skipping the rest.
pub(super) async fn next(
    rx: &mut mpsc::Receiver<ToCollector>,
    want: impl Fn(&ToCollector) -> bool,
) -> ToCollector {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("a message for the collector")
            .expect("link open");
        if want(&msg) {
            return msg;
        }
    }
}

/// Workspaces with the directory each has on the machines, none of them
/// archived.
pub(in crate::hub) fn recorded(all: &[(&str, &[(&str, &str)])]) -> Workspaces {
    let kept: Vec<Kept> = all
        .iter()
        .map(|(id, dirs)| {
            let held = dirs.iter().map(|(host, path)| Held::on(host, path));
            Kept::active(id, &format!("~/{id}"), held.collect())
        })
        .collect();
    let workspaces = Workspaces::default();
    workspaces.set(&kept);
    workspaces
}

/// The guard's answer for `session` on `host`.
pub(super) async fn guard(
    hub: &Hub,
    rx: &mut mpsc::Receiver<ToCollector>,
    host: &str,
    session: &str,
) -> Option<String> {
    let who = Who {
        session: Some(session.into()),
        pid: None,
        cwd: None,
    };
    hub.send(Cmd::Call {
        host: host.into(),
        id: 7,
        call: Call::Guard { who },
    })
    .await
    .unwrap();
    match next(rx, |m| matches!(m, ToCollector::Result { id: 7, .. })).await {
        ToCollector::Result {
            result: Ok(Reply::Guard(reason)),
            ..
        } => reason,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_machine_s_hello_places_its_workspaces() {
    let dir = std::env::temp_dir().join(format!("ccdash-place-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let spawn = || {
        let workspaces = recorded(&[
            (
                "w",
                &[("navi", "/home/n/code/w"), ("flat", "C:/Users/F/code/w")],
            ),
            ("w2", &[("navi", "/home/n/src/w2")]),
        ]);
        let hub = Hub::spawn(
            "hub".into(),
            "http://hub".into(),
            workspaces.clone(),
            Store::open(&dir.join("t.db"), Default::default()).unwrap(),
            None,
            0,
            None,
            BTreeMap::new(),
            false,
        );
        (hub, workspaces)
    };
    let open = |hub: &Hub, conn: u64, host: &str, home: &str, root: Option<&str>| {
        let (tx, rx) = mpsc::channel(256);
        let cmd = Cmd::CollectorOpen {
            protocol: VERSION,
            unknown_keys: Vec::new(),
            host: host.into(),
            conn,
            terminals: Vec::new(),
            features: HostFeatures::default(),
            place: Place {
                home: Some(home.into()),
                root: root.map(str::to_owned),
            },
            addr: None,
            tx,
        };
        let hub = hub.clone();
        async move {
            hub.send(cmd).await.unwrap();
            rx
        }
    };
    let (hub, workspaces) = spawn();
    assert_eq!(hub.snapshot().await.unwrap().workspaces, ["w", "w2"]);
    let mut navi = open(&hub, 1, "navi", "/home/n", Some("/home/n/src")).await;
    let welcome = next(&mut navi, |m| matches!(m, ToCollector::Welcome { .. })).await;
    let ToCollector::Welcome {
        workspaces: own, ..
    } = welcome
    else {
        unreachable!()
    };
    let dirs: Vec<&str> = own.iter().map(|w| w.dir.as_str()).collect();
    assert_eq!(dirs, ["/home/n/code/w", "/home/n/src/w2"]);

    // NOTE: its sessions are in the workspace its own directory names
    let sid = "5e3f1c2a-0000-4000-8000-00000000000a";
    hub.send(Cmd::Input(
        "navi".into(),
        Input::Envelope(envelope(
            Source::Hook,
            None,
            json!({"session_id": sid, "cwd": "/home/n/code/w/proj", "hook_event_name": "SessionStart", "source": "startup"}),
        )),
    ))
    .await
    .unwrap();
    let snap = hub.snapshot().await.unwrap();
    let session = snap.sessions.iter().find(|s| s.id == sid).unwrap();
    assert_eq!(session.workspace.as_deref(), Some("w"));
    assert_eq!(session.project.as_deref(), Some("proj"));
    assert_eq!(snap.hosts[0].place.root.as_deref(), Some("/home/n/src"));

    // NOTE: another machine, another layout: each is told its own directories
    let mut flat = open(&hub, 2, "flat", r"C:\Users\F", None).await;
    let welcome = next(&mut flat, |m| matches!(m, ToCollector::Welcome { .. })).await;
    let ToCollector::Welcome {
        workspaces: own, ..
    } = welcome
    else {
        unreachable!()
    };
    let dirs: Vec<&str> = own.iter().map(|w| w.dir.as_str()).collect();
    assert_eq!(dirs, ["C:/Users/F/code/w"]);
    assert_eq!(
        workspaces
            .on(("navi", "/home/n/code/w/proj"), 1, "flat")
            .as_deref(),
        Some("C:/Users/F/code/w/proj")
    );
    written(&hub).await;
    drop((hub, navi, flat));

    // NOTE: after a restart, a machine that is off still has its directories
    let (hub, workspaces) = spawn();
    hub.snapshot().await.unwrap();
    let at = |host: &str, cwd: &str| workspaces.locate(host, cwd).map(|(id, _)| id);
    assert_eq!(at("navi", "/home/n/code/w/proj").as_deref(), Some("w"));
    assert_eq!(at("flat", r"c:\users\f\code\w").as_deref(), Some("w"));
    drop(hub);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn one_session_runs_on_one_machine() {
    let dir = std::env::temp_dir().join(format!("ccdash-guard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    let hub = Hub::spawn(
        "hub".into(),
        "http://hub".into(),
        Workspaces::new(&["/w".into()], "/home"),
        store,
        None,
        0,
        None,
        BTreeMap::new(),
        false,
    );
    let mut rxs = HashMap::new();
    for (conn, host) in ["navi", "flat"].into_iter().enumerate() {
        let (tx, rx) = mpsc::channel(256);
        hub.send(Cmd::CollectorOpen {
            protocol: VERSION,
            unknown_keys: Vec::new(),
            host: host.into(),
            conn: conn as u64,
            terminals: Vec::new(),
            features: HostFeatures::default(),
            place: Place::default(),
            addr: None,
            tx,
        })
        .await
        .unwrap();
        rxs.insert(host, rx);
    }
    let sid = "5e3f1c2a-0000-4000-8000-000000000001";
    let hook = |event: &str, source: &str| {
        Input::Envelope(envelope(
            Source::Hook,
            None,
            json!({"session_id": sid, "cwd": "/w/p", "hook_event_name": event, "source": source}),
        ))
    };
    let send = |host: &str, input: Input| hub.send(Cmd::Input(host.into(), input));
    send("navi", hook("SessionStart", "startup")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    send("flat", hook("SessionStart", "resume")).await.unwrap();

    // navi opened it first: flat is refused, navi is not
    let reason = guard(&hub, rxs.get_mut("flat").unwrap(), "flat", sid).await;
    assert!(
        reason.as_deref().is_some_and(
            |r| r.contains("open on navi") && r.contains(&format!("http://hub/sessions/{sid}"))
        ),
        "{reason:?}"
    );
    assert_eq!(
        guard(&hub, rxs.get_mut("navi").unwrap(), "navi", sid).await,
        None
    );
    assert_eq!(
        hub.holder("flat", sid).await.unwrap().as_deref(),
        Some("navi")
    );
    assert_eq!(hub.holder("navi", sid).await.unwrap(), None);
    // one copy stands for the session: the holder's
    let snap = hub.snapshot().await.unwrap();
    let copies: Vec<&str> = snap
        .sessions
        .iter()
        .filter(|s| s.id == sid)
        .map(|s| s.host.as_str())
        .collect();
    assert_eq!(copies, ["navi"]);

    // navi closes it: flat goes on and stands for it
    send("navi", hook("SessionEnd", "")).await.unwrap();
    assert_eq!(
        guard(&hub, rxs.get_mut("flat").unwrap(), "flat", sid).await,
        None
    );
    assert_eq!(hub.resolve(sid).await.unwrap().unwrap().host, "flat");

    // flat closes, navi opens it again and goes offline with it open
    send("flat", hook("SessionEnd", "")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    send("navi", hook("SessionStart", "resume")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    hub.send(Cmd::CollectorClosed {
        host: "navi".into(),
        conn: 0,
    })
    .await
    .unwrap();
    send("flat", hook("SessionStart", "resume")).await.unwrap();
    let reason = guard(&hub, rxs.get_mut("flat").unwrap(), "flat", sid).await;
    assert!(
        reason
            .as_deref()
            .is_some_and(|r| r.contains("navi went offline") && r.contains("Forget")),
        "{reason:?}"
    );
    assert_eq!(
        hub.holder("flat", sid).await.unwrap().as_deref(),
        Some("navi")
    );
    // forgetting the offline copy lets flat go on
    let forgot = hub
        .session_cmd(|reply| Cmd::Forget {
            key: sid.into(),
            reply,
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(forgot.host, "navi");
    assert_eq!(hub.holder("flat", sid).await.unwrap(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Waits until everything the hub was sent so far is in its database,
/// however long that takes: never a fixed time, which a slow machine
/// passes. Before a test reads the database, and before a hub is dropped
/// for another one on the same store.
pub(super) async fn written(hub: &Hub) {
    let (tx, rx) = oneshot::channel();
    hub.send(Cmd::Written(tx)).await.unwrap();
    rx.await.unwrap();
}

/// Lists `names` as projects of workspace `w` in the store under `dir`.
pub(super) fn listed(dir: &std::path::Path, names: &[&str]) {
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    for name in names {
        registry::add(
            &conn,
            "w",
            name,
            &Actor::Panel(None),
            registry::Origin::Created,
            1,
        )
        .unwrap();
    }
}

/// A hub with host `navi` connected, knowing workspace `w`'s project `p`.
pub(super) async fn hub_on_navi(
    name: &str,
) -> (Hub, mpsc::Receiver<ToCollector>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("ccdash-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (hub, rx) = navi_at(&dir).await;
    (hub, rx, dir)
}

/// The same on the store under `dir`, which may hold one from before.
pub(super) async fn navi_at(dir: &std::path::Path) -> (Hub, mpsc::Receiver<ToCollector>) {
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    listed(dir, &["p"]);
    let hub = Hub::spawn(
        "hub".into(),
        "http://hub".into(),
        Workspaces::new(&["/w".into()], "/home"),
        store,
        None,
        0,
        None,
        BTreeMap::new(),
        false,
    );
    let (tx, rx) = mpsc::channel(64);
    hub.send(Cmd::CollectorOpen {
        protocol: VERSION,
        unknown_keys: Vec::new(),
        host: "navi".into(),
        conn: 1,
        terminals: Vec::new(),
        features: HostFeatures::default(),
        place: Place::default(),
        addr: None,
        tx,
    })
    .await
    .unwrap();
    hub.send(Cmd::Dirs {
        host: "navi".into(),
        dirs: Dirs::from([("w".to_owned(), vec!["p".to_owned()])]),
    })
    .await
    .unwrap();
    (hub, rx)
}

#[tokio::test]
async fn a_reply_to_a_sleeping_session_wakes_it_and_a_failure_lands_on_it() {
    let (hub, mut rx, dir) = hub_on_navi("wake").await;
    let id = "dddd0000-0000-4000-8000-000000000000";
    let poll = |state: &str, pid: Option<u32>| {
        Input::Agents(
            vec![AgentEntry {
                session_id: id.into(),
                id: Some("dddd0000".into()),
                cwd: Some("/w".into()),
                kind: Some("background".into()),
                name: Some("fix the parser".into()),
                state: Some(state.into()),
                pid,
                ..AgentEntry::default()
            }],
            now_ms(),
            Vec::new(),
        )
    };
    hub.send(Cmd::Input(
        "navi".into(),
        poll("working", Some(std::process::id())),
    ))
    .await
    .unwrap();
    hub.send(Cmd::Input("navi".into(), poll("done", None)))
        .await
        .unwrap();
    let asleep = hub.resolve(id).await.unwrap().unwrap();
    assert!(asleep.asleep && asleep.activity != Activity::Gone);

    // the wrap-up needs a live session
    let resolved = hub
        .session_cmd(|reply| Cmd::MarkResolved {
            key: id.into(),
            reply,
        })
        .await
        .unwrap();
    assert!(resolved.unwrap_err().contains("asleep"));

    let waking = hub.reply(id, "carry on").await.unwrap().unwrap();
    assert_eq!(waking.activity, Activity::Working);
    let sent = next(&mut rx, |m| matches!(m, ToCollector::Launch { .. })).await;
    let ToCollector::Launch {
        launch,
        cwd,
        prompt,
        model,
        permission_mode,
        effort,
        resume,
        ..
    } = sent
    else {
        unreachable!()
    };
    assert_eq!((cwd.as_str(), prompt.as_str()), ("/w", "carry on"));
    assert_eq!(
        (model, permission_mode, effort),
        (None, None, None),
        "its saved options"
    );
    assert_eq!(resume.as_deref(), Some(id));

    // one wake at a time
    let twice = hub.reply(id, "and this").await.unwrap().unwrap_err();
    assert!(twice.contains("waking up"), "{twice}");
    assert_eq!(
        hub.resolve(id).await.unwrap().unwrap().outbox.len(),
        1,
        "the refused text is not shown as sent"
    );

    hub.send(Cmd::Launched {
        host: "navi".into(),
        launch,
        session: None,
        error: Some("no conversation found".into()),
    })
    .await
    .unwrap();
    let failed = hub.resolve(id).await.unwrap().unwrap();
    assert_eq!(failed.activity, Activity::YourTurn);
    assert!(
        failed
            .waiting_for
            .as_deref()
            .is_some_and(|w| w.contains("no conversation found")),
        "{failed:?}"
    );

    // a job that lost its settings file comes back as a copy
    assert!(hub.reply(id, "again").await.unwrap().is_ok());
    let ToCollector::Launch { launch, .. } =
        next(&mut rx, |m| matches!(m, ToCollector::Launch { .. })).await
    else {
        unreachable!()
    };
    hub.send(Cmd::Launched {
        host: "navi".into(),
        launch,
        session: Some("abcd0000".into()),
        error: None,
    })
    .await
    .unwrap();
    let copy = AgentEntry {
        session_id: "abcd0000-0000-4000-8000-000000000000".into(),
        id: Some("abcd0000".into()),
        cwd: Some("/w".into()),
        kind: Some("background".into()),
        state: Some("working".into()),
        pid: Some(std::process::id()),
        ..AgentEntry::default()
    };
    hub.send(Cmd::Input(
        "navi".into(),
        Input::Agents(vec![copy], now_ms(), Vec::new()),
    ))
    .await
    .unwrap();
    assert_eq!(
        hub.resolve(id).await.unwrap().unwrap().activity,
        Activity::Gone,
        "the copy goes on, the old row does not hang as working"
    );
    let copy = hub.resolve("abcd0000").await.unwrap().unwrap();
    assert!(copy.launched);
    assert_eq!(
        copy.continues.as_deref(),
        Some(id),
        "linked to the session it continues"
    );
    assert_eq!(
        (copy.title.as_deref(), copy.renaming),
        (Some("fix the parser"), true),
        "it takes the conversation's title over"
    );
    assert!(matches!(
        next(&mut rx, |m| matches!(m, ToCollector::Title { .. })).await,
        ToCollector::Title { ref session, ref title } if session == &copy.id && title == "fix the parser"
    ));
    assert_eq!(
        hub.resolve(id).await.unwrap().unwrap().continued_as,
        Some(copy.id)
    );

    // with no link there is nobody to wake it
    let (tx, mut rx) = mpsc::channel(64);
    hub.send(Cmd::CollectorOpen {
        protocol: VERSION,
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
    let sleeper = "bbbb0000-0000-4000-8000-000000000000";
    hub.send(Cmd::Input(
        "navi".into(),
        Input::Agents(
            vec![AgentEntry {
                session_id: sleeper.into(),
                id: Some("bbbb0000".into()),
                cwd: Some("/w".into()),
                kind: Some("background".into()),
                state: Some("blocked".into()),
                ..AgentEntry::default()
            }],
            now_ms(),
            Vec::new(),
        ),
    ))
    .await
    .unwrap();
    assert!(hub.resolve(sleeper).await.unwrap().unwrap().asleep);
    rx.close();
    hub.send(Cmd::CollectorClosed {
        host: "navi".into(),
        conn: 2,
    })
    .await
    .unwrap();
    let offline = hub.reply(sleeper, "hello").await.unwrap().unwrap_err();
    assert!(offline.contains("not connected"), "{offline}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_private_project_is_out_of_other_sessions_and_machines_reach() {
    use crate::settings::{self, Scope};
    const INSIDE: &str = "aaaa3333-0000-4000-8000-000000000000";
    const BESIDE: &str = "bbbb3333-0000-4000-8000-000000000000";
    let (hub, mut rx, dir) = hub_on_navi("private-project").await;
    listed(&dir, &["q"]);
    hub.send(Cmd::Dirs {
        host: "navi".into(),
        dirs: Dirs::from([("w".to_owned(), vec!["p".to_owned(), "q".to_owned()])]),
    })
    .await
    .unwrap();
    for (id, project) in [(INSIDE, "p"), (BESIDE, "q")] {
        let mut env = envelope(
            Source::Hook,
            None,
            json!({"session_id": id, "cwd": "/w", "hook_event_name": "SessionStart",
                "source": "startup"}),
        );
        env.project = Some(project.to_owned());
        hub.send(Cmd::Input("navi".into(), Input::Envelope(env)))
            .await
            .unwrap();
    }
    let who = |id: &str| Who {
        session: Some(id.to_owned()),
        pid: None,
        cwd: Some("/w".to_owned()),
    };
    let call = |id: u64, call: Call| Cmd::Call {
        host: "navi".into(),
        id,
        call,
    };
    hub.send(call(
        1,
        Call::Note {
            who: who(INSIDE),
            op: knowledge::NoteOp::Remember {
                title: "Salary talks".into(),
                body: "the offer".into(),
                slug: Some("salary".into()),
                project: None,
                summary: None,
                supersedes: None,
                status: None,
            },
        },
    ))
    .await
    .unwrap();
    next(&mut rx, |m| matches!(m, ToCollector::Result { id: 1, .. })).await;

    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    settings::set(
        &conn,
        visibility::SETTING,
        &Scope::project("w", "p"),
        json!(true),
        &Actor::Panel(None),
        1,
    )
    .unwrap()
    .unwrap();
    hub.settings_changed().await.unwrap();
    // NOTE: a round trip: the core has read the settings once it answers
    hub.snapshot().await.unwrap();
    assert!(hub.private().holds("w", Some("p")));
    // NOTE: the machine's cache is sent anew, without the private note
    let cache = next(&mut rx, |m| matches!(m, ToCollector::Notes { .. })).await;
    assert!(
        matches!(&cache, ToCollector::Notes { notes, .. } if notes.iter().all(|n| n.slug != "salary")),
        "{cache:?}"
    );
    let found = |id: u64, session: &str| {
        call(
            id,
            Call::Recall {
                who: who(session),
                query: Query {
                    text: Some("salary offer".into()),
                    ..Query::default()
                },
            },
        )
    };
    hub.send(found(2, BESIDE)).await.unwrap();
    let beside = next(&mut rx, |m| matches!(m, ToCollector::Result { id: 2, .. })).await;
    assert!(
        matches!(&beside, ToCollector::Result { result: Ok(Reply::Hits(h)), .. } if h.is_empty()),
        "{beside:?}"
    );
    hub.send(found(3, INSIDE)).await.unwrap();
    let inside = next(&mut rx, |m| matches!(m, ToCollector::Result { id: 3, .. })).await;
    assert!(
        matches!(&inside, ToCollector::Result { result: Ok(Reply::Hits(h)), .. } if h.len() == 1),
        "{inside:?}"
    );
    // no message across, and no claim into it from outside
    hub.send(call(
        4,
        Call::Tell {
            who: who(BESIDE),
            to: INSIDE.into(),
            text: "hi".into(),
        },
    ))
    .await
    .unwrap();
    let told = next(&mut rx, |m| matches!(m, ToCollector::Result { id: 4, .. })).await;
    assert!(
        matches!(&told, ToCollector::Result { result: Err(e), .. } if e.contains("no session matches")),
        "{told:?}"
    );
    hub.send(call(
        5,
        Call::Claim {
            who: who(BESIDE),
            what: "sneak in".into(),
            paths: Vec::new(),
            until: None,
            issue: None,
            project: Some("p".into()),
        },
    ))
    .await
    .unwrap();
    let claimed = next(&mut rx, |m| matches!(m, ToCollector::Result { id: 5, .. })).await;
    assert!(
        matches!(&claimed, ToCollector::Result { result: Err(_), .. }),
        "{claimed:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_removal_waits_for_its_machine_and_settles_when_it_comes_back() {
    let dir = std::env::temp_dir().join(format!("ccdash-removal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    store
        .exec(|conn| {
            registry::add(
                conn,
                "w",
                "gone",
                &Actor::Panel(None),
                registry::Origin::Created,
                1,
            )?;
            removals::add(conn, "w", "gone", "navi", true, 1)
        })
        .await
        .unwrap()
        .unwrap();
    let hub = Hub::spawn(
        "hub".into(),
        "http://hub".into(),
        Workspaces::new(&["/w".into()], "/home"),
        store.clone(),
        None,
        0,
        None,
        BTreeMap::new(),
        false,
    );
    let (tx, mut rx) = mpsc::channel(64);
    hub.send(Cmd::CollectorOpen {
        protocol: VERSION,
        unknown_keys: Vec::new(),
        host: "navi".into(),
        conn: 1,
        terminals: Vec::new(),
        features: HostFeatures::default(),
        place: Place::default(),
        addr: None,
        tx,
    })
    .await
    .unwrap();
    let ask = next(&mut rx, |m| matches!(m, ToCollector::ProjectAsk { .. })).await;
    let ToCollector::ProjectAsk {
        id,
        workspace,
        name,
        op,
    } = ask
    else {
        unreachable!()
    };
    assert_eq!((workspace.as_str(), name.as_str()), ("w", "gone"));
    assert_eq!(op, ProjectOp::Delete { force: true });
    hub.send(Cmd::ProjectAnswer {
        host: "navi".into(),
        id,
        facts: None,
        done: Some("deleted".into()),
        error: None,
    })
    .await
    .unwrap();
    let mut left = 1;
    for _ in 0..50 {
        left = store
            .exec(|conn| removals::of_project(conn, "w", "gone"))
            .await
            .unwrap()
            .unwrap()
            .len();
        if left == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(left, 0, "the machine deleted it: nothing waits any more");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_renamed_projects_unit_is_adopted_where_it_waits() {
    let (hub, mut rx, dir) = hub_on_navi("adopt").await;
    let unit = |state| UnitStatus {
        unit: "w/new".into(),
        kind: UnitKind::Git,
        state,
        detail: None,
        snapshot: None,
        files: 0,
        last_pass: None,
        failing_since: None,
        conflicts: Vec::new(),
        held: None,
        diverged: Vec::new(),
        ignored: Vec::new(),
    };
    let report = |state| Cmd::WorkspaceReport {
        host: "navi".into(),
        status: WorkspaceStatus::default(),
        units: vec![unit(state)],
        full: false,
    };
    hub.send(Cmd::WantAdopt {
        unit: "w/new".into(),
        hosts: vec!["navi".into()],
    })
    .await
    .unwrap();
    hub.send(report(UnitState::Seeding)).await.unwrap();
    hub.send(report(UnitState::Unadopted)).await.unwrap();
    let adopt = next(&mut rx, |m| matches!(m, ToCollector::WorkspaceAdopt { .. })).await;
    assert!(matches!(adopt, ToCollector::WorkspaceAdopt { unit: Some(ref u) } if u == "w/new"));
    // NOTE: once: a later report asks nothing more
    hub.send(report(UnitState::Unadopted)).await.unwrap();
    hub.snapshot().await.unwrap();
    while let Ok(m) = rx.try_recv() {
        assert!(!matches!(m, ToCollector::WorkspaceAdopt { .. }), "{m:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_private_chat_lives_in_memory_and_leaves_its_numbers() {
    const CHAT: &str = "cccc2222-0000-4000-8000-000000000000";
    let (hub, mut rx, dir) = hub_on_navi("private-chat").await;
    let hook = |event: &str, extra: Value| {
        let mut payload = json!({"session_id": CHAT, "cwd": "/w", "hook_event_name": event});
        if let (Value::Object(p), Value::Object(e)) = (&mut payload, extra) {
            p.extend(e);
        }
        let mut env = envelope(Source::Hook, None, payload);
        env.private = true;
        Cmd::Input("navi".into(), Input::Envelope(env))
    };
    hub.send(hook("SessionStart", json!({"source": "startup"})))
        .await
        .unwrap();
    hub.send(hook(
        "UserPromptSubmit",
        json!({"prompt": "what do I ask for?"}),
    ))
    .await
    .unwrap();
    let session = hub.resolve(CHAT).await.unwrap().unwrap();
    assert!(session.private_chat);
    assert!(hub.is_private_chat(CHAT));
    let memory = hub
        .chat(CHAT)
        .await
        .unwrap()
        .expect("in memory while it runs");
    let said: i64 = memory
        .lock()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM events WHERE kind = 'prompt'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(said, 1);

    written(&hub).await;
    let disk = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    let on_disk = |sql: &str| -> i64 { disk.query_row(sql, [CHAT], |r| r.get(0)).unwrap() };
    assert_eq!(
        on_disk(
            "SELECT count(*) FROM events e JOIN sessions s ON s.id = e.session_id WHERE s.uuid = ?1"
        ),
        0
    );
    assert_eq!(
        on_disk("SELECT count(*) FROM sessions WHERE uuid = ?1"),
        1,
        "its numbers' row"
    );

    // it writes nothing and nobody reaches it
    let who = Who {
        session: Some(CHAT.to_owned()),
        pid: None,
        cwd: Some("/w".to_owned()),
    };
    hub.send(Cmd::Call {
        host: "navi".into(),
        id: 7,
        call: Call::Note {
            who: who.clone(),
            op: knowledge::NoteOp::Progress {
                text: "leak".into(),
                issue: None,
                project: None,
            },
        },
    })
    .await
    .unwrap();
    let refused = next(&mut rx, |m| matches!(m, ToCollector::Result { id: 7, .. })).await;
    assert!(
        matches!(&refused, ToCollector::Result { result: Err(e), .. } if e.contains("private chat")),
        "{refused:?}"
    );

    hub.send(hook("SessionEnd", json!({"reason": "exit"})))
        .await
        .unwrap();
    let purge = next(&mut rx, |m| matches!(m, ToCollector::Purge { .. })).await;
    assert!(matches!(purge, ToCollector::Purge { ref session } if session == CHAT));
    assert!(
        hub.chat(CHAT).await.unwrap().is_none(),
        "its memory went with it"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_setting_changed_in_the_panel_is_acted_on_without_a_restart() {
    use crate::settings::{self, Scope};

    /// Whether a starting session is told to work in worktrees.
    async fn told(hub: &Hub, rx: &mut mpsc::Receiver<ToCollector>, want: u64) -> bool {
        hub.send(Cmd::Call {
            host: "navi".into(),
            id: want,
            call: Call::Inject {
                who: Who {
                    session: Some(SESSION.to_owned()),
                    pid: None,
                    cwd: Some("/w".to_owned()),
                },
                what: Injection::SessionStart,
            },
        })
        .await
        .unwrap();
        match next(
            rx,
            |m| matches!(m, ToCollector::Result { id, .. } if *id == want),
        )
        .await
        {
            ToCollector::Result {
                result: Ok(Reply::Context(text)),
                ..
            } => text.is_some_and(|text| text.contains("### Worktrees (ccdash)")),
            other => panic!("{other:?}"),
        }
    }
    const SESSION: &str = "eeee1111-0000-4000-8000-000000000000";

    let (hub, mut rx, dir) = hub_on_navi("settings-live").await;
    let mut env = envelope(
        Source::Hook,
        None,
        json!({"session_id": SESSION, "cwd": "/w", "hook_event_name": "SessionStart",
            "source": "startup"}),
    );
    env.project = Some("p".to_owned());
    hub.send(Cmd::Input("navi".into(), Input::Envelope(env)))
        .await
        .unwrap();
    assert!(!told(&hub, &mut rx, 1).await, "off by default");

    // what the API does on a write: the row, then the word to the core
    written(&hub).await;
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    let (key, everywhere) = ("knowledge.worktrees", Scope::everywhere());
    settings::set(&conn, key, &everywhere, json!(true), &Actor::Panel(None), 1)
        .unwrap()
        .unwrap();
    hub.settings_changed().await.unwrap();
    assert!(told(&hub, &mut rx, 2).await);

    settings::unset(&conn, key, &everywhere).unwrap().unwrap();
    hub.settings_changed().await.unwrap();
    assert!(!told(&hub, &mut rx, 3).await, "reset in the panel");

    // the session's project has its own, and another project's is nothing to it
    let (here, there) = (Scope::project("w", "p"), Scope::project("w", "q"));
    settings::set(&conn, key, &there, json!(true), &Actor::Panel(None), 2)
        .unwrap()
        .unwrap();
    hub.settings_changed().await.unwrap();
    assert!(!told(&hub, &mut rx, 4).await);
    settings::set(&conn, key, &here, json!(true), &Actor::Panel(None), 3)
        .unwrap()
        .unwrap();
    hub.settings_changed().await.unwrap();
    assert!(told(&hub, &mut rx, 5).await);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_project_a_session_starts_for_is_pinned_before_its_context() {
    let (hub, mut rx, dir) = hub_on_navi("project").await;
    let start = |id: &str, project: Option<&str>, source: &str| {
        let mut env = envelope(
            Source::Hook,
            None,
            json!({"session_id": id, "cwd": "/w", "hook_event_name": "SessionStart",
                "source": source}),
        );
        env.project = project.map(str::to_owned);
        Cmd::Input("navi".into(), Input::Envelope(env))
    };
    let who = |id: &str| Who {
        session: Some(id.to_owned()),
        pid: None,
        cwd: Some("/w".to_owned()),
    };
    let context = |id: u64, session: &str| Cmd::Call {
        host: "navi".into(),
        id,
        call: Call::Inject {
            who: who(session),
            what: Injection::SessionStart,
        },
    };
    async fn text(rx: &mut mpsc::Receiver<ToCollector>, want: u64) -> Option<String> {
        match next(
            rx,
            |m| matches!(m, ToCollector::Result { id, .. } if *id == want),
        )
        .await
        {
            ToCollector::Result {
                result: Ok(Reply::Context(text)),
                ..
            } => text,
            other => panic!("{other:?}"),
        }
    }

    let good = "eeee0000-0000-4000-8000-000000000000";
    hub.send(start(good, Some("p"), "startup")).await.unwrap();
    let session = hub.resolve(good).await.unwrap().unwrap();
    assert_eq!(session.project.as_deref(), Some("p"));
    assert!(session.project_pinned);

    // a compaction fires SessionStart too: it must not undo the panel
    hub.session_cmd(|reply| Cmd::SetProject {
        key: good.into(),
        project: None,
        reply,
    })
    .await
    .unwrap()
    .unwrap();
    hub.send(start(good, Some("p"), "compact")).await.unwrap();
    assert!(!hub.resolve(good).await.unwrap().unwrap().project_pinned);

    // a bad name leaves the session be, and Claude is told once
    let bad = "ffff0000-0000-4000-8000-000000000000";
    hub.send(start(bad, Some("nope"), "startup")).await.unwrap();
    let session = hub.resolve(bad).await.unwrap().unwrap();
    assert_eq!(session.project, None);
    hub.send(context(1, bad)).await.unwrap();
    let told = text(&mut rx, 1).await.unwrap_or_default();
    assert!(told.contains("not a project of w"), "{told}");
    hub.send(context(2, bad)).await.unwrap();
    let again = text(&mut rx, 2).await.unwrap_or_default();
    assert!(!again.contains("not a project of w"), "{again}");

    // on a machine that keeps shells a session is told how to hand commands over
    assert!(!again.contains("Commands for the user"), "{again}");
    let (tx, mut rx) = mpsc::channel(64);
    hub.send(Cmd::CollectorOpen {
        protocol: VERSION,
        unknown_keys: Vec::new(),
        host: "navi".into(),
        conn: 2,
        terminals: Vec::new(),
        features: HostFeatures {
            terminal: true,
            ..HostFeatures::default()
        },
        place: Place::default(),
        addr: None,
        tx,
    })
    .await
    .unwrap();
    hub.send(context(3, bad)).await.unwrap();
    let told = text(&mut rx, 3).await.unwrap_or_default();
    assert!(
        told.contains("### Commands for the user") && told.contains("```sh block"),
        "{told}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_launch_for_an_issue_claims_it_when_the_session_reports() {
    let dir = std::env::temp_dir().join(format!("ccdash-issue-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    let hub = Hub::spawn(
        "hub".into(),
        "http://hub".into(),
        Workspaces::new(&["/w".into()], "/home"),
        store,
        None,
        0,
        None,
        BTreeMap::new(),
        false,
    );
    let (tx, _rx) = mpsc::channel(64);
    hub.send(Cmd::CollectorOpen {
        protocol: VERSION,
        unknown_keys: Vec::new(),
        host: "navi".into(),
        conn: 1,
        terminals: Vec::new(),
        features: HostFeatures::default(),
        place: Place::default(),
        addr: None,
        tx,
    })
    .await
    .unwrap();
    let launch = hub
        .launch(LaunchReq {
            host: "navi".into(),
            workspace: "w".into(),
            project: None,
            cwd: "/w".into(),
            prompt: "go".into(),
            private: false,
            model: None,
            permission_mode: None,
            effort: None,
            resume: None,
            resumed: None,
            restart: false,
            issue: Some(LaunchIssue {
                slug: "w--fix-it".into(),
                title: "Fix it".into(),
            }),
        })
        .await
        .unwrap()
        .unwrap();
    let sid = "1c4719e5-9508-461b-b1f4-e7b5a4c26f9d";
    let start = envelope(
        Source::Hook,
        Some(&launch.id),
        json!({"session_id": sid, "cwd": "/w", "hook_event_name": "SessionStart"}),
    );
    hub.send(Cmd::Input("navi".into(), Input::Envelope(start)))
        .await
        .unwrap();
    let claim = hub.resolve(sid).await.unwrap().unwrap().claim.unwrap();
    assert_eq!(claim.what, "Fix it");
    assert_eq!(claim.issue.as_deref(), Some("w--fix-it"));
    assert!(claim.paths.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A machine's report that it removed a worktree reaches the others
/// in the setup; the worktree's card on a machine that still has it
/// says where it was removed and why the copy stays; and once every
/// copy is gone the hub's repository of it goes too.
#[tokio::test]
async fn a_worktrees_removal_reaches_the_other_machines_and_its_card() {
    let dir = std::env::temp_dir().join(format!("ccdash-wsleft-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let repos = Arc::new(Repos::open(&dir.join("repos"), setup::Travels::BOTH).unwrap());
    let hub = Hub::spawn(
        "hub".into(),
        "http://hub".into(),
        recorded(&[("w", &[("navi", "/navi/w"), ("flat", "/flat/w")])]),
        Store::open(&dir.join("t.db"), Default::default()).unwrap(),
        None,
        0,
        Some(repos.clone()),
        BTreeMap::new(),
        false,
    );
    let unit = "w/app/.claude/worktrees/fix";
    let mut links = Vec::new();
    for (conn, host) in [(1, "navi"), (2, "flat")] {
        let (tx, rx) = mpsc::channel(256);
        hub.send(Cmd::CollectorOpen {
            protocol: VERSION,
            unknown_keys: Vec::new(),
            host: host.into(),
            conn,
            terminals: Vec::new(),
            features: HostFeatures::default(),
            place: Place {
                home: None,
                root: Some(format!("/{host}")),
            },
            addr: None,
            tx,
        })
        .await
        .unwrap();
        hub.send(Cmd::WorkspaceSeen {
            host: host.into(),
            units: vec![SeenUnit {
                unit: unit.into(),
                kind: UnitKind::Worktree,
                size: 100,
                selected: true,
                excluded: BTreeMap::new(),
                unsyncable: None,
            }],
        })
        .await
        .unwrap();
        links.push(rx);
    }
    let mut flat = links.pop().unwrap();
    let setup_where = |want: fn(&WorkspaceSetup) -> bool| move |m: &ToCollector| matches!(m, ToCollector::WorkspaceSetup { setup } if want(setup));
    next(&mut flat, setup_where(|s| s.units.len() == 1)).await;
    let kept_repo = repos.ensure(unit).unwrap();
    let says = |host: &str, state: UnitState, detail: Option<&str>| Cmd::WorkspaceReport {
        host: host.into(),
        status: WorkspaceStatus::default(),
        units: vec![UnitStatus {
            unit: unit.into(),
            kind: UnitKind::Worktree,
            state,
            detail: detail.map(str::to_owned),
            snapshot: None,
            files: 0,
            last_pass: None,
            failing_since: None,
            conflicts: Vec::new(),
            held: None,
            diverged: Vec::new(),
            ignored: Vec::new(),
        }],
        full: false,
    };
    let card = |hub: Hub| async move {
        let listed = hub.worktrees().await.unwrap();
        let on_flat = listed.iter().find(|h| h.host == "flat").unwrap();
        (
            on_flat.worktrees[0].unit.clone(),
            on_flat.worktrees[0].sync.clone(),
        )
    };
    hub.send(Cmd::Worktrees {
        host: "flat".into(),
        worktrees: vec![Worktree {
            workspace: "w".into(),
            project: Some("app".into()),
            name: "fix".into(),
            path: "/flat/w/app/.claude/worktrees/fix".into(),
            branch: Some("fix".into()),
            head: "0123abcd".into(),
            base: Some("main".into()),
            ahead: Some(0),
            behind: Some(0),
            changed: 1,
            untracked: 0,
            size: None,
            changed_at: 7,
            missing: false,
            locked: false,
            made_by: None,
            made_at: None,
            tried: false,
        }],
    })
    .await
    .unwrap();
    hub.send(says("flat", UnitState::InStep, None))
        .await
        .unwrap();
    let (named, sync) = card(hub.clone()).await;
    assert_eq!(named.as_deref(), Some(unit));
    assert_eq!(
        sync,
        Some(UnitSync {
            travels: true,
            state: Some(UnitState::InStep),
            ..UnitSync::default()
        })
    );

    // navi removed it: flat hears so, and holds a copy
    hub.send(says("navi", UnitState::Removed, None))
        .await
        .unwrap();
    let told = next(&mut flat, setup_where(|s| !s.removed.is_empty())).await;
    let ToCollector::WorkspaceSetup { setup } = told else {
        unreachable!()
    };
    assert!(setup.units.is_empty());
    assert_eq!(setup.removed[unit].by, "navi");
    assert_eq!(
        setup.removed[unit].holders,
        BTreeMap::from([("flat".to_owned(), None)])
    );
    let why = "the worktree `fix` holds 1 changed file(s): land it first, or discard it";
    hub.send(says("flat", UnitState::Kept, Some(why)))
        .await
        .unwrap();
    next(
        &mut flat,
        setup_where(|s| {
            s.removed
                .values()
                .any(|r| r.holders.values().any(Option::is_some))
        }),
    )
    .await;
    let (_, sync) = card(hub.clone()).await;
    assert_eq!(
        sync,
        Some(UnitSync {
            travels: false,
            state: Some(UnitState::Kept),
            detail: Some(why.into()),
            conflicts: 0,
            removed_on: Some("navi".into()),
            copy: true,
        })
    );
    let view = hub.workspace_state().await.unwrap().unwrap();
    assert_eq!(view.removed[unit].holders["flat"].as_deref(), Some(why));

    // flat's copy went: nothing of it is left on the hub
    assert!(kept_repo.exists());
    hub.send(says("flat", UnitState::Removed, None))
        .await
        .unwrap();
    next(&mut flat, setup_where(|s| s.removed.is_empty())).await;
    assert!(!kept_repo.exists(), "the hub's repository went with it");
    let (_, sync) = card(hub.clone()).await;
    assert_eq!(sync.and_then(|s| s.removed_on), None);

    // a machine that is forgotten has no say in any unit
    let reported = |hub: Hub| async move {
        let state = hub.workspace_state().await.unwrap().unwrap();
        state.reports.into_keys().collect::<BTreeSet<_>>()
    };
    assert!(reported(hub.clone()).await.contains("flat"));
    hub.send(Cmd::CollectorClosed {
        host: "flat".into(),
        conn: 2,
    })
    .await
    .unwrap();
    ask(&hub, |reply| Cmd::ForgetHost {
        host: "flat".into(),
        reply,
    })
    .await
    .unwrap();
    assert!(!reported(hub.clone()).await.contains("flat"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn launches_link_their_session_and_stops_answer() {
    let dir = std::env::temp_dir().join(format!("ccdash-launch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    listed(&dir, &["p"]);
    let saved = store.clone();
    let hub = Hub::spawn(
        "hub".into(),
        "http://hub".into(),
        Workspaces::new(&["/w".into()], "/home"),
        store,
        None,
        0,
        None,
        BTreeMap::new(),
        false,
    );
    let req = |resume: Option<&str>| LaunchReq {
        host: "navi".into(),
        workspace: "w".into(),
        project: Some("p".into()),
        cwd: "/w".into(),
        prompt: "go".into(),
        model: None,
        permission_mode: Some("plan".into()),
        effort: None,
        resume: resume.map(str::to_owned),
        resumed: None,
        restart: false,
        issue: None,
        private: false,
    };
    assert!(
        hub.launch(req(None)).await.unwrap().is_err(),
        "offline host"
    );

    let (tx, mut rx) = mpsc::channel(64);
    hub.send(Cmd::CollectorOpen {
        protocol: VERSION,
        unknown_keys: Vec::new(),
        host: "navi".into(),
        conn: 1,
        terminals: Vec::new(),
        features: HostFeatures::default(),
        place: Place::default(),
        addr: None,
        tx,
    })
    .await
    .unwrap();
    hub.send(Cmd::Dirs {
        host: "navi".into(),
        dirs: Dirs::from([("w".to_owned(), vec!["p".to_owned()])]),
    })
    .await
    .unwrap();
    assert_eq!(
        hub.host_dirs().await.unwrap(),
        [(
            "navi".to_owned(),
            Dirs::from([("w".to_owned(), vec!["p".to_owned()])])
        )]
    );
    // NOTE: what the machine reports about its worktrees is served as it is
    let worktree = Worktree {
        workspace: "w".into(),
        project: Some("p".into()),
        name: "fix".into(),
        path: "/w/p/.claude/worktrees/fix".into(),
        branch: Some("fix".into()),
        head: "0123abcd".into(),
        base: Some("main".into()),
        ahead: Some(0),
        behind: Some(2),
        changed: 3,
        untracked: 1,
        size: Some(4096),
        changed_at: 7,
        missing: false,
        locked: false,
        made_by: Some("s1".into()),
        made_at: Some(5),
        tried: false,
    };
    assert!(hub.worktrees().await.unwrap().is_empty());
    hub.send(Cmd::Worktrees {
        host: "navi".into(),
        worktrees: vec![worktree.clone()],
    })
    .await
    .unwrap();
    let listed = hub.worktrees().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].host, "navi");
    assert_eq!(
        listed[0].worktrees,
        [WorktreeView {
            worktree,
            sessions: Vec::new(),
            unit: None,
            sync: None,
        }]
    );
    // NOTE: the panel asks the machine about a worktree it reported, and no other
    let unknown = hub
        .worktree_ask("navi", "/elsewhere", WorktreeAsk::Changes)
        .await
        .unwrap();
    assert!(unknown.unwrap_err().contains("reports no worktree"));
    let offline = hub
        .worktree_ask("flat", "/w/p/.claude/worktrees/fix", WorktreeAsk::Changes)
        .await
        .unwrap();
    assert!(offline.is_err());
    let no_desktop = hub
        .worktree_ask("navi", "/w/p/.claude/worktrees/fix", WorktreeAsk::Show)
        .await
        .unwrap();
    assert!(no_desktop.unwrap_err().contains("opens no directory"));
    let older = hub
        .worktree_ask(
            "navi",
            "/w/p/.claude/worktrees/fix",
            WorktreeAsk::File {
                file: "src/a.rs".into(),
            },
        )
        .await
        .unwrap();
    assert!(older.unwrap_err().contains("its ccdash is older"));
    let asking = {
        let hub = hub.clone();
        tokio::spawn(async move {
            hub.worktree_ask("navi", "/w/p/.claude/worktrees/fix", WorktreeAsk::Remove)
                .await
        })
    };
    let id = match next(&mut rx, |m| matches!(m, ToCollector::WorktreeAsk { .. })).await {
        ToCollector::WorktreeAsk { id, path, what } => {
            assert_eq!(path, "/w/p/.claude/worktrees/fix");
            assert_eq!(what, WorktreeAsk::Remove);
            id
        }
        other => panic!("{other:?}"),
    };
    hub.send(Cmd::WorktreeAnswer {
        host: "navi".into(),
        id,
        changes: None,
        done: Some("removed the worktree `fix`".into()),
        error: None,
    })
    .await
    .unwrap();
    assert_eq!(
        asking.await.unwrap().unwrap(),
        Ok(WorktreeReply::Done("removed the worktree `fix`".into()))
    );
    let first = hub.launch(req(None)).await.unwrap().unwrap();
    assert_eq!(first.state, LaunchState::Pending);
    let sent = next(&mut rx, |m| matches!(m, ToCollector::Launch { .. })).await;
    assert!(
        matches!(sent, ToCollector::Launch { ref launch, ref cwd, .. }
        if launch == &first.id && cwd == "/w")
    );

    // the session's hooks carry the launch id
    let sid = "9c4719e5-9508-461b-b1f4-e7b5a4c26f9d";
    let start = envelope(
        Source::Hook,
        Some(&first.id),
        json!({"session_id": sid, "cwd": "/w", "hook_event_name": "SessionStart"}),
    );
    hub.send(Cmd::Input("navi".into(), Input::Envelope(start)))
        .await
        .unwrap();
    let started = hub.launch_of(&first.id).await.unwrap().unwrap();
    assert_eq!(
        started.state,
        LaunchState::Started {
            session: sid.into()
        }
    );
    let session = hub.resolve(sid).await.unwrap().unwrap();
    assert!(session.launched);
    // at the workspace root, under the launch's project
    assert_eq!(session.cwd, "/w");
    assert_eq!(session.project.as_deref(), Some("p"));
    assert!(session.project_pinned);
    // the panel may move it; an unknown project is refused
    assert!(
        hub.set_project(sid, Some("nope".into()))
            .await
            .unwrap()
            .is_err()
    );
    let moved = hub.set_project(sid, None).await.unwrap().unwrap();
    assert_eq!(
        (moved.project, moved.project_pinned),
        (None, false),
        "the directory's again"
    );
    assert_eq!(
        hub.set_project(sid, Some("p".into()))
            .await
            .unwrap()
            .unwrap()
            .project
            .as_deref(),
        Some("p")
    );

    // a session whose hooks lack the id: linked through the printed one
    let second = hub.launch(req(None)).await.unwrap().unwrap();
    hub.send(Cmd::Launched {
        host: "navi".into(),
        launch: second.id.clone(),
        session: Some("aaaabbbb".into()),
        error: None,
    })
    .await
    .unwrap();
    assert_eq!(
        hub.launch_of(&second.id).await.unwrap().unwrap().state,
        LaunchState::Pending
    );
    let poll_again = || AgentEntry {
        session_id: "aaaabbbb-0000-4000-8000-000000000000".into(),
        id: Some("aaaabbbb".into()),
        cwd: Some("/w".into()),
        kind: Some("background".into()),
        pid: Some(std::process::id()),
        branch: Some("feat".into()),
        ..AgentEntry::default()
    };
    let poll = poll_again();
    hub.send(Cmd::Input(
        "navi".into(),
        Input::Agents(vec![poll], now_ms(), Vec::new()),
    ))
    .await
    .unwrap();
    assert!(matches!(
        hub.launch_of(&second.id).await.unwrap().unwrap().state,
        LaunchState::Started { ref session } if session.starts_with("aaaabbbb")
    ));
    let bg = hub.resolve("aaaabbbb").await.unwrap().unwrap();
    assert_eq!(
        (bg.kind, bg.branch.as_deref()),
        (Kind::Background, Some("feat"))
    );

    let third = hub.launch(req(None)).await.unwrap().unwrap();
    hub.send(Cmd::Launched {
        host: "navi".into(),
        launch: third.id.clone(),
        session: None,
        error: Some("not trusted".into()),
    })
    .await
    .unwrap();
    assert_eq!(
        hub.launch_of(&third.id).await.unwrap().unwrap().state,
        LaunchState::Failed {
            error: "not trusted".into()
        }
    );

    // continued as a copy under a new id: the printed id names it
    let prompt = envelope(
        Source::Hook,
        None,
        json!({"session_id": sid, "cwd": "/w", "hook_event_name": "UserPromptSubmit", "prompt": "go"}),
    );
    hub.send(Cmd::Input("navi".into(), Input::Envelope(prompt)))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    let copy = hub.launch(req(Some(sid))).await.unwrap().unwrap();
    hub.send(Cmd::Launched {
        host: "navi".into(),
        launch: copy.id.clone(),
        session: Some("cccc0000".into()),
        error: None,
    })
    .await
    .unwrap();
    let polled = AgentEntry {
        session_id: "cccc0000-0000-4000-8000-000000000000".into(),
        id: Some("cccc0000".into()),
        kind: Some("background".into()),
        pid: Some(std::process::id()),
        ..AgentEntry::default()
    };
    hub.send(Cmd::Input(
        "navi".into(),
        Input::Agents(vec![poll_again(), polled], now_ms(), Vec::new()),
    ))
    .await
    .unwrap();
    assert!(matches!(
        hub.launch_of(&copy.id).await.unwrap().unwrap().state,
        LaunchState::Started { ref session } if session.starts_with("cccc0000")
    ));
    // the copy is linked to the session it continues, and its chat starts with that one's
    let continued = hub.resolve("cccc0000").await.unwrap().unwrap();
    assert_eq!(continued.continues.as_deref(), Some(sid));
    assert_eq!(
        hub.resolve(sid).await.unwrap().unwrap().continued_as,
        Some(continued.id.clone())
    );
    saved.exec(|_| ()).await.unwrap();
    let chat = crate::conversation::conversation(&saved.reader().unwrap(), &continued.id, None, 10)
        .unwrap();
    assert_eq!(
        chat.exchanges
            .iter()
            .map(|e| (e.session.as_deref(), e.prompt.as_deref()))
            .collect::<Vec<_>>(),
        [(Some(sid), None), (Some(sid), Some("go")), (None, None)]
    );
    assert!(matches!(
        chat.exchanges[2].items[..],
        [crate::conversation::Item::Continued { ref session, known: true, .. }] if session == sid
    ));
    assert_eq!(
        store::continued_as(&saved.reader().unwrap(), sid).unwrap(),
        Some(continued.id.clone())
    );

    // stop: the host is asked, the request answers with its report
    let waiting = {
        let hub = hub.clone();
        tokio::spawn(async move {
            hub.session_cmd(|reply| Cmd::Stop {
                key: "aaaabbbb".into(),
                reply,
            })
            .await
            .unwrap()
        })
    };
    let stop = next(&mut rx, |m| matches!(m, ToCollector::Stop { .. })).await;
    assert!(
        matches!(stop, ToCollector::Stop { kind: Kind::Background, ref session, .. }
        if session.starts_with("aaaabbbb"))
    );
    hub.send(Cmd::Stopped {
        host: "navi".into(),
        session: bg.id.clone(),
        error: None,
    })
    .await
    .unwrap();
    let killed = waiting.await.unwrap().unwrap();
    assert_eq!(
        (killed.id.clone(), killed.activity),
        (bg.id.clone(), Activity::Gone)
    );
    // Claude Code goes on listing a stopped job as finished
    hub.send(Cmd::Input(
        "navi".into(),
        Input::Agents(
            vec![AgentEntry {
                state: Some("done".into()),
                pid: None,
                ..poll_again()
            }],
            now_ms(),
            Vec::new(),
        ),
    ))
    .await
    .unwrap();
    assert_eq!(
        hub.resolve("aaaabbbb").await.unwrap().unwrap().activity,
        Activity::Gone
    );

    let forgotten = hub
        .session_cmd(|reply| Cmd::Forget {
            key: sid.into(),
            reply,
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(forgotten.activity, Activity::Gone);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_message_finds_a_session_only_the_store_knows_unless_it_ended() {
    let dir = std::env::temp_dir().join(format!("ccdash-tell-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    let rows = store.clone();
    let hub = Hub::spawn(
        "hub".into(),
        "http://hub".into(),
        Workspaces::new(&["/w".into()], "/home"),
        store,
        None,
        0,
        None,
        BTreeMap::new(),
        false,
    );
    // as after a hub restart: in the table, not yet in the live state
    let now = now_ms();
    rows.exec(move |conn: &mut Connection| {
        crate::sessions::put(conn, "2aaa", "navi", "/w", now, "");
        crate::sessions::put(conn, "2bbb", "navi", "/w", now, "ended_at = started_at");
        for session in ["2aaa", "2bbb"] {
            crate::store::put_in(conn, session, "w", None);
        }
    })
    .await
    .unwrap();
    let (tx, mut rx) = mpsc::channel(64);
    hub.send(Cmd::CollectorOpen {
        protocol: VERSION,
        unknown_keys: Vec::new(),
        host: "navi".into(),
        conn: 1,
        terminals: Vec::new(),
        features: HostFeatures::default(),
        place: Place::default(),
        addr: None,
        tx,
    })
    .await
    .unwrap();
    let sid = "6c4719e5-9508-461b-b1f4-e7b5a4c26f9d";
    let start = envelope(
        Source::Hook,
        None,
        json!({"session_id": sid, "cwd": "/w", "hook_event_name": "SessionStart"}),
    );
    hub.send(Cmd::Input("navi".into(), Input::Envelope(start)))
        .await
        .unwrap();
    let tell = |id: u64, to: &str| Cmd::Call {
        host: "navi".into(),
        id,
        call: Call::Tell {
            who: Who {
                session: Some(sid.into()),
                pid: None,
                cwd: None,
            },
            to: to.into(),
            text: "hello".into(),
        },
    };
    let mut answer = async |id: u64, to: &str| {
        hub.send(tell(id, to)).await.unwrap();
        match next(
            &mut rx,
            |m| matches!(m, ToCollector::Result { id: got, .. } if *got == id),
        )
        .await
        {
            ToCollector::Result { result, .. } => result,
            _ => unreachable!(),
        }
    };
    let first = answer(1, "2aaa").await;
    assert!(matches!(first, Ok(Reply::Sent)), "{first:?}");
    assert_eq!(
        answer(2, "2bbb").await.unwrap_err(),
        "that session has ended"
    );
    let unknown = answer(3, "2ccc").await.unwrap_err();
    assert!(unknown.contains("no session matches"), "{unknown}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn claims_place_a_root_session_under_a_project() {
    let dir = std::env::temp_dir().join(format!("ccdash-claimproj-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    listed(&dir, &["p"]);
    let reader = store.clone();
    let hub = Hub::spawn(
        "hub".into(),
        "http://hub".into(),
        Workspaces::new(&["/w".into()], "/home"),
        store,
        None,
        0,
        None,
        BTreeMap::new(),
        false,
    );
    let (tx, mut rx) = mpsc::channel(64);
    hub.send(Cmd::CollectorOpen {
        protocol: VERSION,
        unknown_keys: Vec::new(),
        host: "navi".into(),
        conn: 1,
        terminals: Vec::new(),
        features: HostFeatures::default(),
        place: Place::default(),
        addr: None,
        tx,
    })
    .await
    .unwrap();
    hub.send(Cmd::Dirs {
        host: "navi".into(),
        dirs: Dirs::from([("w".to_owned(), vec!["p".to_owned()])]),
    })
    .await
    .unwrap();
    let sid = "7c4719e5-9508-461b-b1f4-e7b5a4c26f9d";
    let start = envelope(
        Source::Hook,
        None,
        json!({"session_id": sid, "cwd": "/w", "hook_event_name": "SessionStart"}),
    );
    hub.send(Cmd::Input("navi".into(), Input::Envelope(start)))
        .await
        .unwrap();
    let who = Who {
        session: Some(sid.into()),
        pid: None,
        cwd: None,
    };
    let call = |id: u64, call: Call| Cmd::Call {
        host: "navi".into(),
        id,
        call,
    };
    let claim = |project: &str| Call::Claim {
        who: who.clone(),
        what: "the hub".into(),
        paths: vec!["src".into()],
        until: None,
        issue: None,
        project: Some(project.into()),
    };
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

    // a session at the root has no project until it claims one
    assert_eq!(hub.resolve(sid).await.unwrap().unwrap().project, None);
    hub.send(call(1, claim("nope"))).await.unwrap();
    let refused = result(&mut rx, 1).await.unwrap_err();
    assert!(refused.contains("not a project of w"), "{refused}");
    hub.send(call(2, claim("p"))).await.unwrap();
    match result(&mut rx, 2).await.unwrap() {
        Reply::Claimed(Some(c)) => {
            assert_eq!(c.paths, ["/w/p/src"], "relative to the project")
        }
        other => panic!("{other:?}"),
    }
    let session = hub.resolve(sid).await.unwrap().unwrap();
    assert_eq!(session.project.as_deref(), Some("p"));
    assert!(session.project_pinned);

    // notes default to the session's project; a named one must be known
    let remember = |project: Option<&str>, slug: &str| Call::Note {
        who: who.clone(),
        op: knowledge::NoteOp::Remember {
            title: "T".into(),
            body: "b".into(),
            slug: Some(slug.into()),
            project: project.map(str::to_owned),
            summary: None,
            supersedes: None,
            status: None,
        },
    };
    hub.send(call(3, remember(Some("nope"), "n--x")))
        .await
        .unwrap();
    assert!(result(&mut rx, 3).await.is_err());
    hub.send(call(4, remember(None, "p--x"))).await.unwrap();
    assert!(matches!(result(&mut rx, 4).await, Ok(Reply::Written(_))));
    let conn = reader.reader().unwrap();
    let note = knowledge::get(&conn, "w", "p--x").unwrap().unwrap();
    assert_eq!(note.project.as_deref(), Some("p"));
    assert!(knowledge::get(&conn, "w", "n--x").unwrap().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_claim_meets_an_edit_on_a_machine_with_another_layout() {
    let dir = std::env::temp_dir().join(format!("ccdash-claimlayout-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let hub = Hub::spawn(
        "hub".into(),
        "http://hub".into(),
        recorded(&[("w", &[("navi", "/home/n/w"), ("win", "C:/Users/F/w")])]),
        Store::open(&dir.join("t.db"), Default::default()).unwrap(),
        None,
        0,
        None,
        BTreeMap::new(),
        false,
    );
    let machines = [
        (
            "navi",
            "/home/n",
            "/home/n/w/p",
            "5e3f1c2a-0000-4000-8000-0000000000a1",
        ),
        (
            "win",
            r"C:\Users\F",
            r"C:\Users\F\w\p",
            "5e3f1c2a-0000-4000-8000-0000000000a2",
        ),
    ];
    let mut rxs = HashMap::new();
    for (conn, (host, home, cwd, sid)) in machines.into_iter().enumerate() {
        let (tx, rx) = mpsc::channel(64);
        hub.send(Cmd::CollectorOpen {
            protocol: VERSION,
            unknown_keys: Vec::new(),
            host: host.into(),
            conn: conn as u64,
            terminals: Vec::new(),
            features: HostFeatures::default(),
            place: Place {
                home: Some(home.into()),
                root: None,
            },
            addr: None,
            tx,
        })
        .await
        .unwrap();
        let start = envelope(
            Source::Hook,
            None,
            json!({"session_id": sid, "cwd": cwd, "hook_event_name": "SessionStart"}),
        );
        hub.send(Cmd::Input(host.into(), Input::Envelope(start)))
            .await
            .unwrap();
        rxs.insert(host, rx);
    }
    let who = |sid: &str| Who {
        session: Some(sid.into()),
        pid: None,
        cwd: None,
    };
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
    // NOTE: navi claims `src` of the project, as it has it
    hub.send(Cmd::Call {
        host: "navi".into(),
        id: 1,
        call: Call::Claim {
            who: who(machines[0].3),
            what: "the hub".into(),
            paths: vec!["src".into()],
            until: None,
            issue: None,
            project: None,
        },
    })
    .await
    .unwrap();
    match result(rxs.get_mut("navi").unwrap(), 1).await.unwrap() {
        Reply::Claimed(Some(c)) => assert_eq!(c.paths, ["/home/n/w/p/src"]),
        other => panic!("{other:?}"),
    }
    // NOTE: an edit of the same place on the Windows machine is told of it
    let edit = |id: u64, path: &str| Cmd::Call {
        host: "win".into(),
        id,
        call: Call::Inject {
            who: who(machines[1].3),
            what: Injection::Edit { path: path.into() },
        },
    };
    hub.send(edit(2, r"C:\Users\F\w\p\SRC\hub\core.rs"))
        .await
        .unwrap();
    match result(rxs.get_mut("win").unwrap(), 2).await.unwrap() {
        Reply::Context(Some(text)) => {
            assert!(text.contains("claimed by another session"), "{text}");
            assert!(text.contains("\"the hub\" (src)"), "{text}");
        }
        other => panic!("{other:?}"),
    }
    hub.send(edit(3, r"C:\Users\F\w\p\docs\x.md"))
        .await
        .unwrap();
    match result(rxs.get_mut("win").unwrap(), 3).await.unwrap() {
        Reply::Context(text) => assert!(
            !text
                .unwrap_or_default()
                .contains("claimed by another session"),
            "another place"
        ),
        other => panic!("{other:?}"),
    }
    // NOTE: the claim holds for the same place in a worktree of the project
    hub.send(edit(
        4,
        r"C:\Users\F\w\p\.claude\worktrees\fix\SRC\hub\core.rs",
    ))
    .await
    .unwrap();
    match result(rxs.get_mut("win").unwrap(), 4).await.unwrap() {
        Reply::Context(Some(text)) => {
            assert!(text.contains("claimed by another session"), "{text}");
        }
        other => panic!("{other:?}"),
    }
    drop(hub);
    let _ = std::fs::remove_dir_all(&dir);
}

fn report(can_suspend: bool, ipv4: &str) -> Box<MachineReport> {
    Box::new(MachineReport {
        at: now_ms(),
        boot_at: 0,
        slept_ms: 0,
        resumed_at: None,
        os: None,
        kernel: "7.2".into(),
        reboot_pending: None,
        cpu: crate::machine::Cpu {
            cores: 4,
            usage_pct: None,
            load: [0.0; 3],
            temp_c: None,
        },
        memory: crate::machine::Memory::default(),
        disks: Vec::new(),
        battery: None,
        nics: vec![crate::machine::Nic {
            name: "enp1".into(),
            mac: "30:56:0f:74:65:de".into(),
            ipv4: vec![ipv4.into()],
            wake: true,
        }],
        can_suspend,
        can_lock: true,
        locked: Some(false),
    })
}

async fn ask<T>(hub: &Hub, make: impl FnOnce(oneshot::Sender<T>) -> Cmd) -> T {
    let (reply, rx) = oneshot::channel();
    hub.send(make(reply)).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), rx)
        .await
        .expect("an answer")
        .unwrap()
}

#[tokio::test]
async fn machines_suspend_wake_and_are_kept() {
    let dir = std::env::temp_dir().join(format!("ccdash-power-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    let listener = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    listener
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let via = BTreeMap::from([(
        "navi".to_owned(),
        listener.local_addr().unwrap().to_string(),
    )]);
    let spawn = |store: Store| {
        Hub::spawn(
            "hub".into(),
            "http://hub".into(),
            Workspaces::new(&["/w".into()], "/home"),
            store,
            None,
            0,
            None,
            via.clone(),
            false,
        )
    };
    let hub = spawn(store.clone());
    let (tx, mut rx) = mpsc::channel(256);
    hub.send(Cmd::CollectorOpen {
        protocol: VERSION,
        unknown_keys: Vec::new(),
        host: "navi".into(),
        conn: 1,
        terminals: Vec::new(),
        features: HostFeatures::default(),
        place: Place::default(),
        addr: None,
        tx,
    })
    .await
    .unwrap();
    let suspend = |force| {
        move |reply| Cmd::Power {
            host: "navi".into(),
            action: PowerAction::Suspend,
            force,
            names: true,
            reply,
        }
    };

    // before a report: suspend is refused, waking an awake machine too
    let refused = ask(&hub, suspend(false)).await.unwrap_err();
    assert!(refused.contains("power.suspend"), "{refused}");
    let awake = ask(&hub, |reply| Cmd::Wake {
        host: "navi".into(),
        reply,
    })
    .await
    .unwrap_err();
    assert!(awake.contains("is awake"), "{awake}");

    // a working session holds the suspend back unless forced
    hub.send(Cmd::Machine {
        host: "navi".into(),
        report: report(true, "203.0.113.4/24"),
    })
    .await
    .unwrap();
    let sid = "5e3f1c2a-0000-4000-8000-0000000000aa";
    for event in ["SessionStart", "UserPromptSubmit"] {
        hub.send(Cmd::Input(
            "navi".into(),
            Input::Envelope(envelope(
                Source::Hook,
                None,
                json!({"session_id": sid, "cwd": "/w/p", "hook_event_name": event, "prompt": "go"}),
            )),
        ))
        .await
        .unwrap();
    }
    let busy = ask(&hub, suspend(false)).await.unwrap_err();
    assert!(busy.contains("a session is working"), "{busy}");

    // a lock ignores working sessions and leaves the machine awake
    let (reply, answer) = oneshot::channel();
    hub.send(Cmd::Power {
        host: "navi".into(),
        action: PowerAction::Lock,
        force: false,
        names: true,
        reply,
    })
    .await
    .unwrap();
    let ToCollector::Power { id, action } =
        next(&mut rx, |m| matches!(m, ToCollector::Power { .. })).await
    else {
        unreachable!()
    };
    assert_eq!(action, PowerAction::Lock);
    hub.send(Cmd::PowerDone {
        host: "navi".into(),
        id,
        error: None,
    })
    .await
    .unwrap();
    assert!(answer.await.unwrap().is_ok_and(|s| s.power.is_none()));

    // forced: the collector is asked, and its refusal comes back
    let (reply, answer) = oneshot::channel();
    hub.send(suspend(true)(reply)).await.unwrap();
    let ToCollector::Power { id, .. } =
        next(&mut rx, |m| matches!(m, ToCollector::Power { .. })).await
    else {
        unreachable!()
    };
    let again = ask(&hub, suspend(true)).await.unwrap_err();
    assert!(again.contains("already on its way"), "{again}");
    hub.send(Cmd::PowerDone {
        host: "navi".into(),
        id: id.clone(),
        error: Some("Operation inhibited".into()),
    })
    .await
    .unwrap();
    assert_eq!(answer.await.unwrap().unwrap_err(), "Operation inhibited");

    // accepted: asleep, then the link drops
    let (reply, answer) = oneshot::channel();
    hub.send(suspend(true)(reply)).await.unwrap();
    let ToCollector::Power { id, .. } =
        next(&mut rx, |m| matches!(m, ToCollector::Power { .. })).await
    else {
        unreachable!()
    };
    hub.send(Cmd::PowerDone {
        host: "navi".into(),
        id,
        error: None,
    })
    .await
    .unwrap();
    let status = answer.await.unwrap().unwrap();
    assert!(matches!(status.power, Some(Power::Asleep { .. })));
    hub.send(Cmd::CollectorClosed {
        host: "navi".into(),
        conn: 1,
    })
    .await
    .unwrap();

    // no shared network, so `via` carries the packets
    let snap = hub.snapshot().await.unwrap();
    let navi = snap.hosts.iter().find(|h| h.name == "navi").unwrap();
    assert!(!navi.connected);
    assert!(matches!(&navi.wake, Some(Wake::Ready { to, .. }) if *to == via["navi"]));
    let status = ask(&hub, |reply| Cmd::Wake {
        host: "navi".into(),
        reply,
    })
    .await
    .unwrap();
    assert!(matches!(status.power, Some(Power::Waking { .. })));
    let mut buf = [0u8; 200];
    let (n, _) = listener.recv_from(&mut buf).unwrap();
    assert_eq!(n, 102);
    assert_eq!(
        &buf[..12],
        &[
            0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x30, 0x56, 0x0f, 0x74, 0x65, 0xde
        ]
    );

    // a new hub knows the machine, offline, with its report and wake path
    written(&hub).await;
    let hub = spawn(store);
    let snap = hub.snapshot().await.unwrap();
    let navi = snap.hosts.iter().find(|h| h.name == "navi").expect("kept");
    assert!(!navi.connected);
    assert!(navi.machine.as_ref().is_some_and(|m| m.can_suspend));
    assert!(matches!(navi.wake, Some(Wake::Ready { .. })));
    assert!(snap.hub.is_some());
    ask(&hub, |reply| Cmd::ForgetHost {
        host: "navi".into(),
        reply,
    })
    .await
    .unwrap();
    assert!(hub.snapshot().await.unwrap().hosts.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn drafts_are_kept_and_edited_on_a_machine() {
    let (hub, rx, dir) = hub_on_navi("drafts").await;
    let mut updates = hub.subscribe();
    // bad keys and the wrong length are refused
    assert!(hub.draft("nope", "x").await.unwrap().is_err());
    assert!(
        hub.draft("start", &"x".repeat(drafts::MAX_TEXT + 1))
            .await
            .unwrap()
            .is_err()
    );
    // a write lands in the snapshot and on the stream
    let d = hub.draft("start", "first words").await.unwrap().unwrap();
    assert_eq!(d.text, "first words");
    assert!(d.editing.is_none());
    let snap = hub.snapshot().await.unwrap();
    assert_eq!(snap.drafts.len(), 1);
    assert_eq!(snap.drafts[0].key, "start");
    let streamed = loop {
        match tokio::time::timeout(Duration::from_secs(5), updates.recv())
            .await
            .expect("a draft update")
            .unwrap()
        {
            Update::Draft { draft } => break draft,
            _ => continue,
        }
    };
    assert_eq!(streamed.text, "first words");
    // navi came without an editor: refused; another machine: not connected
    let err = hub
        .edit_draft("start", "navi", "first words")
        .await
        .unwrap()
        .unwrap_err();
    assert!(err.contains("[edit] command"), "{err}");
    let err = hub
        .edit_draft("start", "flat", "first words")
        .await
        .unwrap()
        .unwrap_err();
    assert!(err.contains("not connected"), "{err}");
    // reconnect navi with an editor
    let (tx, rx2) = mpsc::channel(64);
    hub.send(Cmd::CollectorOpen {
        protocol: VERSION,
        unknown_keys: Vec::new(),
        host: "navi".into(),
        conn: 2,
        terminals: Vec::new(),
        features: HostFeatures {
            edit: true,
            ..HostFeatures::default()
        },
        place: Place::default(),
        addr: None,
        tx,
    })
    .await
    .unwrap();
    drop(rx);
    let mut rx = rx2;
    let d = hub
        .edit_draft("start", "navi", "second words")
        .await
        .unwrap()
        .unwrap();
    let editing = d.editing.clone().expect("editing");
    assert_eq!(editing.host, "navi");
    let msg = next(&mut rx, |m| matches!(m, ToCollector::Edit { .. })).await;
    let ToCollector::Edit { id, key, text } = msg else {
        unreachable!()
    };
    assert_eq!(
        (id.as_str(), key.as_str(), text.as_str()),
        (editing.id.as_str(), "start", "second words")
    );
    // the panel may not write over an open editor; a second editor is refused
    assert!(
        hub.draft("start", "typed meanwhile")
            .await
            .unwrap()
            .is_err()
    );
    assert!(hub.edit_draft("start", "navi", "x").await.unwrap().is_err());
    // a stale result (another id) is dropped; the right one lands
    hub.send(Cmd::Edited {
        host: "navi".into(),
        id: "0ld".into(),
        key: "start".into(),
        text: Some("stale".into()),
        error: None,
    })
    .await
    .unwrap();
    hub.send(Cmd::Edited {
        host: "navi".into(),
        id: id.clone(),
        key: "start".into(),
        text: Some("edited words\n".into()),
        error: None,
    })
    .await
    .unwrap();
    let snap = hub.snapshot().await.unwrap();
    assert_eq!(snap.drafts[0].text, "edited words\n");
    assert!(snap.drafts[0].editing.is_none());
    // a cancel closes the editor and keeps the text; the collector hears
    let d = hub
        .edit_draft("start", "navi", "edited words\n")
        .await
        .unwrap()
        .unwrap();
    let open = d.editing.unwrap().id;
    next(&mut rx, |m| matches!(m, ToCollector::Edit { .. })).await;
    let d = hub.cancel_edit("start").await.unwrap().unwrap();
    assert!(d.editing.is_none());
    assert_eq!(d.notice.as_deref(), Some("cancelled"));
    assert_eq!(d.text, "edited words\n");
    assert!(matches!(
        next(&mut rx, |m| matches!(m, ToCollector::EditCancel { .. })).await,
        ToCollector::EditCancel { id } if id == open
    ));
    assert!(hub.cancel_edit("start").await.unwrap().is_err());
    // the editor's late text after a cancel is dropped
    hub.send(Cmd::Edited {
        host: "navi".into(),
        id: open,
        key: "start".into(),
        text: Some("after cancel".into()),
        error: None,
    })
    .await
    .unwrap();
    assert_eq!(
        hub.snapshot().await.unwrap().drafts[0].text,
        "edited words\n"
    );
    // the machine going away while an editor is open frees the draft
    hub.edit_draft("start", "navi", "edited words\n")
        .await
        .unwrap()
        .unwrap();
    hub.send(Cmd::CollectorClosed {
        host: "navi".into(),
        conn: 2,
    })
    .await
    .unwrap();
    let d = &hub.snapshot().await.unwrap().drafts[0];
    assert!(d.editing.is_none());
    assert!(
        d.notice.as_deref().unwrap_or("").contains("disconnected"),
        "{d:?}"
    );
    // an empty text drops the draft
    let d = hub.draft("start", "  ").await.unwrap().unwrap();
    assert_eq!(d.text, "");
    assert!(hub.snapshot().await.unwrap().drafts.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_hub_restart_keeps_when_a_session_last_spoke_and_was_handed_over() {
    const HOUR: i64 = 3_600_000;
    let dir = crate::fsx::Scratch::new("ccdash-restart-times");
    let spawn = || {
        let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
        let hub = Hub::spawn(
            "hub".into(),
            "http://hub".into(),
            Workspaces::new(&["/w".into()], "/home"),
            store.clone(),
            None,
            0,
            None,
            BTreeMap::new(),
            false,
        );
        (hub, store)
    };
    let link = async |hub: &Hub| {
        let (tx, rx) = mpsc::channel(64);
        hub.send(Cmd::CollectorOpen {
            protocol: VERSION,
            unknown_keys: Vec::new(),
            host: "navi".into(),
            conn: 1,
            terminals: Vec::new(),
            features: HostFeatures::default(),
            place: Place::default(),
            addr: None,
            tx,
        })
        .await
        .unwrap();
        rx
    };
    // a job that sleeps since its turn ended, and a session open in a terminal
    let (job, desk) = (
        "aaaa0000-0000-4000-8000-000000000000",
        "bbbb0000-0000-4000-8000-000000000000",
    );
    let polled = |started: i64| {
        let entry = |id: &str, kind: &str| AgentEntry {
            session_id: id.into(),
            cwd: Some("/w".into()),
            kind: Some(kind.into()),
            started_at: Some(started),
            ..AgentEntry::default()
        };
        let asleep = AgentEntry {
            id: Some("aaaa0000".into()),
            state: Some("done".into()),
            ..entry(job, "background")
        };
        let waiting = AgentEntry {
            pid: Some(std::process::id()),
            status: Some("waiting".into()),
            ..entry(desk, "interactive")
        };
        Cmd::Input(
            "navi".into(),
            Input::Agents(vec![asleep, waiting], now_ms(), Vec::new()),
        )
    };
    let now = now_ms();
    let (started, prompted, handed_over) = (now - 30 * HOUR, now - 29 * HOUR, now - 28 * HOUR);
    let times = async |hub: &Hub, id: &str| {
        let s = hub.resolve(id).await.unwrap().unwrap();
        (s.activity, s.activity_since, s.last_event_at)
    };

    let (hub, saved) = spawn();
    let _rx = link(&hub).await;
    for id in [job, desk] {
        for (ts, event) in [
            (started, "SessionStart"),
            (prompted, "UserPromptSubmit"),
            (handed_over, "Stop"),
        ] {
            let hook = Envelope {
                ts,
                pid: None,
                ..envelope(
                    Source::Hook,
                    None,
                    json!({"session_id": id, "cwd": "/w", "hook_event_name": event,
                        "prompt": "go", "last_assistant_message": "done"}),
                )
            };
            hub.send(Cmd::Input("navi".into(), Input::Envelope(hook)))
                .await
                .unwrap();
        }
    }
    hub.send(polled(started)).await.unwrap();
    hub.send(Cmd::Tick(now)).await.unwrap();
    let before = (Activity::Parked, handed_over, handed_over);
    assert_eq!(times(&hub, job).await, before);
    assert_eq!(times(&hub, desk).await, before);
    saved.exec(|_| ()).await.unwrap();
    drop((hub, saved, _rx));
    tokio::time::sleep(Duration::from_millis(100)).await;

    // twice: what the first restart writes must not mislead the second
    for restart in 1..=2 {
        let (hub, saved) = spawn();
        let _rx = link(&hub).await;
        hub.send(polled(started)).await.unwrap();
        hub.send(Cmd::Tick(now_ms())).await.unwrap();
        assert_eq!(times(&hub, job).await, before, "the job, restart {restart}");
        assert_eq!(
            times(&hub, desk).await,
            before,
            "the terminal's, restart {restart}"
        );
        saved.exec(|_| ()).await.unwrap();
        // prompt, hand-over, parking: finding it again is no transition
        let transitions: i64 = saved
            .reader()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM events e JOIN sessions s ON s.id = e.session_id
                    WHERE e.kind = 'activity' AND s.uuid IN (?1, ?2)",
                [job, desk],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(transitions, 6, "restart {restart}");
        drop((hub, saved, _rx));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// A rule `name` with `text`, as a machine found it in `place`.
fn found_rule(place: crate::harness::Place, name: &str, text: &str) -> crate::harness::Found {
    let base = if place.workspace.is_some() {
        ".claude/"
    } else {
        ""
    };
    crate::harness::Found {
        place,
        kind: crate::harness::FoundKind::Rule,
        path: format!("{base}rules/{name}.md"),
        link: None,
        problem: None,
        count: 0,
        bytes: 0,
        files: vec![crate::harness::FoundFile {
            path: format!("{name}.md"),
            content: text.to_owned(),
            encoding: crate::harness::Encoding::Text,
            executable: false,
        }],
    }
}

#[tokio::test]
async fn what_a_machine_found_is_kept_once_its_report_is_whole_and_the_panels_are_told() {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::harness_changes::MAX_PART;
    use crate::harness::{Found, Place as At, Scope, found};

    let dir = crate::fsx::Scratch::new("ccdash-core-found-report");
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    let hub = Hub::spawn(
        "hub".into(),
        "http://hub".into(),
        Workspaces::new(&["/acme".into(), "/marks".into()], "/home"),
        store.clone(),
        None,
        0,
        None,
        BTreeMap::new(),
        false,
    );
    let (tx, _rx) = mpsc::channel(64);
    let open = |conn: u64, tx: mpsc::Sender<ToCollector>| Cmd::CollectorOpen {
        protocol: VERSION,
        unknown_keys: Vec::new(),
        host: "desk".into(),
        conn,
        terminals: Vec::new(),
        features: HostFeatures::default(),
        place: Place::default(),
        addr: None,
        tx,
    };
    hub.send(open(1, tx.clone())).await.unwrap();
    let mut updates = hub.subscribe();
    let part = |walk: u64, part: u32, last: bool, items: Vec<Found>| Cmd::HarnessFound {
        host: "desk".into(),
        walk,
        part,
        last,
        items,
    };
    // What the store has of `desk`, by path, once every report that came is kept or
    // dropped. The reports are kept one after the other in the order they came, so
    // that is when a whole report of a second machine, sent after them, is there:
    // nothing here waits a while and hopes.
    let marks = AtomicU64::new(0);
    let kept = || async {
        let mark = marks.fetch_add(1, Ordering::Relaxed) + 1;
        let name = format!("mark-{mark}");
        let item = found_rule(At::workspace("marks"), &name, "A mark.\n");
        let whole = Cmd::HarnessFound {
            host: "laptop".into(),
            walk: mark,
            part: 0,
            last: true,
            items: vec![item],
        };
        hub.send(whole).await.unwrap();
        let marked = format!(".claude/rules/{name}.md");
        for _ in 0..4000 {
            let found = store
                .exec(|conn| found::list(conn, &Sight::everything()))
                .await
                .unwrap()
                .unwrap();
            let of = |host: &str, item: &found::FoundItem| {
                let has = |copy: &found::FoundCopy| copy.machines.iter().any(|on| on == host);
                item.copies.iter().any(has)
            };
            let laptops: Vec<&str> = found
                .iter()
                .filter(|item| of("laptop", item))
                .map(|item| item.path.as_str())
                .collect();
            if laptops == [marked.as_str()] {
                let desks = found.iter().filter(|item| of("desk", item));
                return desks.map(|item| item.path.clone()).collect::<Vec<String>>();
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the report of the second machine was never kept");
    };
    // the scopes of `desk` the panels were told of since the last look
    let mut told = move || {
        let mut scopes = Vec::new();
        while let Ok(update) = updates.try_recv() {
            if let Update::Harness { scope } = update
                && scope != Scope::workspace("marks")
            {
                scopes.push(scope);
            }
        }
        scopes
    };
    let everywhere = || found_rule(At::everywhere(), "git", "Small commits.\n");
    let acme = || found_rule(At::workspace("acme"), "money", "In cents.\n");
    let elsewhere = found_rule(
        At::workspace("elsewhere"),
        "x",
        "No workspace of the hub's.\n",
    );

    // a report in two parts: nothing is kept before the last one came, and the report
    // another machine sends meanwhile is its own
    hub.send(part(1, 0, false, vec![everywhere()]))
        .await
        .unwrap();
    assert_eq!(kept().await, [] as [&str; 0]);
    hub.send(part(1, 1, true, vec![acme(), elsewhere]))
        .await
        .unwrap();
    assert_eq!(kept().await, ["rules/git.md", ".claude/rules/money.md"]);
    assert_eq!(told(), [Scope::Everywhere, Scope::workspace("acme")]);
    // the same once more tells nothing
    hub.send(part(2, 0, true, vec![everywhere(), acme()]))
        .await
        .unwrap();
    assert_eq!(kept().await.len(), 2);
    assert_eq!(told(), []);
    // a part out of turn drops its report, and what the machine said before stays
    hub.send(part(3, 1, true, Vec::new())).await.unwrap();
    hub.send(part(4, 0, false, vec![everywhere()]))
        .await
        .unwrap();
    hub.send(part(5, 1, true, Vec::new())).await.unwrap();
    hub.send(part(6, 0, false, Vec::new())).await.unwrap();
    hub.send(part(6, 2, true, Vec::new())).await.unwrap();
    assert_eq!(kept().await.len(), 2);
    // so does a link that closes in the middle of one
    hub.send(part(7, 0, false, Vec::new())).await.unwrap();
    hub.send(Cmd::CollectorClosed {
        host: "desk".into(),
        conn: 1,
    })
    .await
    .unwrap();
    hub.send(open(2, tx)).await.unwrap();
    hub.send(part(7, 1, true, Vec::new())).await.unwrap();
    assert_eq!(kept().await.len(), 2);
    assert_eq!(told(), []);
    // and a part that weighs more than a part may: the report is let go, its last part
    // comes out of turn
    let unread = |path: &str, problem: String| Found {
        problem: Some(problem),
        count: 1,
        files: Vec::new(),
        ..found_rule(At::everywhere(), path, "")
    };
    hub.send(part(8, 0, false, vec![everywhere()]))
        .await
        .unwrap();
    let heavy = unread("heavy", "x".repeat(MAX_PART + 1));
    hub.send(part(8, 1, false, vec![heavy])).await.unwrap();
    hub.send(part(8, 2, true, Vec::new())).await.unwrap();
    assert_eq!(kept().await.len(), 2);
    assert_eq!(told(), []);
    // a part 0 starts a report anew: what an open one held is gone with it
    hub.send(part(9, 0, false, vec![everywhere()]))
        .await
        .unwrap();
    hub.send(part(10, 0, false, vec![acme()])).await.unwrap();
    hub.send(part(10, 1, true, Vec::new())).await.unwrap();
    assert_eq!(kept().await, [".claude/rules/money.md"]);
    assert_eq!(told(), [Scope::Everywhere]);
    // a whole report stands in the place of the last: what it leaves out is gone, and
    // an item that says too much of itself is left out of it
    let long = unread("long", "x".repeat(4096));
    hub.send(part(11, 0, true, vec![long, everywhere()]))
        .await
        .unwrap();
    assert_eq!(kept().await, ["rules/git.md"]);
    assert_eq!(told(), [Scope::Everywhere, Scope::workspace("acme")]);
    // a forgotten machine's go with it, and every scope is told; the other machine's stay
    hub.send(Cmd::CollectorClosed {
        host: "desk".into(),
        conn: 2,
    })
    .await
    .unwrap();
    ask(&hub, |reply| Cmd::ForgetHost {
        host: "desk".into(),
        reply,
    })
    .await
    .unwrap();
    assert_eq!(kept().await, [] as [&str; 0]);
    assert_eq!(told(), [Scope::Everywhere, Scope::workspace("acme")]);
}

#[test]
fn what_an_open_report_holds_is_bounded_whatever_a_machine_sends() {
    use super::harness_changes::{FoundParts, MAX_OPEN, MAX_PART, weight};
    use crate::harness::{
        Encoding, Found, FoundFile, MAX_FOUND_BYTES, MAX_FOUND_ITEMS, MAX_FOUND_PART, Place as At,
    };

    let unread = |path: String, link: Option<String>, problem: String| Found {
        link,
        problem: Some(problem),
        count: 1,
        files: Vec::new(),
        path,
        ..found_rule(At::everywhere(), "x", "")
    };
    let fine = |name: &str, text: &str| found_rule(At::everywhere(), name, text);
    const { assert!(MAX_OPEN <= 2 * MAX_FOUND_BYTES && MAX_PART <= 2 * MAX_FOUND_PART) };

    // An item that says too much of itself is left out when its part comes: sixty parts,
    // each under what a part may weigh and without a file, leave nothing held. (Parts
    // were put together unchecked, and only contents weighed: these were all held.)
    let huge = "x".repeat(MAX_PART / 4);
    let mut parts = FoundParts::new(1);
    for n in 0..60 {
        let short = || "not read".to_owned();
        let item = match n % 3 {
            0 => unread("rules/a.md".into(), None, huge.clone()),
            1 => unread(format!("rules/{huge}.md"), None, short()),
            _ => unread("rules/a.md".into(), Some(huge.clone()), short()),
        };
        assert!(weight(&item) > MAX_PART / 4);
        assert_eq!(parts.take(vec![item]), Ok(()), "part {n}");
        assert_eq!(parts.held(), (0, 0), "part {n}");
    }

    // a part that weighs more than a part may is not taken at all
    let mut parts = FoundParts::new(1);
    parts.take(vec![fine("git", "Small commits.\n")]).unwrap();
    let held = parts.held();
    assert_eq!(held.0, 1);
    let heavy = unread("rules/a.md".into(), None, "x".repeat(MAX_PART + 1));
    assert!(parts.take(vec![heavy]).is_err());
    // files with no name and no content weigh too
    let empty = FoundFile {
        path: String::new(),
        content: String::new(),
        encoding: Encoding::Text,
        executable: false,
    };
    let mut hollow = fine("hollow", "");
    hollow.files = vec![empty; MAX_PART / size_of::<FoundFile>() + 1];
    assert!(parts.take(vec![hollow]).is_err());
    assert_eq!(parts.held(), held);

    // items that are each fine: together no more than the bound, however many parts come
    let mut parts = FoundParts::new(1);
    let text = "y".repeat(1024 * 1024);
    for n in 0..48 {
        parts.take(vec![fine(&format!("r{n}"), &text)]).unwrap();
        let (items, weight) = parts.held();
        assert!(items <= n + 1 && weight <= MAX_OPEN, "part {n}: {weight}");
    }
    let (items, weight) = parts.held();
    assert_eq!(items, 31, "what 32 MiB hold of items a little over 1 MiB");
    assert!(weight > MAX_OPEN - 2 * 1024 * 1024);

    // and no more items than a machine reports
    let mut parts = FoundParts::new(1);
    for n in 0..5 {
        let items = (0..100).map(|m| fine(&format!("r{n}-{m}"), "x"));
        parts.take(items.collect()).unwrap();
    }
    assert_eq!(parts.held().0, MAX_FOUND_ITEMS);
}

#[tokio::test]
async fn a_shell_idle_for_too_long_is_ended_by_its_machine() {
    use crate::{
        settings::{self, Scope},
        terminal::{Doing, Shell, TerminalAsk},
    };

    const HOUR: i64 = 3_600_000;
    let shell = |id: &str, doing, timeout_mins| Shell {
        id: id.into(),
        cwd: "/w".into(),
        command: "fish".into(),
        title: None,
        session: None,
        created_at: 0,
        attached: true,
        doing,
        timeout_mins,
    };
    /// Whom a tick at `now` has ended, and for how long idle.
    async fn ended(
        hub: &Hub,
        rx: &mut mpsc::Receiver<ToCollector>,
        now: i64,
    ) -> Vec<(String, i64)> {
        hub.send(Cmd::Tick(now)).await.unwrap();
        // NOTE: an answer after the tick: what it asked for is in the channel
        hub.terminals().await.unwrap();
        let mut ended = Vec::new();
        while let Ok(message) = rx.try_recv() {
            if let ToCollector::Terminal { id, what, .. } = message {
                let TerminalAsk::Expire { idle_ms } = what else {
                    panic!("{what:?}");
                };
                ended.push((id, idle_ms));
            }
        }
        ended.sort();
        ended
    }

    let (hub, _rx, dir) = hub_on_navi("idle-shells").await;
    let (tx, mut rx) = mpsc::channel(64);
    hub.send(Cmd::CollectorOpen {
        protocol: VERSION,
        unknown_keys: Vec::new(),
        host: "navi".into(),
        conn: 2,
        terminals: Vec::new(),
        features: HostFeatures {
            terminal: true,
            ..HostFeatures::default()
        },
        place: Place::default(),
        addr: None,
        tx,
    })
    .await
    .unwrap();
    let idle = Doing::Idle { since: 0 };
    let shells = vec![
        shell("asthesetting", idle.clone(), None),
        shell("itsowntime00", idle.clone(), Some(90)),
        shell("keptforgood0", idle, Some(0)),
        shell(
            "runsacommand",
            Doing::Running {
                command: "cargo".into(),
            },
            Some(1),
        ),
        shell("oldcollector", Doing::Unknown, None),
    ];
    hub.send(Cmd::Terminals {
        host: "navi".into(),
        shells: shells.clone(),
    })
    .await
    .unwrap();

    assert_eq!(ended(&hub, &mut rx, HOUR).await, []);
    let own = ("itsowntime00".to_owned(), 90 * 60_000);
    assert_eq!(
        ended(&hub, &mut rx, 2 * HOUR).await,
        std::slice::from_ref(&own)
    );
    let default = |hours| ("asthesetting".to_owned(), hours * HOUR);
    assert_eq!(
        ended(&hub, &mut rx, 24 * HOUR).await,
        [default(24), own.clone()],
        "a day where nothing is set"
    );

    // the setting is acted on at once
    let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
    for (hours, wanted) in [(3, vec![default(3), own.clone()]), (0, vec![own.clone()])] {
        // NOTE: a write beside the hub's own is refused at once, not waited for
        written(&hub).await;
        settings::set(
            &conn,
            "terminals.idle_hours",
            &Scope::everywhere(),
            json!(hours),
            &Actor::Panel(None),
            1,
        )
        .unwrap()
        .unwrap();
        hub.settings_changed().await.unwrap();
        assert_eq!(ended(&hub, &mut rx, 30 * HOUR).await, wanted, "{hours} h");
    }

    // a machine that is away is asked nothing; its shells run on
    hub.send(Cmd::CollectorClosed {
        host: "navi".into(),
        conn: 2,
    })
    .await
    .unwrap();
    assert_eq!(ended(&hub, &mut rx, 99 * HOUR).await, []);
    assert_eq!(hub.terminals().await.unwrap()[0].shells, shells);
    let _ = std::fs::remove_dir_all(&dir);
}
