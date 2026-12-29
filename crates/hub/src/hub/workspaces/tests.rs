//! The workspace API over HTTP, with machines that answer from real
//! directories.

use std::{fs, net::SocketAddr, path::PathBuf, sync::Arc};

use axum::http::Method;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::*;
use crate::{
    actors::Actor,
    catalog::Catalog,
    directory::{self, DirectoryOp},
    hub::{
        core::{Dirs, Hub, Input},
        http::permission_tests::{core_of, hub_around, key},
        routes::{call, read},
    },
    knowledge::NoteOp,
    model::{HostFeatures, Update},
    permissions::Grant,
    projects::ProjectOp,
    protocol::{Call, Injection, Reply, ToCollector, VERSION, Who, WorkspaceDir},
    settings,
    store::Store,
    sync,
    wire::{self, Envelope, Source},
    workspace::{
        Place, Workspaces,
        hub::{Repos, Travels},
        slashed,
    },
};

mod new_project;

struct World {
    addr: SocketAddr,
    workspaces: Workspaces,
    store: Store,
    hub: Hub,
    dir: PathBuf,
}

/// The workspaces a machine's welcomes named, one entry per welcome.
type Welcomes = mpsc::UnboundedReceiver<Vec<String>>;

/// What its calls to the hub are answered.
type Answers = mpsc::UnboundedReceiver<Result<String, String>>;

impl World {
    /// A hub whose machines are looked at as they connect.
    async fn new(name: &str) -> Self {
        Self::with(name, false).await
    }

    /// The same, where the workspaces travel between the machines
    /// (`synced`).
    async fn with(name: &str, synced: bool) -> Self {
        let name = format!("workspaces-{name}");
        let repos = synced.then(|| {
            let dir =
                std::env::temp_dir().join(format!("ccdash-{name}-git-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Arc::new(Repos::open(&dir, Travels::UNITS).unwrap())
        });
        let mut table = None;
        let core = |workspaces: Workspaces, store| {
            table = Some(workspaces.clone());
            core_of(workspaces, store)
        };
        let (addr, store, dir, hub) = hub_around(&name, core, repos).await;
        let workspaces = table.unwrap();
        let keeper = Keeper::new(hub.clone(), store.clone(), workspaces.clone(), synced);
        tokio::spawn(keeper.watch(hub.subscribe()));
        Self {
            addr,
            workspaces,
            store,
            hub,
            dir,
        }
    }

    fn home(&self, host: &str) -> PathBuf {
        self.dir.join("homes").join(host)
    }

    /// A machine that connects with a home of its own and answers what it
    /// is asked about directories.
    async fn machine(&self, host: &str) -> Welcomes {
        self.connect(host, HostFeatures::default()).await.0
    }

    /// The same, syncing `code` below its home.
    async fn synced(&self, host: &str) -> Welcomes {
        let features = HostFeatures {
            workspace: true,
            ..HostFeatures::default()
        };
        self.connect(host, features).await.0
    }

    async fn connect(&self, host: &str, features: HostFeatures) -> (Welcomes, Answers) {
        fs::create_dir_all(self.home(host)).unwrap();
        let (tx, mut rx) = mpsc::channel(64);
        self.hub
            .send(Cmd::CollectorOpen {
                protocol: VERSION,
                unknown_keys: Vec::new(),
                host: host.into(),
                conn: 1,
                terminals: Vec::new(),
                features,
                place: Place {
                    home: Some(self.home(host).to_string_lossy().into_owned()),
                    root: (features.workspace)
                        .then(|| self.home(host).join("code").to_string_lossy().into_owned()),
                },
                addr: None,
                tx,
            })
            .await
            .unwrap();
        let (told, welcomes) = mpsc::unbounded_channel();
        let (answered, answers) = mpsc::unbounded_channel();
        let (hub, host) = (self.hub.clone(), host.to_owned());
        tokio::spawn(async move {
            let mut has: Vec<WorkspaceDir> = Vec::new();
            while let Some(message) = rx.recv().await {
                match message {
                    ToCollector::Welcome { workspaces, .. } => {
                        has.clone_from(&workspaces);
                        let names = workspaces.into_iter().map(|w| w.name).collect();
                        let _ = told.send(names);
                    }
                    ToCollector::ProjectAsk {
                        id,
                        workspace,
                        name,
                        op: ProjectOp::Create,
                    } => {
                        let root = has.iter().find(|w| w.name == workspace).unwrap();
                        let made = projects::create(std::path::Path::new(&root.dir), &name);
                        hub.send(Cmd::ProjectAnswer {
                            host: host.clone(),
                            id,
                            facts: None,
                            error: made.as_ref().err().cloned(),
                            done: made.ok(),
                        })
                        .await
                        .unwrap();
                    }
                    ToCollector::DirectoryAsk { id, dir, op } => {
                        let at = std::path::Path::new(&dir);
                        let (facts, done) = match op {
                            DirectoryOp::Look => (Some(directory::look(at)), None),
                            DirectoryOp::Make => (None, Some(directory::make(at))),
                        };
                        let error = [
                            facts.as_ref().and_then(|f| f.as_ref().err().cloned()),
                            done.as_ref().and_then(|d| d.as_ref().err().cloned()),
                        ];
                        hub.send(Cmd::DirectoryAnswer {
                            host: host.clone(),
                            id,
                            facts: facts.and_then(Result::ok),
                            done: done.and_then(Result::ok),
                            error: error.into_iter().flatten().next(),
                        })
                        .await
                        .unwrap();
                    }
                    ToCollector::Result { result, .. } => {
                        let _ = answered.send(result.map(|reply| match reply {
                            Reply::Context(text) => text.unwrap_or_default(),
                            other => format!("{other:?}"),
                        }));
                    }
                    _ => {}
                }
            }
        });
        (welcomes, answers)
    }

    async fn send(&self, bearer: &str, method: Method, path: &str, body: Value) -> (u16, Value) {
        let body = (method != Method::GET).then_some(body);
        call(
            self.addr,
            &method,
            &format!("/api/v1{path}"),
            Some(bearer),
            body,
        )
        .await
    }

    async fn get(&self, path: &str) -> (u16, Value) {
        self.send("boot", Method::GET, path, Value::Null).await
    }

    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.send("boot", Method::POST, path, body).await
    }

    /// `host` is gone, as when it is turned off.
    async fn away(&self, host: &str) {
        let (host, conn) = (host.to_owned(), 1);
        self.hub
            .send(Cmd::CollectorClosed { host, conn })
            .await
            .unwrap();
    }

    /// How the workspace `id` stands on `host`: its state, where, and what
    /// is in the way.
    async fn stands(&self, id: &str, host: &str) -> (String, String, String) {
        let (_, cards) = self.get("/manage/workspaces").await;
        let find = |all: &Value, key: &str, is: &str| {
            let all = all.as_array().unwrap();
            all.iter().find(|v| v[key] == is).cloned().unwrap()
        };
        let on = find(&find(&cards, "id", id)["machines"], "host", host);
        let text = |key: &str| on[key].as_str().unwrap_or_default().to_owned();
        (text("state"), text("path"), text("problem"))
    }

    /// Waits until the workspace `id` stands as `state` on `host`.
    async fn until(&self, id: &str, host: &str, state: &str) {
        for _ in 0..200 {
            if self.stands(id, host).await.0 == state {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        panic!(
            "{id} on {host}: {:?}, not {state}",
            self.stands(id, host).await
        );
    }

    /// Makes a workspace in `directory` of `desk`.
    async fn make(&self, directory: &str) -> Value {
        let body = new(directory, "make");
        let (status, made) = self.post("/manage/workspaces", body).await;
        assert_eq!(status, 201, "{made}");
        made
    }

    /// The refusal `path` answers `body` with.
    async fn refused(&self, path: &str, body: Value) -> (u16, String) {
        let (status, answer) = self.post(path, body).await;
        assert!(status >= 400, "{path}: {answer}");
        (status, answer.to_string())
    }

    fn sql(&self, sql: &str) -> String {
        let conn = self.store.reader().unwrap();
        conn.query_row(sql, [], |r| r.get::<_, Option<String>>(0))
            .unwrap()
            .unwrap_or_default()
    }

    async fn run(&self, sql: &'static str) {
        self.store
            .exec(move |conn| conn.execute_batch(sql))
            .await
            .unwrap()
            .unwrap();
    }

    /// A note under the name `workspace`, whether there is such a workspace.
    async fn note(&self, workspace: &'static str, slug: &'static str, kind: &'static str) {
        self.store
            .exec(move |conn| {
                conn.execute(
                    "INSERT INTO notes (workspace_id, slug, kind, title, created_at, updated_at, body)
                        VALUES (?1, ?2, ?3, 'Plan', 1, 1, 'the text')",
                    rusqlite::params![rows::reserve(conn, workspace, 1).unwrap(), slug, kind],
                )
            })
            .await
            .unwrap()
            .unwrap();
    }

    /// Makes `project` of `acme` private.
    async fn hide(&self, project: &'static str) {
        self.store
            .exec(move |conn| {
                let scope = settings::Scope::project("acme", project);
                settings::set(
                    conn,
                    "private.project",
                    &scope,
                    json!(true),
                    &Actor::Panel(None),
                    1,
                )
            })
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        self.hub.settings_changed().await.unwrap();
    }

    /// A session of `desk` in `cwd`, a hook of which came in.
    async fn session(&self, id: &str, cwd: &str, event: &str) {
        self.session_on("desk", id, cwd, event).await;
    }

    async fn session_on(&self, host: &str, id: &str, cwd: &str, event: &str) {
        let envelope = Envelope {
            v: wire::VERSION,
            source: Source::Hook,
            ts: now_ms(),
            pid: Some(std::process::id()),
            remote_id: None,
            applied_title: None,
            launch: None,
            project: None,
            started_by: None,
            branch: None,
            private: false,
            payload: json!({ "session_id": id, "cwd": cwd, "hook_event_name": event,
                "source": "startup", "reason": "exit" }),
        };
        let input = Input::Envelope(envelope);
        self.hub.send(Cmd::Input(host.into(), input)).await.unwrap();
    }

    /// A past session of `desk` in `cwd`, known by its transcript alone.
    async fn transcript(&self, id: &str, cwd: &str, says: &str) {
        let path = format!("projects/{}/{id}.jsonl", sync::hub::dir_name(cwd));
        let line = |n: u32, kind: &str, content: Value| {
            let line = json!({ "type": kind, "sessionId": id, "cwd": cwd,
                "uuid": format!("{id}-{n}"), "timestamp": "2026-11-01T10:00:00.000Z",
                "promptSource": "typed", "version": "2.1.312", "entrypoint": "cli",
                "message": { "role": kind, "content": content } });
            format!("{line}\n")
        };
        let text = line(1, "user", json!(says))
            + &line(2, "assistant", json!([{ "type": "text", "text": "ok" }]));
        let at = self.dir.join("sync");
        let tree = sync::hub::Mirror::open(self.store.clone(), &at, self.hub.clone())
            .unwrap()
            .tree
            .clone();
        self.store
            .exec(move |conn| {
                sync::hub::put(
                    conn,
                    &tree,
                    "desk",
                    &path,
                    0,
                    0,
                    text.as_bytes(),
                    None,
                    now_ms(),
                )
                .map(|_| ())
            })
            .await
            .unwrap()
            .unwrap();
        Catalog::open(&self.dir.join("catalog.db"), &self.dir.join("t.db"))
            .unwrap()
            .pass_now(&at);
    }

    async fn placed(&self, id: &str) -> Option<String> {
        self.hub.resolve(id).await.unwrap().unwrap().workspace
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

const ONE: &str = "aaaa1111-0000-4000-8000-000000000000";

/// `path` as the hub tells it: with `/` on Windows too.
fn as_told(path: &std::path::Path) -> String {
    slashed(&path.to_string_lossy()).into_owned()
}

/// A workspace in `directory`, for which `desk` does `what`.
fn new(directory: &str, what: &str) -> Value {
    json!({ "on": "desk", "directory": directory,
        "machines": { "desk": { "do": what } } })
}

#[tokio::test]
async fn a_workspace_is_made_on_a_machine_and_the_machines_are_told() {
    let w = World::new("make").await;
    let mut welcomes = w.machine("desk").await;
    assert_eq!(welcomes.recv().await.unwrap(), Vec::<String>::new());
    let mut updates = w.hub.subscribe();

    let mut body = new("~/code/acme", "make");
    body["name"] = json!("Acme, s.r.o.");
    let (status, made) = w.post("/manage/workspaces", body).await;
    assert_eq!(status, 201, "{made}");
    assert_eq!(
        (&made["id"], &made["name"], &made["usual"]),
        (
            &json!("acme"),
            &json!("Acme, s.r.o."),
            &json!("~/code/acme")
        )
    );
    assert!(made["machines"][0]["done"].is_string(), "{made}");
    let path = w.home("desk").join("code/acme");
    assert!(path.is_dir());
    assert_eq!(welcomes.recv().await.unwrap(), ["acme"]);
    let (told, names) = loop {
        if let Update::Workspaces { workspaces, names } = updates.recv().await.unwrap() {
            break (workspaces, names);
        }
    };
    assert_eq!(told, ["acme"]);
    assert_eq!(names["acme"], "Acme, s.r.o.");
    assert_eq!(w.hub.snapshot().await.unwrap().workspaces, ["acme"]);
    let (state, at, problem) = w.stands("acme", "desk").await;
    assert_eq!((state.as_str(), problem.as_str()), ("in_use", ""));
    assert_eq!(at, as_told(&path));

    // what cannot be one; its directory's name is what it is identified by
    for (body, status, why) in [
        (new("~/Acme", "make"), 409, "workspace Acme, s.r.o. already"),
        (new("~/no spaces", "make"), 422, "letters, digits"),
        (new("~/.hidden", "make"), 422, "letters, digits"),
        (
            new("~/code/acme/shop", "make"),
            409,
            "lies in the workspace Acme",
        ),
        (new("~/code", "use"), 409, "s.r.o. lies in it"),
        (new("~/none", "use"), 409, "there is no"),
        (new("~", "use"), 422, "home directory itself"),
        (new("relative/x", "make"), 422, "whole path"),
        (new("~/x", "leave_out"), 422, "a machine that has it"),
    ] {
        let (got, said) = w.refused("/manage/workspaces", body.clone()).await;
        assert_eq!(got, status, "{body}: {said}");
        assert!(said.contains(why), "{body}: {said}");
    }
    let mut named = new("~/x", "make");
    named["name"] = json!("ACME");
    let (status, said) = w.refused("/manage/workspaces", named).await;
    assert_eq!(status, 409, "a name is no other's identifier: {said}");
    fs::create_dir_all(w.home("desk").join("there")).unwrap();
    fs::write(w.home("desk").join("file"), "x").unwrap();
    for (body, why) in [
        (new("~/there", "make"), "is there already"),
        (new("~/file", "use"), "is a file"),
    ] {
        let (_, said) = w.refused("/manage/workspaces", body).await;
        assert!(said.contains(why), "{said}");
    }
    let mut away = new("~/there", "use");
    away["machines"] = json!({ "nowhere": { "do": "use" } });
    let (status, _) = w.refused("/manage/workspaces", away).await;
    assert_eq!(status, 404);
    assert!(!w.home("desk").join("x").exists(), "nothing is half made");
    assert_eq!(w.hub.snapshot().await.unwrap().workspaces, ["acme"]);
}

#[tokio::test]
async fn an_existing_directory_brings_its_projects_and_its_past_sessions() {
    let w = World::new("existing").await;
    let _welcomes = w.machine("desk").await;
    let at = w.home("desk").join("code/acme");
    fs::create_dir_all(at.join("shop/.git")).unwrap();
    fs::create_dir_all(at.join("notes")).unwrap();
    w.session(ONE, &at.join("shop").to_string_lossy(), "SessionStart")
        .await;
    assert_eq!(w.placed(ONE).await, None);
    w.note("acme", "old", "memory").await;

    let (_, seen) = w.get("/manage/directory?host=desk&path=~/code/acme").await;
    assert_eq!(
        (&seen["name"], &seen["problem"]),
        (&json!("acme"), &Value::Null)
    );
    assert_eq!(
        seen["facts"]["directories"],
        json!([{ "name": "notes", "git": false }, { "name": "shop", "git": true }])
    );
    let (_, seen) = w.get("/manage/directory?host=desk&path=~/code/none").await;
    assert_eq!(seen["facts"]["exists"], false);
    // the home is on the way, and no workspace
    let (_, seen) = w.get("/manage/directory?host=desk&path=~").await;
    assert_eq!(seen["facts"]["directories"][0]["name"], "code");
    assert!(seen["problem"].is_string(), "{seen}");

    let mut body = new(&at.to_string_lossy(), "use");
    body["projects"] = json!(["shop", "gone"]);
    let (_, said) = w.refused("/manage/workspaces", body.clone()).await;
    assert!(said.contains("no directory gone"), "{said}");
    body["projects"] = json!(["shop"]);
    let (status, made) = w.post("/manage/workspaces", body).await;
    assert_eq!(status, 201, "{made}");
    assert_eq!(made["usual"], "~/code/acme", "the same on every machine");
    assert_eq!(
        (&made["notes"], &made["machines"][0]["done"]),
        (&json!(1), &Value::Null)
    );
    assert_eq!(w.placed(ONE).await.as_deref(), Some("acme"), "live at once");
    assert_eq!(
        w.sql("SELECT group_concat(name || ':' || state) FROM projects"),
        "shop:listed"
    );
}

#[tokio::test]
async fn a_rename_changes_what_it_is_called_and_nothing_else() {
    let w = World::new("rename").await;
    let mut welcomes = w.machine("desk").await;
    w.make("~/code/acme").await;
    let at = w.home("desk").join("code/acme");
    w.session(ONE, &at.to_string_lossy(), "SessionStart").await;
    w.note("acme", "plan", "doc").await;
    w.hide("secret").await;
    let limited = key(&w.store, Grant::OWNER).await;
    w.run(r#"UPDATE tokens SET workspaces = '["acme"]', updated_at = 2"#)
        .await;

    let rename = "/manage/workspaces/acme/rename";
    let (status, row) = w.post(rename, json!({ "name": " The Shop " })).await;
    assert_eq!(status, 200, "{row}");
    assert_eq!(
        (&row["id"], &row["name"], &row["usual"]),
        (&json!("acme"), &json!("The Shop"), &json!("~/code/acme"))
    );
    assert_eq!(w.placed(ONE).await.as_deref(), Some("acme"));
    assert!(w.hub.private().holds("acme", Some("secret")));
    let (status, note) = w.get("/notes/acme/plan").await;
    assert_eq!((status, &note["title"]), (200, &json!("Plan")), "{note}");
    while let Ok(told) = welcomes.try_recv() {
        assert!(told.is_empty() || told == ["acme"], "{told:?}");
    }

    // the key held to it sees it still, and may not manage it
    let (status, snapshot) = w
        .send(&limited, Method::GET, "/snapshot", Value::Null)
        .await;
    assert_eq!((status, &snapshot["workspaces"]), (200, &json!(["acme"])));
    assert_eq!(snapshot["workspace_names"], json!({ "acme": "The Shop" }));
    for (method, path) in [
        (Method::GET, "/manage/workspaces"),
        (Method::GET, "/manage/workspaces/acme"),
        (Method::GET, "/manage/workspace-check?on=desk&name=x"),
        (Method::GET, "/manage/directory?host=desk&path=~/x"),
        (Method::GET, "/manage/workspaces/acme/notes"),
        (Method::POST, "/manage/workspaces/acme/look"),
        (Method::POST, "/manage/workspaces/acme/restore"),
    ] {
        let body = match path.ends_with("restore") {
            true => json!({ "confirm": "acme" }),
            false => json!({}),
        };
        let (status, said) = w.send(&limited, method, path, body).await;
        assert_eq!(status, 403, "{path}: {said}");
    }

    w.make("~/code/other").await;
    let long = "x".repeat(MAX_NAME + 1);
    for (to, status) in [("OTHER", 409), ("  ", 422), ("a\nb", 422), (&long, 422)] {
        let (got, said) = w.refused(rename, json!({ "name": to })).await;
        assert_eq!(got, status, "{to}: {said}");
    }
    let (status, _) = w
        .refused("/manage/workspaces/none/rename", json!({ "name": "x" }))
        .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn an_archived_workspace_rests_until_it_is_restored() {
    let w = World::new("archive").await;
    let _welcomes = w.machine("desk").await;
    w.make("~/code/acme").await;
    let at = w.home("desk").join("code/acme");
    w.session(ONE, &at.to_string_lossy(), "SessionStart").await;

    let archive = "/manage/workspaces/acme/archive";
    let (status, _) = w.refused(archive, json!({ "confirm": "Acme" })).await;
    assert_eq!(status, 422, "typed as it is");
    let (status, said) = w.refused(archive, json!({ "confirm": "acme" })).await;
    assert_eq!(status, 409);
    assert!(said.contains("1 session(s) work in acme"), "{said}");
    w.session(ONE, &at.to_string_lossy(), "SessionEnd").await;
    let (status, row) = w.post(archive, json!({ "confirm": "acme" })).await;
    assert_eq!(status, 200, "{row}");
    assert!(row["archived_at"].is_i64());
    assert!(w.hub.snapshot().await.unwrap().workspaces.is_empty());
    assert!(at.is_dir());

    // its identifier and its directory are taken still, and no machine is told anything
    let (_, said) = w.refused("/manage/workspaces", new("~/acme", "make")).await;
    assert!(said.contains("restore it instead"), "{said}");
    let (_, seen) = w
        .get("/manage/directory?host=desk&path=~/code/acme/x")
        .await;
    assert_eq!(seen["problem"], "it lies in the archived workspace acme");
    let path = "/manage/workspaces/acme/machines/desk";
    let (status, said) = w.refused(path, json!({ "do": "leave_out" })).await;
    assert!(status == 409 && said.contains("restore it first"), "{said}");

    let restore = "/manage/workspaces/acme/restore";
    let typed = json!({ "confirm": "acme" });
    for body in [json!({}), json!({ "confirm": "acm" })] {
        let (status, said) = w.refused(restore, body).await;
        assert_eq!(status, 422, "{said}");
    }
    assert!(w.hub.snapshot().await.unwrap().workspaces.is_empty());
    let (status, _) = w.post(restore, typed.clone()).await;
    assert_eq!(status, 200);
    assert_eq!(w.hub.snapshot().await.unwrap().workspaces, ["acme"]);
    let (status, _) = w.refused(restore, typed).await;
    assert_eq!(status, 409);
}

#[tokio::test]
async fn the_notes_of_a_workspace_are_one_archive() {
    let w = World::new("notes").await;
    let _desk = w.machine("desk").await;
    w.make("~/code/acme").await;
    let notes = "/api/v1/manage/workspaces/acme/notes";
    let read = || read(w.addr, &Method::GET, notes, Some("boot"), None);
    let (status, said) = read().await;
    assert_eq!(status, 404);
    assert!(said.contains("the workspace has no notes"), "{said}");
    w.note("acme", "plan-of-acme", "doc").await;
    w.note("other", "plan-of-other", "doc").await;
    let (status, zip) = read().await;
    assert_eq!(status, 200, "{zip}");
    assert!(zip.starts_with("PK") && zip.contains("plan-of-acme"));
    assert!(!zip.contains("plan-of-other"));
}

#[tokio::test]
async fn a_deletion_says_what_is_left_on_the_machines() {
    let w = World::new("delete").await;
    let _desk = w.machine("desk").await;
    let _lap = w.machine("lap").await;
    let _none = w.machine("none").await;
    let mut body = new("~/code/acme", "make");
    body["machines"]["lap"] = json!({ "do": "make" });
    let (status, made) = w.post("/manage/workspaces", body).await;
    assert_eq!(status, 201, "{made}");
    let at = w.home("desk").join("code/acme");
    fs::create_dir_all(at.join("shop/.git")).unwrap();
    w.note("acme", "one", "memory").await;
    w.store
        .exec(|conn| {
            for name in ["shop", "secret"] {
                registry::add(
                    conn,
                    "acme",
                    name,
                    &Actor::Panel(None),
                    registry::Origin::Created,
                    1,
                )
                .unwrap();
            }
        })
        .await
        .unwrap();
    w.hide("secret").await;
    fs::create_dir_all(w.dir.join("reports/acme")).unwrap();
    w.hub
        .send(Cmd::Dirs {
            host: "desk".into(),
            dirs: Dirs::from([("acme".into(), vec!["shop".into()])]),
        })
        .await
        .unwrap();

    let (_, view) = w.get("/manage/workspaces/acme").await;
    assert_eq!(
        (&view["stakes"]["projects"], &view["hidden"]),
        (&json!(2), &json!(1))
    );
    // NOTE: the caller does not show private projects: told that there is one, not which
    assert_eq!(view["stakes"]["notes"], json!({ "memory": 1 }));
    let states: Vec<&str> = view["machines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["in_use", "in_use", "not_there"]);
    assert_eq!(
        view["machines"][0]["facts"]["directories"][0]["name"], "shop",
        "asked now"
    );
    w.away("lap").await;

    let delete = "/manage/workspaces/acme/delete";
    let (status, _) = w
        .refused(delete, json!({ "confirm": "", "unsync": true }))
        .await;
    assert_eq!(status, 422);
    let (status, _) = w.refused(delete, json!({ "confirm": "acme" })).await;
    assert_eq!(status, 422, "what becomes of the sync has to be said");
    let (status, done) = w
        .post(delete, json!({ "confirm": "acme", "unsync": true }))
        .await;
    assert_eq!(status, 200, "{done}");
    assert_eq!(done["left"][0]["path"], as_told(&at));
    assert_eq!(done["left"][1]["host"], "lap", "one that is off has it too");
    assert_eq!(done["left"].as_array().unwrap().len(), 2);
    assert!(
        at.join("shop/.git").is_dir(),
        "nothing on a disk is touched"
    );
    assert!(!w.dir.join("reports/acme").exists());
    assert_eq!(w.sql("SELECT COUNT(*) || '' FROM notes"), "0");
    assert!(w.hub.snapshot().await.unwrap().workspaces.is_empty());
    // a session in what was private stays out of sight, one beside it is in no workspace
    w.session(ONE, &at.join("secret").to_string_lossy(), "SessionStart")
        .await;
    assert!(w.hub.private().holds("acme", Some("secret")));
    assert_eq!(w.placed(ONE).await.as_deref(), Some("acme"));
    let (status, _) = w.get("/manage/workspaces/acme").await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn every_machine_has_its_say_in_a_new_workspace() {
    let w = World::new("machines").await;
    let _desk = w.machine("desk").await;
    let _lap = w.machine("lap").await;
    let _pi = w.machine("pi").await;
    let _off = w.machine("off").await;
    w.away("off").await;
    let theirs = w.home("lap").join("code/clients");
    fs::create_dir_all(theirs.join("taxes-2024/.git")).unwrap();

    let check = "/manage/workspace-check?on=desk&directory=~/code/clients";
    let (status, found) = w.get(check).await;
    assert_eq!(status, 200, "{found}");
    assert_eq!(
        (&found["identifier"], &found["directory"], &found["usual"]),
        (&Value::Null, &Value::Null, &json!("~/code/clients"))
    );
    let states: Vec<(&str, &str)> = found["machines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["host"].as_str().unwrap(), m["state"].as_str().unwrap()))
        .collect();
    assert_eq!(
        states,
        [
            ("desk", "not_there"),
            ("lap", "found"),
            ("off", "waiting"),
            ("pi", "not_there")
        ]
    );
    assert_eq!(
        found["machines"][1]["facts"]["directories"][0]["name"],
        "taxes-2024"
    );

    // nothing is made where no machine can have it
    let mut body = new("~/code/clients", "leave_out");
    body["machines"]["lap"] = json!({ "do": "make" });
    let (status, said) = w.refused("/manage/workspaces", body.clone()).await;
    assert!(status == 409 && said.contains("lap: "), "{said}");
    body["machines"] = json!({ "off": { "do": "make" } });
    let (status, said) = w.refused("/manage/workspaces", body.clone()).await;
    assert!(
        status == 409 && said.contains("must be connected"),
        "{said}"
    );
    assert!(w.workspaces.kept_names().is_empty());

    // one that fails does not keep the others from it
    body["machines"] = json!({
        "desk": { "do": "make" },
        "lap": { "do": "make" },
        "off": { "do": "make" },
        "pi": { "do": "leave_out" },
    });
    let (status, made) = w.post("/manage/workspaces", body).await;
    assert_eq!(status, 201, "{made}");
    let on = |host: &str| {
        let all = made["machines"].as_array().unwrap();
        all.iter().find(|m| m["host"] == host).cloned().unwrap()
    };
    assert!(on("desk")["done"].is_string() && on("desk")["problem"].is_null());
    let said = on("lap")["problem"].to_string();
    assert!(said.contains("is there already"), "{said}");
    let said = on("off")["done"].to_string();
    assert!(said.contains("when it connects"), "{said}");

    // what is on lap may be anything: a session there is in no workspace, and is told
    w.until("clients", "lap", "found").await;
    let inside = theirs.join("taxes-2024").to_string_lossy().into_owned();
    {
        w.session_on("lap", ONE, &inside, "SessionStart").await;
        assert_eq!(w.placed(ONE).await, None);
        let told = w.workspaces.outside("lap", &inside);
        assert!(told.contains("Workspaces › clients"), "{told}");
    }
    assert_eq!(w.stands("clients", "pi").await.0, "left_out");
    assert_eq!(w.stands("clients", "off").await.0, "to_make");

    // the owner says that it is
    let path = "/manage/workspaces/clients/machines/lap";
    let (status, all) = w.post(path, json!({ "do": "use" })).await;
    assert_eq!(status, 200, "{all}");
    assert_eq!(w.stands("clients", "lap").await.0, "in_use");
    assert_eq!(w.placed(ONE).await.as_deref(), Some("clients"));
    let (status, said) = w.refused(path, json!({ "do": "leave_out" })).await;
    assert!(status == 409 && said.contains("stop them first"), "{said}");

    // the one that was off makes it as it comes
    let _off = w.machine("off").await;
    w.until("clients", "off", "in_use").await;
    assert!(w.home("off").join("code/clients").is_dir());
    // and one that was left out may have it after all
    let path = "/manage/workspaces/clients/machines/pi";
    let (status, all) = w.post(path, json!({ "do": "ask" })).await;
    assert_eq!(status, 200, "{all}");
    assert_eq!(w.stands("clients", "pi").await.0, "not_there");
    let desk = "/manage/workspaces/clients/machines/desk";
    let (status, said) = w.refused(desk, json!({ "do": "ask" })).await;
    assert!(status == 409 && said.contains("it is in"), "{said}");
    let (status, said) = w.refused(path, json!({ "do": "use" })).await;
    assert!(status == 409 && said.contains("there is no"), "{said}");
    // anywhere on it, by the same name
    let named = json!({ "do": "make", "path": "~/work/customers" });
    let (status, said) = w.refused(path, named).await;
    assert!(
        status == 422 && said.contains("is not called clients"),
        "{said}"
    );
    let (status, _) = w
        .post(path, json!({ "do": "make", "path": "~/work/clients" }))
        .await;
    assert_eq!(status, 200);
    assert!(w.home("pi").join("work/clients").is_dir());
    let (status, _) = w
        .refused(
            "/manage/workspaces/clients/machines/none",
            json!({ "do": "make" }),
        )
        .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_machine_that_comes_later_is_looked_at() {
    let w = World::new("later").await;
    let _desk = w.machine("desk").await;
    w.make("~/code/clients").await;
    fs::create_dir_all(w.home("late").join("code/clients/unrelated")).unwrap();
    let mut late = w.machine("late").await;
    w.until("clients", "late", "found").await;
    while let Ok(told) = late.try_recv() {
        assert!(told.is_empty(), "nothing there is served: {told:?}");
    }
    let _bare = w.machine("bare").await;
    w.until("clients", "bare", "not_there").await;

    // to be made, and somebody was there before
    let path = "/manage/workspaces/clients/machines/bare";
    w.away("bare").await;
    let (status, said) = w.post(path, json!({ "do": "make" })).await;
    assert_eq!(status, 200, "{said}");
    fs::create_dir_all(w.home("bare").join("code/clients/theirs")).unwrap();
    let _bare = w.machine("bare").await;
    w.until("clients", "bare", "found").await;

    // a machine that is forgotten takes its record along, and is asked about anew
    let path = "/manage/workspaces/clients/machines/late";
    w.post(path, json!({ "do": "use" })).await;
    let inside = w.home("late").join("code/clients/x");
    let at = || w.workspaces.locate("late", &inside.to_string_lossy());
    assert!(at().is_some());
    w.away("late").await;
    let (status, said) = w
        .send("boot", Method::DELETE, "/machines/late", json!({}))
        .await;
    assert_eq!(status, 200, "{said}");
    assert_eq!(at(), None);
    let _late = w.machine("late").await;
    w.until("clients", "late", "found").await;
}

#[tokio::test]
async fn a_directory_that_is_gone_is_found_again_and_no_other_taken() {
    let w = World::new("missing").await;
    let _welcomes = w.machine("desk").await;
    w.make("~/code/acme").await;
    let home = w.home("desk");
    let secret = home.join("code/acme/secret");
    fs::create_dir_all(&secret).unwrap();
    for other in ["work", "other/acme"] {
        fs::create_dir_all(home.join(other)).unwrap();
    }
    w.hide("secret").await;
    w.transcript(ONE, &secret.to_string_lossy(), "about the takeover")
        .await;
    let past = |private: bool| {
        let w = &w;
        async move {
            let (_, page) = w.get("/past").await;
            let (_, own) = w.get("/past?workspace=acme").await;
            let text = format!("{page} {own}");
            assert_eq!(text.contains("takeover"), !private, "{text}");
        }
    };
    past(true).await;

    let path = "/manage/workspaces/acme/machines/desk";
    let to = json!({ "do": "use", "path": "~/work/acme" });
    let other = json!({ "do": "use", "path": "~/other/acme" });
    let (status, said) = w.refused(path, other).await;
    assert!(status == 409 && said.contains("it is in"), "{said}");

    fs::rename(home.join("code/acme"), home.join("work/acme")).unwrap();
    let (status, _) = w.post("/manage/workspaces/acme/look", json!({})).await;
    assert_eq!(status, 200);
    assert_eq!(w.stands("acme", "desk").await.0, "missing");
    let (status, all) = w.post(path, to).await;
    assert_eq!(status, 200, "{all}");
    let (state, at, _) = w.stands("acme", "desk").await;
    assert_eq!(
        (state.as_str(), at.as_str()),
        ("in_use", &*as_told(&home.join("work/acme")))
    );
    // what ran where it was is the private project's still, and the workspace's
    past(true).await;
    w.run("DELETE FROM settings WHERE key = 'private.project'")
        .await;
    w.hub.settings_changed().await.unwrap();
    past(false).await;
    let session = w.home("desk").join("work/acme/secret");
    w.session(ONE, &session.to_string_lossy(), "SessionStart")
        .await;
    assert_eq!(w.placed(ONE).await.as_deref(), Some("acme"));
}

#[cfg(unix)]
#[tokio::test]
async fn a_directory_behind_a_link_is_one_directory() {
    let w = World::new("link").await;
    let real = w.dir.join("disk/code/acme");
    fs::create_dir_all(real.join("shop")).unwrap();
    fs::create_dir_all(w.home("desk")).unwrap();
    std::os::unix::fs::symlink(w.dir.join("disk/code"), w.home("desk").join("code")).unwrap();
    let _desk = w.machine("desk").await;
    let body = new("~/code/acme", "use");
    let (status, made) = w.post("/manage/workspaces", body).await;
    assert_eq!(status, 201, "{made}");
    // NOTE: Claude Code names the directory it runs in by where the link leads
    w.session(ONE, &real.join("shop").to_string_lossy(), "SessionStart")
        .await;
    assert_eq!(w.placed(ONE).await.as_deref(), Some("acme"));
    let other = w.home("desk").join("acme2");
    std::os::unix::fs::symlink(&real, &other).unwrap();
    let again = new("~/acme2", "use");
    let (status, said) = w.refused("/manage/workspaces", again).await;
    assert!(
        status == 409 && said.contains("directory of the workspace acme"),
        "{said}"
    );
    // a link that is made later is the same directory too
    let _lap = w.machine("lap").await;
    let mut body = new("~/other", "make");
    body["machines"] = json!({ "lap": { "do": "make" } });
    w.post("/manage/workspaces", body).await;
    let moved = w.dir.join("disk/other");
    fs::rename(w.home("lap").join("other"), &moved).unwrap();
    std::os::unix::fs::symlink(&moved, w.home("lap").join("other")).unwrap();
    w.post("/manage/workspaces/other/look", json!({})).await;
    let inside = moved.join("x").to_string_lossy().into_owned();
    assert_eq!(
        w.workspaces.locate("lap", &inside),
        Some(("other".into(), Some("x".into())))
    );
}

#[tokio::test]
async fn a_path_of_its_own_counts_on_the_machine_it_was_picked_on() {
    let w = World::new("own-path").await;
    let _desk = w.machine("desk").await;
    let _lap = w.machine("lap").await;
    // NOTE: one disk under both machines here, so lap has the path as well
    let srv = w.dir.join("srv/data");
    fs::create_dir_all(&srv).unwrap();
    let body = new(&srv.to_string_lossy(), "use");
    let (status, made) = w.post("/manage/workspaces", body).await;
    assert_eq!(status, 201, "{made}");
    w.until("data", "lap", "found").await;
    let inside = srv.join("x").to_string_lossy().into_owned();
    assert_eq!(w.workspaces.of_host("lap"), []);
    assert_eq!(w.workspaces.of_host("desk").len(), 1);
    assert!(w.workspaces.locate("desk", &inside).is_some());
}

#[tokio::test]
async fn the_sync_carries_a_workspace_to_its_one_place() {
    let w = World::with("synced", true).await;
    let _desk = w.synced("desk").await;
    let _lap = w.synced("lap").await;
    let _solo = w.machine("solo").await;
    for host in ["lap", "solo"] {
        fs::create_dir_all(w.home(host).join("code/acme")).unwrap();
    }
    fs::create_dir_all(w.home("lap").join("elsewhere/acme")).unwrap();

    // one that would have it at another place is refused, the others go on
    let mut body = new("~/code/acme", "make");
    body["machines"]["lap"] = json!({ "do": "use", "path": "~/elsewhere/acme" });
    let (status, made) = w.post("/manage/workspaces", body).await;
    assert_eq!(status, 201, "{made}");
    let said = made["machines"][1]["problem"].to_string();
    assert!(said.contains("second copy"), "{said}");
    // the same place below the root is the same directory: nobody is asked
    w.until("acme", "lap", "in_use").await;
    // and without the sync it may be anything
    w.until("acme", "solo", "found").await;
    // where nothing has arrived yet, it is on its way
    let _late = w.synced("late").await;
    w.until("acme", "late", "arriving").await;
    fs::create_dir_all(w.home("late").join("code/acme")).unwrap();
    w.post("/manage/workspaces/acme/look", json!({})).await;
    assert_eq!(w.stands("acme", "late").await.0, "in_use");

    // gone there, it is found at the sync's place alone
    fs::remove_dir(w.home("late").join("code/acme")).unwrap();
    fs::create_dir_all(w.home("late").join("mine/acme")).unwrap();
    w.post("/manage/workspaces/acme/look", json!({})).await;
    assert_eq!(w.stands("acme", "late").await.0, "missing");
    let path = "/manage/workspaces/acme/machines/late";
    let (status, said) = w
        .refused(path, json!({ "do": "use", "path": "~/mine/acme" }))
        .await;
    assert!(status == 409 && said.contains("second copy"), "{said}");
    let (status, _) = w.post(path, json!({ "do": "leave_out" })).await;
    assert_eq!(status, 200);
    w.post("/manage/workspaces/acme/look", json!({})).await;
    assert_eq!(
        w.stands("acme", "late").await.0,
        "left_out",
        "it stays said"
    );
}

#[tokio::test]
async fn workspaces_of_the_configuration_are_there_where_they_are() {
    let w = World::new("migrated").await;
    let _desk = w.machine("desk").await;
    let _lap = w.machine("lap").await;
    w.away("lap").await;
    fs::create_dir_all(w.home("desk").join("code/acme")).unwrap();
    let homes = |host: &str| Place {
        home: Some(w.home(host).to_string_lossy().into_owned()),
        root: None,
    };
    let machines = ["desk", "lap"].map(|host| (host.to_owned(), homes(host)));
    w.store
        .exec(move |conn| {
            conn.execute("INSERT INTO workspaces_owed (since) VALUES (1)", [])?;
            rows::migrate(conn, &["~/code/acme".into()], &machines, 1)
        })
        .await
        .unwrap()
        .unwrap();
    let keeper = Keeper::new(w.hub.clone(), w.store.clone(), w.workspaces.clone(), false);
    keeper.changed().await.unwrap();
    // both have it, until they say otherwise
    let of = |host: &str| w.workspaces.of_host(host).len();
    assert_eq!((of("desk"), of("lap")), (1, 1));
    keeper.tend(None, None).await.unwrap();
    assert_eq!(
        (of("desk"), of("lap")),
        (1, 1),
        "one that is off says nothing"
    );
    let _lap = w.machine("lap").await;
    w.until("acme", "lap", "not_there").await;
    assert_eq!((of("desk"), of("lap")), (1, 0));
}

#[tokio::test]
async fn a_note_that_waited_lands_in_an_archived_workspace_or_is_told_of() {
    let w = World::new("waited").await;
    let (_welcomes, mut said) = w.connect("desk", HostFeatures::default()).await;
    w.make("~/code/acme").await;
    let at = w
        .home("desk")
        .join("code/acme")
        .to_string_lossy()
        .into_owned();
    w.session(ONE, &at, "SessionStart").await;
    w.session(ONE, &at, "SessionEnd").await;
    let who = || Who {
        session: Some(ONE.into()),
        pid: None,
        cwd: Some(at.clone()),
    };
    let note = |title: &str| Call::Note {
        who: who(),
        op: NoteOp::Progress {
            text: title.into(),
            issue: None,
            project: None,
        },
    };
    let (status, _) = w
        .post(
            "/manage/workspaces/acme/archive",
            json!({ "confirm": "acme" }),
        )
        .await;
    assert_eq!(status, 200);
    w.hub
        .send(Cmd::Queued {
            host: "desk".into(),
            call: note("while it was off"),
            at: now_ms(),
        })
        .await
        .unwrap();
    for _ in 0..200 {
        if w.sql("SELECT COUNT(*) || '' FROM notes_named WHERE workspace = 'acme'") == "1" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert_eq!(w.sql("SELECT workspace FROM notes_named"), "acme");
    let (status, _) = w
        .post(
            "/manage/workspaces/acme/delete",
            json!({ "confirm": "acme", "unsync": false }),
        )
        .await;
    assert_eq!(status, 200);
    w.hub
        .send(Cmd::Queued {
            host: "desk".into(),
            call: note("too late"),
            at: now_ms(),
        })
        .await
        .unwrap();
    let asks = || Call::Inject {
        who: who(),
        what: Injection::Prompt { since: None },
    };
    w.hub
        .send(Cmd::Call {
            host: "desk".into(),
            id: 5,
            call: asks(),
        })
        .await
        .unwrap();
    let told = said.recv().await.unwrap().unwrap();
    assert!(told.contains("1 note(s)"), "{told}");
    w.hub
        .send(Cmd::Call {
            host: "desk".into(),
            id: 6,
            call: asks(),
        })
        .await
        .unwrap();
    assert!(said.recv().await.unwrap().is_err(), "told once");
}

#[tokio::test]
async fn what_someone_does_is_noted_with_who_it_was() {
    let w = World::new("actors").await;
    let _welcomes = w.machine("desk").await;
    w.make("~/code/acme").await;
    let at = w.home("desk").join("code/acme");
    w.session(ONE, &at.to_string_lossy(), "SessionStart").await;
    let phone = key(&w.store, Grant::OWNER).await;
    let send = |method: Method, path: &'static str, body: Value| {
        let (w, phone) = (&w, phone.clone());
        async move {
            let (status, said) = w.send(&phone, method, path, body).await;
            assert!(status < 300, "{path}: {status} {said}");
            said
        }
    };
    // who the row `t` of a table says did it
    let by = |table: &str, column: &str| {
        w.sql(&format!(
            "SELECT group_concat(a.kind || coalesce(':' || a.name, ''), ' ' ORDER BY t.id) FROM {table} t
                JOIN actors_named a ON a.id = t.{column}"
        ))
    };

    // a note: the panel's to whoever reads it, the device's in its row
    let body = json!({ "kind": "issue", "title": "Plan", "body": "do it" });
    let said = send(Method::PUT, "/notes/acme/plan", body).await;
    assert_eq!(
        (&said["note"]["created_by"], &said["note"]["updated_by"]),
        (&json!("panel"), &json!("panel"))
    );
    let op = json!({ "op": "issue_update", "slug": "plan", "status": "closed" });
    send(Method::POST, "/notes/acme/plan/op", op).await;
    assert_eq!(by("notes", "created_by_id"), "panel:test");
    assert_eq!(by("notes", "archived_by_id"), "panel:test");

    // a project, its notes and its return, a setting, a message, the workspace
    let make = json!({ "workspace": "acme", "name": "shop", "machines": { "desk": "make" } });
    send(Method::POST, "/manage/projects", make).await;
    assert_eq!(by("projects", "created_by_id"), "panel:test");
    let body = json!({ "kind": "memory", "title": "Till", "body": "x", "project": "shop" });
    let (status, _) = w.send("boot", Method::PUT, "/notes/acme/till", body).await;
    assert_eq!(status, 200);
    let remove = json!({ "confirm": "shop", "notes": { "action": "archive" }, "directory": { "where": "keep" } });
    send(Method::POST, "/manage/projects/acme/shop/remove", remove).await;
    assert_eq!(by("notes", "created_by_id"), "panel:test panel");
    assert_eq!(by("notes", "archived_by_id"), "panel:test panel:test");
    send(
        Method::PUT,
        "/settings/composer.wrap",
        json!({ "value": false }),
    )
    .await;
    assert_eq!(by("settings", "updated_by_id"), "panel:test");
    let told = format!("/sessions/{ONE}/messages");
    let (status, said) = w
        .send(
            &phone,
            Method::POST,
            &told,
            json!({ "text": "look at the till" }),
        )
        .await;
    assert_eq!(status, 200, "{said}");
    assert_eq!(by("session_messages", "sent_by_id"), "panel:test");
    assert_eq!(said["message"]["from_session"], Value::Null);
    w.session(ONE, &at.to_string_lossy(), "SessionEnd").await;
    let typed = json!({ "confirm": "acme" });
    send(Method::POST, "/manage/workspaces/acme/archive", typed).await;
    assert_eq!(by("workspaces", "archived_by_id"), "panel:test");
}

#[tokio::test]
async fn a_note_from_a_shell_is_the_machine_s_and_names_no_one() {
    let w = World::new("shell").await;
    let (_welcomes, mut said) = w.connect("desk", HostFeatures::default()).await;
    w.make("~/code/acme").await;
    let at = w.home("desk").join("code/acme");
    let who = Who {
        session: None,
        pid: None,
        cwd: Some(at.to_string_lossy().into_owned()),
    };
    let op = NoteOp::IssueAdd {
        title: "From the shell".into(),
        body: None,
        project: None,
        priority: None,
    };
    w.hub
        .send(Cmd::Call {
            host: "desk".into(),
            id: 1,
            call: Call::Note { who, op },
        })
        .await
        .unwrap();
    said.recv().await.unwrap().unwrap();
    let (_, note) = w.get("/notes/acme/from-the-shell").await;
    assert_eq!(note["title"], "From the shell", "{note}");
    assert_eq!(note["created_by"], Value::Null);
    assert_eq!(
        w.sql(
            "SELECT a.kind || ' ' || a.name FROM notes n JOIN actors_named a ON a.id = n.created_by_id"
        ),
        "machine desk"
    );
}
