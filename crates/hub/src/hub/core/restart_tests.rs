//! A session that goes on with something changed: on another machine, on
//! another model; and one moved by hand.

use std::{collections::HashMap, path::PathBuf, time::Duration};

use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::{
    tests::{envelope, listed, next},
    *,
};
use crate::{
    model::{HostModel, LaunchState, MoveStep},
    protocol::{RESTARTS, Was},
    state::AgentEntry,
    wire::Source,
};

const SID: &str = "5e3f1c2a-0000-4000-8000-000000000001";
const COPY: &str = "7b1d9e40-0000-4000-8000-000000000002";

/// A hub with `navi` and `flat` connected, on the store under `dir`.
struct Fleet {
    hub: Hub,
    rx: HashMap<&'static str, mpsc::Receiver<ToCollector>>,
    dir: PathBuf,
}

impl Fleet {
    async fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("ccdash-restart-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self::at(dir, VERSION).await
    }

    /// `flat` speaks `theirs`.
    async fn at(dir: PathBuf, theirs: u32) -> Self {
        let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
        listed(&dir, &["p"]);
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
        let mut fleet = Self {
            hub,
            rx: HashMap::new(),
            dir,
        };
        fleet.connect("navi", 1, VERSION).await;
        fleet.connect("flat", 2, theirs).await;
        fleet
    }

    async fn connect(&mut self, host: &'static str, conn: u64, protocol: u32) {
        let (tx, rx) = mpsc::channel(256);
        self.send(Cmd::CollectorOpen {
            protocol,
            unknown_keys: Vec::new(),
            host: host.into(),
            conn,
            terminals: Vec::new(),
            features: HostFeatures::default(),
            place: Place::default(),
            addr: None,
            tx,
        })
        .await;
        self.rx.insert(host, rx);
    }

    async fn send(&self, cmd: Cmd) {
        self.hub.send(cmd).await.unwrap();
    }

    async fn hook(&self, host: &str, launch: Option<&str>, id: &str, more: Value) {
        let mut payload = json!({ "session_id": id, "cwd": "/w" });
        for (key, value) in more.as_object().unwrap() {
            payload[key] = value.clone();
        }
        let env = envelope(Source::Hook, launch, payload);
        self.send(Cmd::Input(host.into(), Input::Envelope(env)))
            .await;
        // NOTE: the hooks' clock counts milliseconds
        tokio::time::sleep(Duration::from_millis(3)).await;
    }

    async fn poll(&self, host: &str, entries: Vec<AgentEntry>) {
        let input = Input::Agents(entries, now_ms(), Vec::new());
        self.send(Cmd::Input(host.into(), input)).await;
    }

    /// The same once its hooks have been quiet for long: a poll then
    /// decides what the session does.
    async fn late_poll(&self, host: &str, entries: Vec<AgentEntry>) {
        let input = Input::Agents(entries, now_ms() + 60_000, Vec::new());
        self.send(Cmd::Input(host.into(), input)).await;
    }

    /// A background session on `host` that answered its prompt.
    async fn session(&self, host: &str, kind: &str) {
        let hooks = [
            json!({ "hook_event_name": "SessionStart", "source": "startup", "model": "claude-opus-5-6" }),
            json!({ "hook_event_name": "UserPromptSubmit", "prompt": "Fix the parser" }),
            json!({ "hook_event_name": "Stop", "last_assistant_message": "Fixed." }),
        ];
        for hook in hooks {
            self.hook(host, None, SID, hook).await;
        }
        self.poll(host, vec![job(kind, Some(std::process::id()), "done")])
            .await;
        self.hub.rename(SID, "Parser work").await.unwrap().unwrap();
    }

    async fn now(&self) -> Session {
        self.hub.resolve(SID).await.unwrap().unwrap()
    }

    async fn next(&mut self, host: &str, want: impl Fn(&ToCollector) -> bool) -> ToCollector {
        next(self.rx.get_mut(host).unwrap(), want).await
    }

    /// What was sent to `host` and not looked at yet.
    fn rest(&mut self, host: &str) -> Vec<ToCollector> {
        let rx = self.rx.get_mut(host).unwrap();
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    async fn stopped(&self, host: &str, error: Option<&str>) {
        self.send(Cmd::Stopped {
            host: host.into(),
            session: SID.into(),
            error: error.map(str::to_owned),
        })
        .await;
    }

    async fn settled(&mut self, host: &str, behind: &[&str]) {
        let msg = self
            .next(host, |m| matches!(m, ToCollector::Settle { .. }))
            .await;
        let ToCollector::Settle { launch } = msg else {
            unreachable!()
        };
        self.send(Cmd::Settled {
            host: host.into(),
            launch,
            behind: behind.iter().map(|s| (*s).to_owned()).collect(),
        })
        .await;
    }

    /// The events of the session's chat, by kind, from the store.
    async fn events(&self, kinds: &[&str]) -> Vec<(String, Value)> {
        // NOTE: the store's writer has its own thread
        tokio::time::sleep(Duration::from_millis(80)).await;
        let conn = rusqlite::Connection::open(self.dir.join("t.db")).unwrap();
        let mut stmt = conn
            .prepare("SELECT kind, data FROM events WHERE session = ?1 ORDER BY ts, rowid")
            .unwrap();
        stmt.query_map([SID], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .filter(|(kind, _)| kinds.contains(&kind.as_str()))
        .map(|(kind, data)| (kind, serde_json::from_str(&data).unwrap()))
        .collect()
    }

    fn row(&self) -> (String, Option<i64>) {
        rusqlite::Connection::open(self.dir.join("t.db"))
            .unwrap()
            .query_row(
                "SELECT host, ended_at FROM sessions WHERE id = ?1",
                [SID],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    }

    /// Asks for the session to go on on `host` with what `change` picks.
    async fn restart(
        &self,
        host: &str,
        change: impl FnOnce(&mut LaunchReq),
    ) -> Result<Launch, String> {
        let s = self.now().await;
        let mut req = LaunchReq {
            host: host.into(),
            workspace: "w".into(),
            project: None,
            cwd: "/w".into(),
            prompt: String::new(),
            model: None,
            permission_mode: None,
            effort: None,
            resume: Some(SID.into()),
            resumed: Some(Box::new(s)),
            restart: true,
            issue: None,
            private: false,
        };
        change(&mut req);
        self.hub.launch(req).await.unwrap()
    }
}

impl Drop for Fleet {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn job(kind: &str, pid: Option<u32>, state: &str) -> AgentEntry {
    AgentEntry {
        session_id: SID.into(),
        id: Some(SID[..8].into()),
        pid,
        cwd: Some("/w".into()),
        kind: Some(kind.into()),
        state: Some(state.into()),
        ..AgentEntry::default()
    }
}

fn resumed() -> Value {
    json!({ "hook_event_name": "SessionStart", "source": "resume" })
}

#[tokio::test]
async fn a_session_moves_to_another_machine_and_stays_one_conversation() {
    let mut fleet = Fleet::new("move").await;
    fleet.session("navi", "background").await;
    let before = fleet.now().await;
    assert_eq!(before.activity, Activity::YourTurn);
    assert_eq!(before.started_in.as_deref(), Some("/w"));

    let launch = fleet.restart("flat", |_| {}).await.unwrap();
    let moving = fleet.now().await.moving.unwrap();
    assert_eq!(
        (moving.to.as_str(), moving.step),
        ("flat", MoveStep::Stopping)
    );
    // one at a time, and nothing is asked of it meanwhile
    let twice = fleet.restart("flat", |_| {}).await.unwrap_err();
    assert!(twice.contains("on its way"), "{twice}");
    let reply = fleet.hub.reply(SID, "and now?").await.unwrap().unwrap_err();
    assert!(reply.contains("on its way"), "{reply}");

    fleet
        .next("navi", |m| matches!(m, ToCollector::Stop { .. }))
        .await;
    // its process says goodbye, Claude Code calls the job stopped: it is no end
    fleet
        .hook(
            "navi",
            None,
            SID,
            json!({ "hook_event_name": "SessionEnd" }),
        )
        .await;
    fleet
        .poll("navi", vec![job("background", None, "stopped")])
        .await;
    assert_ne!(fleet.now().await.activity, Activity::Gone);
    fleet.stopped("navi", None).await;
    let s = fleet.now().await;
    assert_eq!(s.moving.unwrap().step, MoveStep::Syncing);
    assert!(
        !fleet
            .rest("flat")
            .iter()
            .any(|m| matches!(m, ToCollector::Launch { .. })),
        "its files first"
    );
    fleet.settled("navi", &["w/p"]).await;
    fleet.settled("flat", &["w/p"]).await;

    let start = fleet
        .next("flat", |m| matches!(m, ToCollector::Launch { .. }))
        .await;
    let ToCollector::Launch {
        launch: started,
        resume,
        name,
        was,
        prompt,
        model,
        ..
    } = start
    else {
        unreachable!()
    };
    assert_eq!(started, launch.id);
    assert_eq!(resume.as_deref(), Some(SID));
    assert_eq!(name.as_deref(), Some("Parser work"));
    assert_eq!(was.model.as_deref(), Some("claude-opus-5-6"));
    assert_eq!((prompt.as_str(), model), ("", None));
    assert_eq!(fleet.now().await.moving.unwrap().step, MoveStep::Starting);

    fleet.hook("flat", Some(&launch.id), SID, resumed()).await;
    let there = fleet.now().await;
    assert_eq!(there.host, "flat");
    assert_eq!(there.moving, None);
    assert_eq!(
        (there.activity, there.activity_since),
        (before.activity, before.activity_since),
        "it still waits on you, for as long as before"
    );
    assert_eq!(there.prompt, before.prompt);
    assert_eq!(there.reply, before.reply);
    assert_eq!(there.title.as_deref(), Some("Parser work"));
    let done = fleet.hub.launch_of(&launch.id).await.unwrap().unwrap();
    assert_eq!(
        done.state,
        LaunchState::Started {
            session: SID.into()
        }
    );
    fleet
        .next(
            "navi",
            |m| matches!(m, ToCollector::Left { session } if session == SID),
        )
        .await;

    // the chat has the seam, and no end; the session is flat's now
    let events = fleet.events(&["moved", "end", "prompt"]).await;
    let kinds: Vec<&str> = events.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(kinds, ["prompt", "moved"], "{events:?}");
    let moved = &events[1].1;
    assert_eq!(
        (&moved["from"], &moved["to"]),
        (&json!("navi"), &json!("flat"))
    );
    assert_eq!(moved["behind"], json!(["w/p"]));
    assert_eq!(moved["model"], Value::Null, "nothing was picked");
    assert_eq!(fleet.row(), ("flat".into(), None));

    // what navi's Claude Code still lists of it changes nothing, also for a new hub
    for state in ["done", "blocked"] {
        fleet
            .poll("navi", vec![job("background", None, state)])
            .await;
        assert_eq!(fleet.now().await.host, "flat");
    }
    fleet
        .poll("flat", vec![job("background", None, "done")])
        .await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    let again = Fleet::at(fleet.dir.clone(), VERSION).await;
    again
        .poll("navi", vec![job("background", None, "blocked")])
        .await;
    assert!(again.hub.resolve(SID).await.unwrap().is_none());
    again
        .poll("flat", vec![job("background", None, "done")])
        .await;
    assert_eq!(again.now().await.host, "flat");

    // over on flat, it is over, whatever navi still lists
    fleet
        .hook(
            "flat",
            None,
            SID,
            json!({ "hook_event_name": "SessionEnd" }),
        )
        .await;
    fleet
        .late_poll("flat", vec![job("background", None, "stopped")])
        .await;
    fleet
        .late_poll("navi", vec![job("background", None, "blocked")])
        .await;
    let over = fleet.now().await;
    assert_eq!(
        (over.host.as_str(), over.activity),
        ("flat", Activity::Gone)
    );
}

#[tokio::test]
async fn a_session_moved_by_hand_comes_back_as_it_was_left() {
    let mut fleet = Fleet::new("by-hand").await;
    fleet.session("navi", "background").await;
    // stopped on navi and resumed on flat, both in a terminal
    fleet
        .hook(
            "navi",
            None,
            SID,
            json!({ "hook_event_name": "SessionEnd" }),
        )
        .await;
    fleet
        .poll("navi", vec![job("background", None, "done")])
        .await;
    assert!(fleet.now().await.asleep);
    fleet.hook("flat", None, SID, resumed()).await;
    assert_eq!(
        super::tests::guard(&fleet.hub, fleet.rx.get_mut("flat").unwrap(), "flat", SID).await,
        None,
        "a sleeping session holds no other machine back"
    );
    for hook in [
        json!({ "hook_event_name": "UserPromptSubmit", "prompt": "On flat" }),
        json!({ "hook_event_name": "Stop", "last_assistant_message": "Done on flat." }),
        json!({ "hook_event_name": "SessionEnd" }),
    ] {
        fleet.hook("flat", None, SID, hook).await;
    }
    tokio::time::sleep(Duration::from_millis(80)).await;
    fleet.hook("navi", None, SID, resumed()).await;
    let back = fleet.now().await;
    assert_eq!(back.host, "navi");
    assert_eq!(back.prompt.unwrap().text, "On flat");
    assert_eq!(back.reply.unwrap().text, "Done on flat.");
    let events = fleet.events(&["moved"]).await;
    let ways: Vec<(&Value, &Value)> = events.iter().map(|(_, d)| (&d["from"], &d["to"])).collect();
    assert_eq!(
        ways,
        [
            (&json!("navi"), &json!("flat")),
            (&json!("flat"), &json!("navi"))
        ]
    );
    assert_eq!(fleet.row(), ("navi".into(), None));
}

#[tokio::test]
async fn what_the_old_machine_still_lists_does_not_bring_the_session_back() {
    let fleet = Fleet::new("left-behind").await;
    fleet.session("navi", "background").await;
    // over on navi, which goes on knowing it, then resumed on flat
    fleet
        .poll("navi", vec![job("background", None, "stopped")])
        .await;
    assert_eq!(fleet.now().await.activity, Activity::Gone);
    fleet.hook("flat", None, SID, resumed()).await;
    assert_eq!(fleet.now().await.host, "flat");

    let listed = AgentEntry {
        branch: Some("old".into()),
        ..job("background", None, "blocked")
    };
    fleet.late_poll("navi", vec![listed]).await;
    let s = fleet.now().await;
    assert_eq!((s.host.as_str(), s.branch), ("flat", None));
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(fleet.row(), ("flat".into(), None));
}

#[tokio::test]
async fn a_prompt_the_guard_turned_away_is_not_in_the_chat() {
    let fleet = Fleet::new("turned-away").await;
    fleet.session("navi", "background").await;
    let prompt = |text: &str| json!({ "hook_event_name": "UserPromptSubmit", "prompt": text });
    fleet.hook("flat", None, SID, resumed()).await;
    fleet.hook("flat", None, SID, prompt("Not here")).await;
    let s = fleet.now().await;
    assert_eq!((s.host.as_str(), s.activity), ("navi", Activity::YourTurn));
    let events = fleet.events(&["prompt", "moved"]).await;
    assert_eq!(events.len(), 1, "{events:?}");

    // once navi lets go of it, the same prompt runs
    fleet
        .hook(
            "navi",
            None,
            SID,
            json!({ "hook_event_name": "SessionEnd" }),
        )
        .await;
    fleet.hook("flat", None, SID, prompt("Here")).await;
    let s = fleet.now().await;
    assert_eq!((s.host.as_str(), s.activity), ("flat", Activity::Working));
    let kinds: Vec<String> = fleet
        .events(&["prompt", "moved"])
        .await
        .into_iter()
        .map(|(kind, _)| kind)
        .collect();
    assert_eq!(kinds, ["prompt", "moved", "prompt"]);
}

#[tokio::test]
async fn another_model_is_the_same_restart_on_the_same_machine() {
    let mut fleet = Fleet::new("switch").await;
    fleet.session("navi", "background").await;
    fleet
        .send(Cmd::Models {
            host: "navi".into(),
            models: vec![HostModel {
                value: "haiku".into(),
                resolved: Some("claude-haiku-5-5".into()),
                label: "Haiku 5.5".into(),
                description: String::new(),
                efforts: Vec::new(),
            }],
        })
        .await;
    let launch = fleet
        .restart("navi", |req| {
            req.model = Some("haiku".into());
            req.prompt = "Go on".into();
        })
        .await
        .unwrap();
    fleet
        .next("navi", |m| matches!(m, ToCollector::Stop { .. }))
        .await;
    fleet.stopped("navi", None).await;
    let start = fleet
        .next("navi", |m| {
            assert!(!matches!(m, ToCollector::Settle { .. }), "nothing travels");
            matches!(m, ToCollector::Launch { .. })
        })
        .await;
    assert!(matches!(
        start,
        ToCollector::Launch { model: Some(ref m), ref prompt, .. } if m == "haiku" && prompt == "Go on"
    ));
    // the id `claude --bg` prints names the stopped session until the new process speaks
    fleet
        .send(Cmd::Launched {
            host: "navi".into(),
            launch: launch.id.clone(),
            session: Some(SID[..8].into()),
            error: None,
        })
        .await;
    fleet.poll("navi", Vec::new()).await;
    fleet.poll("navi", Vec::new()).await;
    let s = fleet.now().await;
    assert_eq!(s.moving.unwrap().step, MoveStep::Starting);
    let pending = fleet.hub.launch_of(&launch.id).await.unwrap().unwrap();
    assert_eq!(pending.state, LaunchState::Pending);

    fleet.hook("navi", Some(&launch.id), SID, resumed()).await;
    let s = fleet.now().await;
    assert_eq!((s.moving, s.asleep), (None, false));
    assert_eq!(s.model.as_deref(), Some("Haiku 5.5"));
    assert_eq!(s.model_id.as_deref(), Some("claude-haiku-5-5"));
    let events = fleet.events(&["moved", "end", "continues"]).await;
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].1["from"], events[0].1["to"]);
    assert_eq!(events[0].1["model"], "Haiku 5.5");
    assert!(
        !fleet
            .rest("navi")
            .iter()
            .any(|m| matches!(m, ToCollector::Left { .. })),
        "it did not leave"
    );
}

#[tokio::test]
async fn a_failed_restart_leaves_the_session_where_it_was() {
    let mut fleet = Fleet::new("failed").await;
    fleet.session("navi", "background").await;
    // the stop fails: nothing changed, it runs on
    let launch = fleet.restart("flat", |_| {}).await.unwrap();
    fleet.stopped("navi", Some("claude stop: no")).await;
    let s = fleet.now().await;
    assert_eq!((s.moving, s.asleep, s.waiting_for), (None, false, None));
    let failed = fleet.hub.launch_of(&launch.id).await.unwrap().unwrap();
    assert!(
        matches!(&failed.state, LaunchState::Failed { error } if error.contains("nothing changed")),
        "{failed:?}"
    );

    // the start on flat fails: asleep on navi, which says why and wakes it
    let launch = fleet.restart("flat", |_| {}).await.unwrap();
    fleet.stopped("navi", None).await;
    fleet.settled("navi", &[]).await;
    fleet.settled("flat", &[]).await;
    fleet
        .send(Cmd::Launched {
            host: "flat".into(),
            launch: launch.id.clone(),
            session: None,
            error: Some("claude is not installed".into()),
        })
        .await;
    let s = fleet.now().await;
    assert_eq!(
        (s.host.as_str(), s.asleep, &s.moving),
        ("navi", true, &None)
    );
    assert_eq!(s.activity, Activity::YourTurn);
    assert_eq!(
        s.waiting_for.as_deref(),
        Some("error: moving it to flat failed: claude is not installed")
    );
    fleet
        .hub
        .reply(SID, "Go on here then")
        .await
        .unwrap()
        .unwrap();
    let woken = fleet
        .next("navi", |m| matches!(m, ToCollector::Launch { .. }))
        .await;
    assert!(matches!(
        woken,
        ToCollector::Launch { ref resume, name: None, .. } if resume.as_deref() == Some(SID)
    ));
    assert!(fleet.events(&["end", "moved"]).await.is_empty());
}

#[tokio::test]
async fn what_cannot_be_restarted_is_refused_before_anything_is_stopped() {
    let mut fleet = Fleet::new("refused").await;
    fleet.session("navi", "interactive").await;
    let own = fleet
        .restart("navi", |req| req.model = Some("haiku".into()))
        .await
        .unwrap_err();
    assert!(own.contains("in its terminal"), "{own}");
    fleet.connect("flat", 3, RESTARTS - 1).await;
    let old = fleet.restart("flat", |_| {}).await.unwrap_err();
    assert!(old.contains("too old"), "{old}");
    fleet.connect("flat", 4, VERSION).await;
    fleet
        .send(Cmd::CollectorClosed {
            host: "navi".into(),
            conn: 1,
        })
        .await;
    let away = fleet.restart("flat", |_| {}).await.unwrap_err();
    assert!(away.contains("navi is not connected"), "{away}");
    assert!(
        !fleet
            .rest("navi")
            .iter()
            .any(|m| matches!(m, ToCollector::Stop { .. }))
    );
    // forgotten there, it goes on on flat; one that sleeps needs no stop at all
    fleet.connect("navi", 5, VERSION).await;
    fleet
        .poll("navi", vec![job("background", None, "done")])
        .await;
    fleet
        .send(Cmd::CollectorClosed {
            host: "navi".into(),
            conn: 5,
        })
        .await;
    assert!(fleet.now().await.asleep);
    fleet.restart("flat", |_| {}).await.unwrap();
    fleet.settled("flat", &[]).await;
    fleet
        .next("flat", |m| matches!(m, ToCollector::Launch { .. }))
        .await;
}

#[tokio::test]
async fn a_restart_that_came_back_as_a_copy_goes_on_as_one() {
    let mut fleet = Fleet::new("copy").await;
    fleet.session("navi", "background").await;
    let launch = fleet
        .restart("navi", |req| req.effort = Some("low".into()))
        .await
        .unwrap();
    fleet.stopped("navi", None).await;
    fleet
        .next("navi", |m| {
            matches!(
                m,
                ToCollector::Launch {
                    was: Was { model: Some(_), .. },
                    ..
                }
            )
        })
        .await;
    fleet.hook("navi", Some(&launch.id), COPY, resumed()).await;
    let old = fleet.now().await;
    assert_eq!((old.activity, &old.moving), (Activity::Gone, &None));
    assert_eq!(old.continued_as.as_deref(), Some(COPY));
    let copy = fleet.hub.resolve(COPY).await.unwrap().unwrap();
    assert_eq!(copy.continues.as_deref(), Some(SID));
    assert_eq!(copy.title.as_deref(), Some("Parser work"));
}
