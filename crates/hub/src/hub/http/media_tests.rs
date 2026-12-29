//! What Claude looked at and showed, from a machine to the hub: who may
//! send it, what is kept, and what the chat and the panel are told.

use std::collections::BTreeMap;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use serde_json::{Value, json};

use super::*;
use crate::{
    actors::Actor,
    attachments::{SENT_HEADER, picture_id},
    hub::core::{Cmd, Input},
    model::HostFeatures,
    protocol::ToCollector,
    settings::{self, Scope},
    wire::{self, Envelope, Source},
    workspace::Place,
};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x01\x08\x02\0\0\0rest";

struct Rig {
    addr: std::net::SocketAddr,
    hub: Hub,
    store: Store,
    dir: std::path::PathBuf,
    /// What the machine `navi` is told.
    told: tokio::sync::mpsc::Receiver<ToCollector>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn envelope(session: &str, event: &str, private: bool) -> Envelope {
    Envelope {
        v: wire::VERSION,
        source: Source::Hook,
        ts: now_ms(),
        pid: None,
        remote_id: None,
        applied_title: None,
        launch: None,
        project: None,
        started_by: None,
        branch: None,
        private,
        payload: json!({ "session_id": session, "cwd": "/tmp/x", "hook_event_name": event,
            "source": "startup", "reason": "exit", "prompt": "go" }),
    }
}

/// A hub with the machines `navi` (its token `n`, a session `s1`) and
/// `flat` (`f`, no session).
async fn rig(name: &str) -> Rig {
    let dir = std::env::temp_dir().join(format!("ccdash-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    let workspaces = Workspaces::default();
    let hub = Hub::spawn(
        "hub".into(),
        "http://hub".into(),
        workspaces.clone(),
        store.clone(),
        None,
        0,
        None,
        BTreeMap::new(),
        true,
    );
    let sync = sync::hub::Mirror::open(store.clone(), &dir.join("sync"), hub.clone()).unwrap();
    for token in ["n", "f"] {
        std::fs::write(dir.join(token), token).unwrap();
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let files =
        attachments::Attachments::open(&dir.join("attachments"), Default::default()).unwrap();
    tokio::spawn(serve(
        listener,
        hub.clone(),
        store.clone(),
        Arc::new("boot".into()),
        workspaces,
        Tokens::new(BTreeMap::from([
            ("navi".to_owned(), dir.join("n")),
            ("flat".to_owned(), dir.join("f")),
        ])),
        "http://hub".into(),
        None,
        dir.join("web"),
        sync,
        None,
        Arc::new(reports::Reports::open(&dir.join("reports"), 1).unwrap()),
        Some(Arc::new(files)),
        crate::catalog::Catalog::open(&dir.join("catalog.db"), &dir.join("t.db")).unwrap(),
        crate::terminal::hub::Terminals::new().unwrap(),
    ));
    let (tx, told) = tokio::sync::mpsc::channel(256);
    hub.send(Cmd::CollectorOpen {
        host: "navi".into(),
        conn: 1,
        protocol: crate::protocol::VERSION,
        unknown_keys: Vec::new(),
        terminals: Vec::new(),
        features: HostFeatures::default(),
        place: Place::default(),
        addr: None,
        tx,
    })
    .await
    .unwrap();
    let rig = Rig {
        addr,
        hub,
        store,
        dir,
        told,
    };
    rig.hook("s1", "SessionStart", false).await;
    rig.hook("s1", "UserPromptSubmit", false).await;
    rig
}

impl Rig {
    async fn hook(&self, session: &str, event: &str, private: bool) {
        let input = Input::Envelope(envelope(session, event, private));
        self.hub
            .send(Cmd::Input("navi".into(), input))
            .await
            .unwrap();
        // NOTE: a round trip: the core has taken it
        self.hub.snapshot().await.unwrap();
    }

    async fn put(&self, token: &str, id: &str, about: Value, body: &[u8]) -> (u16, Value) {
        let url = format!("http://{}/attachments/-/put/{id}", self.addr);
        let (token, body) = (format!("Bearer {token}"), body.to_vec());
        tokio::task::spawn_blocking(move || {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .http_status_as_error(false)
                .build()
                .into();
            let res = agent
                .put(url)
                .header("Authorization", &token)
                .header(SENT_HEADER, &B64.encode(about.to_string()))
                // NOTE: as in `routes::fetch`: a refused body is not sent
                .header("Expect", "100-continue")
                .send(&body[..])
                .unwrap();
            let status = res.status().as_u16();
            let text = res.into_body().read_to_string().unwrap_or_default();
            (status, serde_json::from_str(&text).unwrap_or(Value::Null))
        })
        .await
        .unwrap()
    }

    async fn get(&self, path: &str) -> Value {
        let url = format!("http://{}/api/v1{path}", self.addr);
        tokio::task::spawn_blocking(move || {
            let mut res = ureq::get(url)
                .header("Authorization", "Bearer boot")
                .call()
                .unwrap();
            serde_json::from_str(&res.body_mut().read_to_string().unwrap()).unwrap()
        })
        .await
        .unwrap()
    }

    async fn set(&self, key: &'static str, value: Value) {
        self.store
            .exec(move |conn| {
                settings::set(
                    conn,
                    key,
                    &Scope::everywhere(),
                    value,
                    &Actor::Panel(None),
                    1,
                )
            })
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        self.hub.settings_changed().await.unwrap();
        self.hub.snapshot().await.unwrap();
    }

    /// The last word the machine was given on pictures.
    fn pictures(&mut self) -> Option<bool> {
        let mut last = None;
        while let Ok(msg) = self.told.try_recv() {
            if let ToCollector::KeepPictures { on, .. } = msg {
                last = Some(on);
            }
        }
        last
    }
}

/// What the chat shows after the last prompt.
fn last_items(page: &Value) -> Value {
    let exchanges = page["conversation"]["exchanges"].as_array().unwrap();
    exchanges.last().unwrap()["items"].clone()
}

fn seen(session: &str) -> Value {
    json!({ "session": session, "source": "seen", "name": "shot.png",
        "metadata": { "width": 2, "height": 1, "tool": "Read", "path": "/tmp/x/shot.png",
            "else": "x", "nested": { "a": 1 } } })
}

#[tokio::test]
async fn a_picture_claude_saw_is_kept_once_with_what_is_known_of_it() {
    let rig = rig("media-seen").await;
    let id = picture_id("s1", PNG);
    let (status, said) = rig.put("n", &id, seen("s1"), PNG).await;
    assert_eq!((status, &said["kind"]), (201, &json!("image")), "{said}");
    // an answer that got lost: the same again is the one kept
    assert_eq!(rig.put("n", &id, seen("s1"), PNG).await.0, 200);

    let row = &rig.get(&format!("/attachments/{id}")).await["attachment"];
    assert_eq!(row["source"], "seen");
    assert_eq!(row["session"], "s1");
    assert_eq!(
        row["metadata"],
        json!({ "width": 2, "height": 1, "tool": "Read", "path": "/tmp/x/shot.png" })
    );
    let day = 86_400_000;
    let life =
        |row: &Value| row["expires_at"].as_i64().unwrap() - row["created_at"].as_i64().unwrap();
    assert_eq!(life(row), 30 * day);
    rig.set("attachments.keep_days", json!(3)).await;
    let list = rig.get("/attachments").await;
    assert_eq!(life(&list["attachments"][0]), 3 * day);
    assert_eq!(list["limits"]["retention_days"], 3);
    // the Files page leaves it out, and says so
    let list = rig.get("/attachments?source=panel,shown").await;
    assert_eq!(
        (&list["attachments"], &list["others"]),
        (&json!([]), &json!(1))
    );
}

#[tokio::test]
async fn a_machine_sends_only_for_its_own_sessions_and_only_what_claude_saw_or_showed() {
    let rig = rig("media-refused").await;
    let id = picture_id("s1", PNG);
    assert_eq!(rig.put("wrong", &id, seen("s1"), PNG).await.0, 401);
    assert_eq!(rig.put("f", &id, seen("s1"), PNG).await.0, 404);
    assert_eq!(rig.put("n", &id, seen("s9"), PNG).await.0, 404);
    assert_eq!(rig.put("n", "nope", seen("s1"), PNG).await.0, 422);
    assert_eq!(
        rig.put("n", &id, json!({ "session": "s1" }), PNG).await.0,
        422
    );
    let mut mine = seen("s1");
    mine["source"] = "panel".into();
    assert_eq!(rig.put("n", &id, mine, PNG).await.0, 422);
    // what is no picture was not looked at, and nothing is no file
    assert_eq!(rig.put("n", &id, seen("s1"), b"words").await.0, 422);
    assert_eq!(rig.put("n", &id, seen("s1"), b"").await.0, 422);
    // nothing of all that stays
    assert_eq!(rig.get("/attachments").await["attachments"], json!([]));
    let left = std::fs::read_dir(rig.dir.join("attachments")).unwrap();
    assert_eq!(left.count(), 0);
}

#[tokio::test]
async fn the_setting_stops_what_claude_looks_at_but_not_what_it_shows() {
    let mut rig = rig("media-off").await;
    assert_eq!(rig.pictures(), Some(true));
    rig.set("attachments.claude_pictures", json!(false)).await;
    assert_eq!(rig.pictures(), Some(false));
    let id = picture_id("s1", PNG);
    let (status, said) = rig.put("n", &id, seen("s1"), PNG).await;
    assert_eq!(status, 403, "{said}");
    let shown = json!({ "session": "s1", "source": "shown", "name": "notes.txt",
        "caption": "  what I found  " });
    let (status, said) = rig.put("n", &id, shown, b"words\n").await;
    assert_eq!((status, &said["kind"]), (201, &json!("file")), "{said}");
    // the chat says it where it was shown
    let mut items = Value::Null;
    for _ in 0..100 {
        let page = rig.get("/sessions/s1").await;
        items = last_items(&page);
        if items.as_array().is_some_and(|i| !i.is_empty()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let item = &items[0];
    assert_eq!(item["kind"], "shown", "{items}");
    assert_eq!(item["file"], json!(id));
    assert_eq!(item["name"], "notes.txt");
    assert_eq!(item["caption"], "what I found");
}

#[tokio::test]
async fn a_private_chat_shows_its_files_while_it_runs_and_keeps_none() {
    let rig = rig("media-private").await;
    rig.hook("p1", "SessionStart", true).await;
    rig.hook("p1", "UserPromptSubmit", true).await;
    let id = picture_id("p1", PNG);
    let mut shown = seen("p1");
    shown["source"] = "shown".into();
    assert_eq!(rig.put("n", &id, shown.clone(), PNG).await.0, 201);
    let page = rig.get("/sessions/p1").await;
    let items = last_items(&page);
    assert_eq!(items[0]["file"], json!(id), "{page}");
    // its words stay off the disk
    let on_disk: i64 = rig
        .store
        .reader()
        .unwrap()
        .query_row(
            "SELECT count(*) FROM events WHERE session_id = (SELECT id FROM sessions WHERE uuid = 'p1')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(on_disk, 0);
    rig.hook("p1", "SessionEnd", true).await;
    let late = picture_id("p1", b"other");
    let (status, said) = rig.put("n", &late, shown, PNG).await;
    assert_eq!(status, 410, "{said}");
}
