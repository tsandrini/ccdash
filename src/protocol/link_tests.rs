//! The link between a hub and a collector of different protocol numbers:
//! the daemon's own code on one end (the hub's `collect::link` behind a
//! real socket, the collector's `link::run`), a scripted peer on the other
//! that replays the recorded messages of the number before (`recorded`)
//! or plays one a number ahead, with messages, calls, values and fields
//! this build has never heard of.

use std::{collections::BTreeMap, net::SocketAddr, sync::Arc, time::Duration};

use axum::{Router, extract::ws::WebSocketUpgrade, routing::get};
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use serde_json::{Value, json};
use tokio::{
    net::TcpListener,
    sync::{Notify, mpsc, watch},
};
use tokio_tungstenite::tungstenite::{self, Message};

use super::{
    MIN_COLLECTOR, MIN_HUB, ToCollector, ToHub, VERSION, collector_refused,
    recorded::{TO_COLLECTOR, TO_HUB, lines, recorded},
};
use crate::{
    collector::{
        LocalCmd,
        link::{self, Link},
        queue::Queue,
    },
    config::HubLink,
    fsx::Scratch,
    harness,
    hub::{collect, core::Hub},
    model::{HostFeatures, HostStatus},
    store::Store,
    workspace::{Place, Workspaces},
    worktrees::WorktreeAsk,
};

const PATIENCE: Duration = Duration::from_secs(10);
/// The worktree the recorded collector reports.
const WORKTREE: &str = "/home/demo/code/acme/storefront/.claude/worktrees/cart-badge";

fn scratch(name: &str) -> Scratch {
    Scratch::new(&format!("ccdash-link-{name}"))
}

/// The newest number recorded below the current one, when there is one.
fn before(direction: &str) -> Option<u32> {
    recorded(direction).into_iter().rfind(|n| *n < VERSION)
}

async fn say<S>(peer: &mut S, text: impl ToString)
where
    S: Sink<Message> + Unpin,
    S::Error: std::fmt::Debug,
{
    peer.send(Message::Text(text.to_string().into()))
        .await
        .unwrap();
}

/// The next text frame; none once the peer closed the link.
async fn text<S>(peer: &mut S) -> Option<String>
where
    S: Stream<Item = Result<Message, tungstenite::Error>> + Unpin,
{
    loop {
        let frame = tokio::time::timeout(PATIENCE, peer.next())
            .await
            .expect("no frame");
        match frame {
            Some(Ok(Message::Text(text))) => return Some(text.to_string()),
            Some(Ok(Message::Close(_)) | Err(_)) | None => return None,
            Some(Ok(_)) => {}
        }
    }
}

/// Reads on to the first message that `wanted` takes.
async fn until<S>(peer: &mut S, wanted: impl Fn(&Value) -> bool) -> Value
where
    S: Stream<Item = Result<Message, tungstenite::Error>> + Unpin,
{
    loop {
        let text = text(peer).await.expect("the link closed");
        let value: Value = serde_json::from_str(&text).expect("a message");
        if wanted(&value) {
            return value;
        }
    }
}

/// A hub of this build behind a real socket, serving collectors from
/// protocol `min` on; `rig` is the machine every link is taken for.
struct TestHub {
    hub: Hub,
    /// The hub's store, to seed and to look into.
    store: Store,
    addr: SocketAddr,
    _changed: watch::Sender<u64>,
    _dir: Scratch,
}

impl TestHub {
    async fn start(name: &str, min: u32) -> Self {
        Self::with(name, min, Workspaces::default()).await
    }

    /// The same, of a hub that has `workspaces`.
    async fn with(name: &str, min: u32, workspaces: Workspaces) -> Self {
        let dir = scratch(name);
        let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
        let names = workspaces.names();
        let made = store.exec(move |conn| {
            for name in &names {
                ccdash_data::hub::workspaces::reserve(conn, name, 1).unwrap();
            }
        });
        made.await.unwrap();
        let hub = Hub::spawn(
            "hub".into(),
            "http://hub".into(),
            workspaces,
            store.clone(),
            None,
            0,
            None,
            BTreeMap::new(),
            false,
        );
        let (tx, changed) = watch::channel(0);
        let serving = hub.clone();
        let app = Router::new().route(
            "/collect",
            get(move |ws: WebSocketUpgrade| {
                let (hub, changed) = (serving.clone(), changed.clone());
                async move {
                    ws.on_upgrade(move |socket| async move {
                        let _ = collect::link(socket, "rig".into(), None, hub, changed, min).await;
                    })
                }
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self {
            hub,
            store,
            addr,
            _changed: tx,
            _dir: dir,
        }
    }

    async fn dial(
        &self,
    ) -> impl Stream<Item = Result<Message, tungstenite::Error>>
    + Sink<Message, Error = tungstenite::Error>
    + Unpin {
        let url = format!("ws://{}/collect", self.addr);
        tokio_tungstenite::connect_async(url).await.unwrap().0
    }

    /// What the hub shows of `rig`.
    async fn rig(&self) -> HostStatus {
        let hosts = self.hub.snapshot().await.unwrap().hosts;
        hosts.into_iter().find(|h| h.name == "rig").expect("no rig")
    }
}

/// A collector's link of this build, working with hubs from protocol
/// `min_hub` on, and what it hands to the collector.
struct TestCollector {
    tx: mpsc::UnboundedSender<ToHub>,
    local: mpsc::Receiver<LocalCmd>,
    _dir: Scratch,
}

impl TestCollector {
    fn start(name: &str, hub: SocketAddr, min_hub: u32) -> Self {
        let dir = scratch(name);
        std::fs::write(dir.join("token"), "rig\n").unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        let (local_tx, local) = mpsc::channel(1024);
        tokio::spawn(link::run(
            Link {
                cfg: HubLink {
                    url: format!("ws://{hub}/collect"),
                    token_file: Some(dir.join("token")),
                },
                host: "rig".into(),
                terminals: Vec::new(),
                features: HostFeatures::default(),
                place: Place::default(),
                unknown_keys: vec!["hub.tokn".into()],
                min_hub,
                queue: Queue::open(dir.join("outbox.jsonl"), 1 << 20),
                resumed: Arc::new(Notify::new()),
            },
            rx,
            local_tx,
        ));
        Self {
            tx,
            local,
            _dir: dir,
        }
    }

    /// The next thing of the link's for the collector: a message of the
    /// hub's, or the link coming up or going down.
    async fn next(&mut self) -> LocalCmd {
        tokio::time::timeout(PATIENCE, self.local.recv())
            .await
            .expect("nothing from the link")
            .expect("the link is gone")
    }

    /// The next message of the hub's that the link passes on.
    async fn taken(&mut self) -> ToCollector {
        loop {
            match self.next().await {
                LocalCmd::FromHub(msg) => return *msg,
                LocalCmd::LinkDown => panic!("the link went down"),
                _ => {}
            }
        }
    }
}

#[tokio::test]
async fn a_hub_serves_the_recorded_collector_of_the_number_before() {
    let Some(n) = before(TO_HUB) else { return };
    let hub = TestHub::start("hub-before", n).await;
    let mut collector = hub.dial().await;
    let sent = lines(n, TO_HUB);
    say(&mut collector, &sent[0]).await;
    let welcome: Value = serde_json::from_str(&text(&mut collector).await.unwrap()).unwrap();
    assert_eq!(
        (&welcome["type"], &welcome["v"]),
        (&json!("welcome"), &json!(VERSION))
    );
    for line in sent[1..]
        .iter()
        .filter(|line| !line.contains(r#""type":"hello""#))
    {
        say(&mut collector, line).await;
    }
    // NOTE: frames are taken in order: an answer to the last one says the link took them all
    say(
        &mut collector,
        r#"{"type":"call","id":4242,"call":{"call":"guard","who":{}}}"#,
    )
    .await;
    until(&mut collector, |m| m["type"] == "result" && m["id"] == 4242).await;
    let rig = hub.rig().await;
    assert!(rig.connected && rig.refused.is_none(), "{rig:?}");
    assert_eq!(rig.protocol, Some(n));
    assert!(rig.features.worktrees && rig.features.attachments);
    // what it reported arrived: its sessions and its worktree
    let snapshot = hub.hub.snapshot().await.unwrap();
    assert!(snapshot.sessions.iter().any(|s| s.host == "rig"));
    let asked = hub
        .hub
        .worktree_ask("rig", "/nowhere", WorktreeAsk::Summary);
    assert!(asked.await.unwrap().unwrap_err().contains("no worktree at"));
}

/// The entries of the harness as the store keeps them, row by row, with
/// every content a version names: what only a caller of the API changes.
/// Without the drafts of sessions and machines, which decide nothing: they
/// are taken out in a transaction that is not kept, with their lines in the
/// log and the time they put on their entry.
fn harness_as_kept(conn: &rusqlite::Connection) -> Vec<String> {
    let mut kept = Vec::new();
    let conn = conn.unchecked_transaction().unwrap();
    let not_the_owner = "(SELECT id FROM actors WHERE kind IN ('session', 'machine'))";
    let outside = format!("created_by_id IN {not_the_owner} AND state = 'draft'");
    conn.execute_batch(&format!(
        "DELETE FROM harness_log WHERE what = 'draft' AND by_id IN {not_the_owner}
            AND (entry, version) IN (SELECT entry, version FROM harness_versions WHERE {outside});
        DELETE FROM harness_files WHERE (entry, version) IN
            (SELECT entry, version FROM harness_versions WHERE {outside});
        DELETE FROM harness_versions WHERE {outside};
        UPDATE harness_entries SET updated_at = 0;"
    ))
    .unwrap();
    for (table, order) in [
        ("harness_entries", "id"),
        ("harness_versions", "entry, version"),
        ("harness_files", "entry, version, path"),
        ("harness_log", "id"),
        ("harness_contents", "digest"),
    ] {
        let named = match table {
            "harness_contents" => "WHERE digest IN (SELECT digest FROM harness_files)",
            _ => "",
        };
        let sql = format!("SELECT * FROM {table} {named} ORDER BY {order}");
        let mut stmt = conn.prepare(&sql).unwrap();
        let columns = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let values: Vec<String> = (0..columns)
                .map(|at| format!("{:?}", row.get_ref(at).unwrap()))
                .collect();
            kept.push(format!("{table}: {}", values.join(" | ")));
        }
    }
    kept
}

#[tokio::test]
async fn nothing_a_collector_sends_decides_a_version_of_the_harness() {
    let workspaces = Workspaces::new(&["/acme".into()], "/home");
    let hub = TestHub::with("hub-harness", MIN_COLLECTOR, workspaces).await;
    // an instruction with a published version and a draft that waits, and a removed one
    let seeded = hub.store.exec(|conn| {
        let all = crate::visibility::Sight::everything();
        let owner = harness::Origin::panel(Some(1), "owner");
        let new = |name: &str| harness::NewEntry {
            kind: harness::Kind::Instruction,
            scope: harness::Scope::workspace("acme"),
            name: name.into(),
            files: vec![harness::File::text(&format!("{name}.md"), "Published.\n")],
            note: "first".into(),
            origin: owner.clone(),
        };
        let bounds = harness::Bounds::HUB;
        let made = harness::create(conn, &new("errors"), &bounds, &all, 10);
        let id = made.unwrap().unwrap().entry.id;
        let how = harness::Publish::default();
        harness::publish(conn, id, 1, how, &owner, &all, 20)
            .unwrap()
            .unwrap();
        let draft = harness::Draft {
            base: Some(1),
            files: vec![harness::File::text("errors.md", "A draft that waits.\n")],
            note: "second".into(),
            origin: owner.clone(),
        };
        harness::draft(conn, id, &draft, &bounds, &all, 30)
            .unwrap()
            .unwrap();
        let old = harness::create(conn, &new("old"), &bounds, &all, 40);
        let old = old.unwrap().unwrap().entry.id;
        harness::remove(conn, old, &owner, &all, 50)
            .unwrap()
            .unwrap();
        harness_as_kept(conn)
    });
    let seeded = seeded.await.unwrap();
    assert_eq!(seeded.len(), 2 + 3 + 3 + 5 + 2, "{seeded:#?}");

    let mut collector = hub.dial().await;
    let sent = lines(VERSION, TO_HUB);
    say(&mut collector, &sent[0]).await;
    until(&mut collector, |m| m["type"] == "welcome").await;
    // every message a collector has, as this build's are recorded: among them a change of the
    // published version, and a session's proposal
    for line in sent[1..]
        .iter()
        .filter(|line| !line.contains(r#""type":"hello""#))
    {
        say(&mut collector, line).await;
    }
    // and what it found, said in every way to be the entry's: the draft's text and the
    // removed entry's on disk, a path out of its root, and fields no report has
    let found = |walk: u64, items: Value| {
        json!({
            "type": "harness_found", "walk": walk, "part": 0, "last": true, "items": items,
            "host": "desk", "entry": 1, "version": 2, "publish": true, "state": "published",
        })
    };
    let rule = |name: &str, text: &str| {
        json!({
            "place": { "workspace": "acme" }, "kind": "rule",
            "path": format!(".claude/rules/{name}.md"),
            "files": [{ "path": format!("{name}.md"), "content": text }],
            "entry": 1, "version": 2, "state": "published", "publish": true, "reject": 2,
            "remove": true, "origin": { "kind": "panel", "token": 1 },
        })
    };
    let mut climbing = rule("x", "x\n");
    climbing["path"] = json!(".claude/rules/../../../../etc/cron.d/job.md");
    say(
        &mut collector,
        found(
            8,
            json!([
                rule("errors", "A draft that waits.\n"),
                rule("old", "Published.\n"),
                rule("new", "Nothing of the hub's yet.\n"),
                climbing,
            ]),
        ),
    )
    .await;
    // NOTE: frames are taken in order: an answer to the last one says the link took them all
    say(
        &mut collector,
        r#"{"type":"call","id":4242,"call":{"call":"guard","who":{}}}"#,
    )
    .await;
    until(&mut collector, |m| m["type"] == "result" && m["id"] == 4242).await;
    // the last report is kept: as the link's machine's, three of its four items
    let mut found = Vec::new();
    for _ in 0..500 {
        let listed = hub.store.exec(|conn| {
            let all = crate::visibility::Sight::everything();
            harness::found::list(conn, &all)
        });
        found = listed.await.unwrap().unwrap();
        if found.len() == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let paths: Vec<&str> = found.iter().map(|item| item.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            ".claude/rules/errors.md",
            ".claude/rules/new.md",
            ".claude/rules/old.md"
        ]
    );
    for item in &found {
        assert_eq!(item.copies[0].machines, ["rig"], "{}", item.path);
    }
    // it stands to the entries, and that is all it does
    use harness::found::Standing;
    let standing: Vec<&Standing> = found.iter().map(|item| &item.copies[0].standing).collect();
    assert!(
        matches!(standing[0], Standing::Waiting { version: 2, .. }),
        "{standing:?}"
    );
    assert_eq!(standing[1..], [&Standing::Absent, &Standing::Absent]);
    // the change of the published file waits as the machine's draft, and that is all of it
    let mut proposed = Vec::new();
    for _ in 0..500 {
        let listed = hub.store.exec(|conn| harness::machines::proposed(conn));
        proposed = listed.await.unwrap().unwrap();
        if !proposed.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let from: Vec<harness::OriginKind> = proposed.iter().map(|one| one.origin.kind).collect();
    assert!(from.contains(&harness::OriginKind::Machine), "{proposed:?}");
    let kept = hub.store.exec(|conn| harness_as_kept(conn)).await.unwrap();
    assert_eq!(kept, seeded);
}

/// The whole way of a proposal: a session's call makes a draft that no
/// machine is told of; published, the machine is told, is given the files
/// it asks for and says that they are written, and the session hears of it
/// with its next prompt.
#[tokio::test]
async fn a_session_proposes_and_the_machine_is_told_once_it_is_published() {
    const SESSION: &str = "9136f50c-95ce-4cab-a11e-d74b0204e781";
    const DIR: &str = "/home/demo/code/acme/storefront";
    let workspaces = Workspaces::new(&["/home/demo/code/acme".into()], "/home/demo");
    let hub = TestHub::with("hub-propose", MIN_COLLECTOR, workspaces).await;
    let mut collector = hub.dial().await;
    let sent = lines(VERSION, TO_HUB);
    let started = sent.iter().find(|line| line.contains("SessionStart"));
    say(&mut collector, &sent[0]).await;
    say(&mut collector, started.unwrap()).await;
    let first = until(&mut collector, |m| m["type"] == "harness_wanted").await;
    assert_eq!(
        (&first["entries"], &first["gone"]),
        (&json!([]), &json!([]))
    );

    let who = json!({ "session": SESSION, "pid": 3283807, "cwd": DIR });
    let text = "Write amounts in cents.\n";
    let propose = |id: u64, files: Value| {
        json!({ "type": "call", "id": id, "call": { "call": "harness_propose", "who": who,
            "proposal": { "kind": "instruction", "name": "money", "everywhere": false,
                "why": "the totals were off by one", "files": files } } })
    };
    say(&mut collector, propose(1, json!([{ "content": text }]))).await;
    let answer = until(&mut collector, |m| m["type"] == "result" && m["id"] == 1).await;
    let said = answer["result"]["Ok"]["data"].as_str().unwrap_or_default();
    assert!(
        said.contains("version 1") && said.contains("/harness/1"),
        "{answer}"
    );
    // its chat says so where it happened
    let mut items = Vec::new();
    for _ in 0..500 {
        let read = hub.store.exec(|conn| {
            let sql = "SELECT e.data FROM events e JOIN sessions s ON s.id = e.session_id
                WHERE s.uuid = ?1 AND e.kind = 'proposal'";
            conn.query_row(sql, [SESSION], |row| row.get::<_, String>(0))
        });
        items.extend(read.await.unwrap());
        if !items.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let said: Value = serde_json::from_str(&items[0]).unwrap();
    assert_eq!(
        (&said["entry"], &said["version"], &said["name"]),
        (&json!(1), &json!(1), &json!("money"))
    );
    assert!(
        !items[0].contains("off by one"),
        "why is the entry's to say"
    );
    // one that says nothing new is refused, with the reason
    say(&mut collector, propose(2, json!([]))).await;
    let answer = until(&mut collector, |m| m["type"] == "result" && m["id"] == 2).await;
    assert!(answer["result"]["Err"].is_string(), "{answer}");

    let decided = hub.store.exec(|conn| {
        let all = crate::visibility::Sight::everything();
        let owner = harness::Origin::panel(Some(1), "owner");
        harness::publish(conn, 1, 1, harness::Publish::default(), &owner, &all, 20)
    });
    let written = decided.await.unwrap().unwrap().unwrap();
    let change = harness::Change {
        scope: written.entry.scope.clone(),
        machines: true,
        decided: harness::machines::Decided::of(&written),
        stuck: Vec::new(),
    };
    hub.hub.harness_changed(change).await.unwrap();
    let told = until(&mut collector, |m| m["type"] == "harness_wanted").await;
    let digest = harness::digest(text.as_bytes());
    assert_eq!(told["entries"][0]["name"], "money");
    assert_eq!(told["entries"][0]["files"][0]["digest"], json!(digest));

    say(
        &mut collector,
        r#"{"type":"harness_need","id":1,"version":1}"#,
    )
    .await;
    let files = until(&mut collector, |m| m["type"] == "harness_files").await;
    assert_eq!(files["files"][0]["content"], text);
    let on = json!({ "type": "harness_on",
        "entries": [{ "id": 1, "version": 1, "state": "written" }] });
    say(&mut collector, on).await;
    let mut machines = Vec::new();
    for _ in 0..500 {
        let all = crate::visibility::Sight::everything();
        let listed = hub
            .store
            .exec(move |conn| harness::machines::machines(conn, &all));
        machines = listed.await.unwrap().unwrap();
        if !machines.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        (machines[0].host.as_str(), machines[0].version),
        ("rig", Some(1))
    );

    let heard = hears(&mut collector, &who, 10).await;
    assert!(heard.contains("The owner published it"), "{heard}");

    // it proposes a change, the owner publishes another to the same line: the session is told
    // that its own waits behind it, and what to do
    let edit = json!({ "type": "call", "id": 3, "call": { "call": "harness_propose", "who": who,
        "proposal": { "kind": "instruction", "name": "money", "everywhere": false,
            "why": "say which", "edits": [{ "old": "amounts", "new": "prices" }] } } });
    say(&mut collector, edit).await;
    let answer = until(&mut collector, |m| m["type"] == "result" && m["id"] == 3).await;
    assert!(answer["result"]["Ok"].is_object(), "{answer}");
    let decided = hub.store.exec(|conn| {
        let all = crate::visibility::Sight::everything();
        let owner = harness::Origin::panel(Some(1), "owner");
        let draft = harness::Draft {
            base: Some(1),
            files: vec![harness::File::text("money.md", "Write amounts in euros.\n")],
            note: String::new(),
            origin: owner.clone(),
        };
        let made = harness::draft(conn, 1, &draft, &harness::Bounds::HUB, &all, 30)?.unwrap();
        let how = harness::Publish::default();
        let written = harness::publish(conn, 1, made.version.version, how, &owner, &all, 31)?;
        let written = written.unwrap();
        let stuck = harness::machines::stuck(conn, &written)?;
        anyhow::Ok((written, stuck))
    });
    let (written, stuck) = decided.await.unwrap().unwrap();
    let change = harness::Change {
        scope: written.entry.scope.clone(),
        machines: true,
        decided: harness::machines::Decided::of(&written),
        stuck,
    };
    hub.hub.harness_changed(change).await.unwrap();
    let heard = hears(&mut collector, &who, 300).await;
    assert!(
        heard.contains("published version 3 meanwhile") && heard.contains("lines of `money.md`"),
        "{heard}"
    );

    // the owner rejects it and says why
    let decided = harness::machines::Decided {
        session: SESSION.into(),
        kind: harness::Kind::Instruction,
        name: "money".into(),
        version: 2,
        published: false,
        note: Some("Say it in the billing rule.".into()),
    };
    let change = harness::Change {
        scope: written.entry.scope.clone(),
        machines: false,
        decided: Some(decided),
        stuck: Vec::new(),
    };
    hub.hub.harness_changed(change).await.unwrap();
    let heard = hears(&mut collector, &who, 600).await;
    assert!(
        heard.contains("rejected it and says:") && heard.contains("in the billing rule."),
        "{heard}"
    );
}

/// What the session `who` is told of its proposal with its next prompt.
// NOTE: a message is stored beside the answer: asked until it is there, with ids from `from` on
async fn hears<S>(collector: &mut S, who: &Value, from: u64) -> String
where
    S: Stream<Item = Result<Message, tungstenite::Error>>
        + Sink<Message, Error = tungstenite::Error>
        + Unpin,
{
    let mut heard = String::new();
    for id in from..from + 200 {
        let ask = json!({ "type": "call", "id": id, "call": { "call": "inject", "who": who,
            "what": { "what": "prompt", "since": null } } });
        say(collector, ask).await;
        let answer = until(collector, |m| m["type"] == "result" && m["id"] == id).await;
        heard = answer.to_string();
        if heard.contains("harness_propose") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    heard
}

#[tokio::test]
async fn a_report_past_a_bound_of_its_lists_is_left_out_and_the_link_stays() {
    use harness::{MAX_FOUND_FILES, MAX_FOUND_ITEMS};
    let workspaces = Workspaces::new(&["/acme".into()], "/home");
    let hub = TestHub::with("hub-found-bounds", MIN_COLLECTOR, workspaces).await;
    let mut collector = hub.dial().await;
    say(&mut collector, &lines(VERSION, TO_HUB)[0]).await;
    until(&mut collector, |m| m["type"] == "welcome").await;
    let rule = |name: &str| {
        json!({
            "place": { "workspace": "acme" }, "kind": "rule",
            "path": format!(".claude/rules/{name}.md"),
            "files": [{ "path": format!("{name}.md"), "content": "x\n" }],
        })
    };
    let found = |walk: u64, items: Vec<Value>| {
        json!({
            "type": "harness_found", "walk": walk, "part": 0, "last": true, "items": items,
        })
    };
    // one item more than a report has, then an item of far more files than a version
    let many = (0..=MAX_FOUND_ITEMS).map(|n| rule(&format!("r{n}")));
    say(&mut collector, found(1, many.collect())).await;
    let mut heavy = rule("heavy");
    heavy["files"] = json!(vec![
        json!({ "path": "a", "content": "" });
        MAX_FOUND_FILES + 1
    ]);
    say(&mut collector, found(2, vec![heavy])).await;
    // the link is up: the next report is taken, and a call is answered
    say(&mut collector, found(3, vec![rule("kept")])).await;
    say(
        &mut collector,
        r#"{"type":"call","id":4243,"call":{"call":"guard","who":{}}}"#,
    )
    .await;
    until(&mut collector, |m| m["type"] == "result" && m["id"] == 4243).await;
    let mut paths = Vec::new();
    for _ in 0..500 {
        let listed = hub.store.exec(|conn| {
            let all = crate::visibility::Sight::everything();
            harness::found::list(conn, &all)
        });
        let found = listed.await.unwrap().unwrap();
        paths = found.into_iter().map(|item| item.path).collect();
        if !paths.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(paths, [".claude/rules/kept.md"]);
}

#[tokio::test]
async fn a_hub_serves_a_collector_one_number_ahead_and_says_what_it_cannot_do() {
    let hub = TestHub::start("hub-ahead", MIN_COLLECTOR).await;
    let mut collector = hub.dial().await;
    let ahead = VERSION + 1;
    let hello = json!({
        "type": "hello", "v": ahead, "host": "rig", "terminals": [],
        "features": {"worktrees": true, "teleport": true},
        "place": {"home": "/home/demo", "moon": "far"},
        "unknown_keys": ["shels"], "born": {"at": 1},
    });
    say(&mut collector, hello).await;
    until(&mut collector, |m| {
        m["type"] == "welcome" && m["v"] == VERSION
    })
    .await;
    // a message, and a value in a known message, that this hub has no name for
    say(
        &mut collector,
        r#"{"type":"from_the_future","id":"x","n":1}"#,
    )
    .await;
    let units = json!({"type": "workspace_units", "units": [
        {"unit": "u", "kind": "from_the_future", "size": 1, "selected": true},
    ]});
    say(&mut collector, units).await;
    // a call it does not know is answered, so the tool that made it says why
    let call = r#"{"type":"call","id":77,"call":{"call":"from_the_future","who":{},"n":1}}"#;
    for _ in 0..2 {
        say(&mut collector, call).await;
        let answer = until(&mut collector, |m| m["type"] == "result" && m["id"] == 77).await;
        let said = answer["result"]["Err"].as_str().unwrap();
        assert_eq!(said, super::not_supported("the hub", VERSION, ahead));
    }
    // a call it knows, with a field of the future
    let known =
        r#"{"type":"call","id":78,"new":[1],"call":{"call":"guard","who":{"tty":"pts/1"}}}"#;
    let worktrees = lines(VERSION, TO_HUB)
        .into_iter()
        .find(|line| line.contains(r#""type":"worktrees""#) && line.contains(WORKTREE))
        .unwrap();
    say(&mut collector, worktrees).await;
    say(&mut collector, known).await;
    let answer = until(&mut collector, |m| m["type"] == "result" && m["id"] == 78).await;
    assert!(answer["result"].get("Ok").is_some(), "{answer}");
    // a request the collector does not know: who asked hears why nothing happened
    let asking = hub.hub.clone();
    let asked = tokio::spawn(async move {
        asking
            .worktree_ask("rig", WORKTREE, WorktreeAsk::Changes)
            .await
    });
    let ask = until(&mut collector, |m| m["type"] == "worktree_ask").await;
    let unsupported = json!({
        "type": "unsupported", "kind": "worktree_ask",
        "echo": {"id": ask["id"], "path": WORKTREE, "what": "changes"},
    });
    say(&mut collector, unsupported).await;
    let said = asked.await.unwrap().unwrap().unwrap_err();
    assert_eq!(
        said,
        super::not_supported("the collector on rig", ahead, VERSION),
        "{said}"
    );
    // one of a kind the hub has nobody waiting for
    say(
        &mut collector,
        r#"{"type":"unsupported","kind":"title","echo":{}}"#,
    )
    .await;
    say(&mut collector, known).await;
    until(&mut collector, |m| m["type"] == "result" && m["id"] == 78).await;
    let rig = hub.rig().await;
    assert!(rig.connected, "{rig:?}");
    assert_eq!(rig.protocol, Some(ahead));
    assert_eq!(rig.unknown_keys, ["shels"]);
    assert!(rig.features.worktrees);
    assert_eq!(rig.place.home.as_deref(), Some("/home/demo"));
}

#[tokio::test]
async fn a_hello_without_capabilities_is_a_collector_that_only_reports() {
    let hub = TestHub::start("hub-bare", MIN_COLLECTOR).await;
    let mut collector = hub.dial().await;
    let hello = json!({"type": "hello", "v": VERSION, "host": "rig", "terminals": []});
    say(&mut collector, hello).await;
    until(&mut collector, |m| m["type"] == "welcome").await;
    let rig = hub.rig().await;
    assert!(rig.connected, "{rig:?}");
    assert_eq!(rig.features, HostFeatures::default());
    assert_eq!(rig.place, Place::default());
    assert!(rig.unknown_keys.is_empty());
    // what it lacks is refused by name, not sent and left unanswered
    let asked = hub.hub.worktree_ask("rig", WORKTREE, WorktreeAsk::Changes);
    assert!(asked.await.unwrap().is_err());
}

#[tokio::test]
async fn a_collector_below_the_minimum_is_told_so_and_shown_as_that() {
    let hub = TestHub::start("hub-below", MIN_COLLECTOR).await;
    let below = MIN_COLLECTOR - 1;
    let reason = collector_refused(VERSION, MIN_COLLECTOR, below).unwrap();
    for _ in 0..2 {
        let mut collector = hub.dial().await;
        let hello = json!({"type": "hello", "v": below, "host": "rig", "terminals": []});
        say(&mut collector, hello).await;
        assert_eq!(text(&mut collector).await.as_deref(), Some(reason.as_str()));
        assert_eq!(text(&mut collector).await, None);
    }
    let rig = hub.rig().await;
    assert!(!rig.connected, "{rig:?}");
    assert_eq!(rig.protocol, Some(below));
    let refused = rig.refused.expect("a refusal");
    assert_eq!((refused.protocol, refused.reason), (below, reason));
    // the recorded hello of the number before, when that is below
    if let Some(n) = before(TO_HUB).filter(|n| *n < MIN_COLLECTOR) {
        let mut collector = hub.dial().await;
        say(&mut collector, &lines(n, TO_HUB)[0]).await;
        let said = text(&mut collector).await.unwrap();
        assert!(said.starts_with(&format!("the hub speaks protocol {VERSION} ")));
    }
    // once it is updated, the welcome takes the refusal away
    let mut collector = hub.dial().await;
    say(&mut collector, &lines(VERSION, TO_HUB)[0]).await;
    until(&mut collector, |m| m["type"] == "welcome").await;
    let rig = hub.rig().await;
    assert!(rig.connected && rig.refused.is_none(), "{rig:?}");
    assert_eq!(rig.protocol, Some(VERSION));
}

#[tokio::test]
async fn a_collector_works_with_the_recorded_hub_of_the_number_before() {
    let Some(n) = before(TO_COLLECTOR) else {
        return;
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut collector = TestCollector::start("collector-before", listener.local_addr().unwrap(), n);
    let mut hub = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0)
        .await
        .unwrap();
    let hello: Value = serde_json::from_str(&text(&mut hub).await.unwrap()).unwrap();
    assert_eq!(
        (&hello["type"], &hello["v"], &hello["unknown_keys"]),
        (&json!("hello"), &json!(VERSION), &json!(["hub.tokn"]))
    );
    let sent = lines(n, TO_COLLECTOR);
    for line in &sent {
        say(&mut hub, line).await;
    }
    let (mut taken, mut up) = (0, false);
    while taken < sent.len() {
        match collector.next().await {
            LocalCmd::FromHub(_) => taken += 1,
            LocalCmd::LinkUp => up = true,
            LocalCmd::LinkDown => panic!("the link went down after {taken} messages"),
            _ => {}
        }
    }
    assert!(up);
    // it understood them all, so the next thing on the link is its own
    collector
        .tx
        .send(ToHub::Injected {
            session: "s".into(),
        })
        .unwrap();
    assert_eq!(
        text(&mut hub).await.as_deref(),
        Some(r#"{"type":"injected","session":"s"}"#)
    );
}

#[tokio::test]
async fn a_collector_works_with_a_hub_one_number_ahead_and_says_what_it_cannot_do() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut collector =
        TestCollector::start("collector-ahead", listener.local_addr().unwrap(), MIN_HUB);
    let mut hub = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0)
        .await
        .unwrap();
    text(&mut hub).await.expect("a hello");
    let ahead = VERSION + 1;
    let welcome = json!({
        "type": "welcome", "v": ahead, "host": "hub", "web_url": "http://hub",
        "workspaces": [{"name": "acme", "dir": "/c/acme", "colour": "red"}],
        "motd": {"text": "hi"},
    });
    say(&mut hub, welcome).await;
    assert!(matches!(
        collector.taken().await,
        ToCollector::Welcome { v, .. } if v == ahead
    ));
    for _ in 0..2 {
        // a message of the future: the hub hears which, with what names it
        let future = json!({
            "type": "from_the_future", "id": "w-9", "unit": "u", "n": 1, "deep": {"a": 1},
        });
        say(&mut hub, future).await;
        let back: Value = serde_json::from_str(&text(&mut hub).await.unwrap()).unwrap();
        assert_eq!(
            back,
            json!({
                "type": "unsupported", "kind": "from_the_future",
                "echo": {"id": "w-9", "n": 1, "unit": "u"},
            })
        );
        // a request it knows with a value it does not
        let ask = json!({
            "type": "worktree_ask", "id": "w-1", "path": "/p", "what": "from_the_future",
        });
        say(&mut hub, ask).await;
        let back: Value = serde_json::from_str(&text(&mut hub).await.unwrap()).unwrap();
        assert_eq!(
            (&back["kind"], &back["echo"]["id"]),
            (&json!("worktree_ask"), &json!("w-1"))
        );
        // an answer it cannot read ends its own call instead of leaving it waiting
        let answer = json!({
            "type": "result", "id": 5, "result": {"Ok": {"reply": "from_the_future", "data": 1}},
        });
        say(&mut hub, answer).await;
        let ToCollector::Result { id: 5, result } = collector.taken().await else {
            panic!("no result")
        };
        assert!(result.unwrap_err().contains("does not understand"));
        until(&mut hub, |m| {
            m["type"] == "unsupported" && m["kind"] == "result"
        })
        .await;
        // and what it knows goes on as ever, a new field and all
        let title = json!({"type": "title", "session": "s", "title": "t", "colour": "blue"});
        say(&mut hub, title).await;
        assert!(matches!(
            collector.taken().await,
            ToCollector::Title { title, .. } if title == "t"
        ));
    }
}

#[tokio::test]
async fn a_hub_below_the_minimum_is_left_with_its_number_in_the_log() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut collector =
        TestCollector::start("collector-below", listener.local_addr().unwrap(), MIN_HUB);
    let mut hub = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0)
        .await
        .unwrap();
    text(&mut hub).await.expect("a hello");
    let welcome = json!({
        "type": "welcome", "v": MIN_HUB - 1, "host": "hub", "web_url": "", "workspaces": [],
    });
    say(&mut hub, welcome).await;
    // NOTE: neither the welcome nor "up" reaches the collector: it stays unlinked, and the
    // link asks again ever more slowly
    assert!(matches!(collector.next().await, LocalCmd::LinkDown));
    assert_eq!(text(&mut hub).await, None);
    assert!(collector.tx.send(ToHub::AskGone { id: "a".into() }).is_ok());
}

#[tokio::test]
async fn the_collector_reads_the_hub_s_refusal_and_the_hub_shows_it() {
    // NOTE: a hub that asks for more than this build is
    let hub = TestHub::start("hub-newer", VERSION + 1).await;
    let mut collector = TestCollector::start("collector-older", hub.addr, MIN_HUB);
    assert!(matches!(collector.next().await, LocalCmd::LinkDown));
    let rig = hub.rig().await;
    assert!(!rig.connected, "{rig:?}");
    let refused = rig.refused.expect("a refusal");
    assert_eq!(refused.protocol, VERSION);
    assert_eq!(
        Some(refused.reason),
        collector_refused(VERSION, VERSION + 1, VERSION)
    );
}
