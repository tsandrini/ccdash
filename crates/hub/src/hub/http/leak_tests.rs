//! What a token limited to some workspaces is told of the others: nothing.
//!
//! A hub is seeded with two workspaces whose every name carries a marker
//! (projects, sessions, titles, prompts, notes, reports, units, paths,
//! settings, shells, attachments, instructions), and with a session, a
//! shell, a draft, an attachment and a skill for everywhere that stand in
//! no workspace. A key limited to the
//! first workspace then reads every `GET` of the route table and the
//! stream: no body may hold the second workspace's marker, one of its
//! ids, or what stands in no workspace. A route that takes an id is asked
//! with the second workspace's, which must answer exactly as an id the hub
//! does not have.
//!
//! The walk goes over the table, so a new route is covered without being
//! listed here: one that takes a parameter fails until [`World::asks`]
//! knows what to put there, and one the owner reads nothing of the second
//! workspace in fails until the seed puts something there or it is listed
//! in [`NAMELESS`] (and in `docs/security.md`, which says why it stays).
//!
//! What leaves the hub outside `/api/v1` is held to a token's workspaces
//! too: the Web Push notices and their buttons (`crates/data/src/push.rs`, `/act`).
//! The seed's hub notifies through a sender that keeps every message
//! instead of posting it, and the last test reads what the device of each
//! key was sent and presses its buttons.

use std::collections::{BTreeMap, BTreeSet};

use axum::http::Method;
use tokio::sync::watch;

use super::{
    super::routes::{call, read},
    listener::Listener,
    *,
};
use crate::{
    actors::Actor,
    completion::{Listed, PathEntry},
    directory::{Below, DirectoryFacts},
    fsx::Scratch,
    harness,
    hub::{
        core::{Cmd, Input, Notes, tests::recorded},
        projects as registry,
    },
    knowledge::{self, Upsert},
    model::{HostFeatures, Skill, SkillScope, Update},
    notify::{self, Composer, Delays, Note},
    protocol::{Call, ToCollector, Who},
    push,
    visibility::{Private, Viewer},
    wire::{Envelope, Source},
    workspace::{
        Place, SeenUnit, Transfer, UnitKind, UnitState, UnitStatus, WorkspaceStatus, setup, traffic,
    },
    worktrees::Worktree,
};

/// In every name of the first workspace: what the limited key sees.
pub(super) const MINE: &str = "alfaok";
/// In every name of the second workspace: never in an answer.
const THEIRS: &str = "zqbravo";
/// In every name of what stands in no workspace: never in an answer.
const NOWHERE: &str = "zqnowhere";
/// In the names the hub has nothing of.
const GHOST: &str = "zqghost";

const HOST: &str = "desk";
const ROOT: &str = "/home/u/code";

/// The sessions' ids: a transcript's name is a UUID, so they carry no
/// marker and are looked for by themselves.
const MINE_LIVE: &str = "a1111111-1111-4111-8111-111111111111";
const MINE_PAST: &str = "a2222222-2222-4222-8222-222222222222";
const THEIRS_LIVE: &str = "b1111111-1111-4111-8111-111111111111";
const AGENT: &str = "a5e1f00d5e1f00d5e";
const THEIRS_PAST: &str = "b2222222-2222-4222-8222-222222222222";
const NOWHERE_LIVE: &str = "c1111111-1111-4111-8111-111111111111";
const GHOST_SESSION: &str = "d1111111-1111-4111-8111-111111111111";
/// A session in the first workspace's private project: only the last
/// test starts it.
const SECRET_LIVE: &str = "e1111111-1111-4111-8111-111111111111";

const MINE_FILE: &str = "aaaaaaaaaaaaaaaaaaaaaaaa";
const THEIRS_FILE: &str = "bbbbbbbbbbbbbbbbbbbbbbbb";
const NOWHERE_FILE: &str = "cccccccccccccccccccccccc";
const GHOST_FILE: &str = "dddddddddddddddddddddddd";

const MINE_SHELL: &str = "aaaaaaaaaaaa";
const THEIRS_SHELL: &str = "bbbbbbbbbbbb";
const NOWHERE_SHELL: &str = "cccccccccccc";
const GHOST_SHELL: &str = "dddddddddddd";
/// The id of no entry of the harness.
const GHOST_ENTRY: &str = "987654";

/// The `GET` routes that name nothing of any workspace, so the walk finds
/// nothing of the second one in the owner's answer either. Each has its
/// line in `docs/security.md` ("What a limit leaves as it is").
const NAMELESS: &[(&str, &str)] = &[
    ("/me", "the caller itself"),
    ("/here", "the machine the request comes from"),
    (
        "/limits",
        "the account's limits: one figure for all the work",
    ),
    (
        "/store",
        "the hub's database as a whole: its size and counts",
    ),
    ("/push", "the devices and their notifications"),
    ("/tokens", "the devices and keys"),
];

/// Reads beyond the table's own paths: the filters and searches that
/// name a workspace or look for its words. Each is asked with the second
/// workspace's name and must answer as for a name the hub does not have.
const PROBES: &[&str] = &[
    "/past?workspace={ws}",
    "/past?q={ws}",
    "/past?project={ws}/{ws}-app",
    "/prompts?workspace={ws}",
    "/prompts?q={ws}",
    "/history?workspace={ws}",
    "/analytics?workspace={ws}",
    "/notes?workspace={ws}",
    "/notes?q={ws}",
    "/notes?project={ws}-app",
    "/progress?workspace={ws}",
    "/progress?q={ws}",
    "/progress?project={ws}/{ws}-app",
    "/progress?issue={ws}-issue",
    "/reports?workspace={ws}",
    "/reports?project={ws}-app",
    "/reports?q={ws}",
    "/projects?workspace={ws}",
    "/settings?workspace={ws}",
    "/settings?workspace={ws}&project={ws}-app",
    "/skills?host=desk&workspace={ws}",
];

/// The name of a workspace's project.
fn app(ws: &str) -> String {
    format!("{ws}-app")
}

/// Where a workspace's project is on the machine.
fn cwd(ws: &str) -> String {
    format!("{ROOT}/{ws}/{}", app(ws))
}

/// A workspace's unit of the workspace sync.
fn unit(ws: &str) -> String {
    format!("{ws}/{}", app(ws))
}

/// One question in three forms: for the first workspace, for the second,
/// and for names the hub has nothing of. `names` are what a question's
/// own words put into its answer (an id echoed in a refusal), blanked
/// before two answers are compared.
pub(super) struct Ask {
    pub(super) mine: String,
    theirs: String,
    ghost: String,
    names: Vec<String>,
    /// What the first form answers.
    ok: u16,
    /// Whether the owner's answer for the second workspace differs from
    /// the one for a name the hub has nothing of (false: the route says
    /// the same of both).
    told_apart: bool,
    /// What the limited key is answered for the second workspace's, when
    /// that is a refusal.
    refused: Option<u16>,
}

impl Ask {
    /// `template` with `{ws}` as each workspace's marker.
    fn named(template: &str) -> Self {
        Self {
            mine: template.replace("{ws}", MINE),
            theirs: template.replace("{ws}", THEIRS),
            ghost: template.replace("{ws}", GHOST),
            names: vec![THEIRS.into(), GHOST.into()],
            ok: 200,
            told_apart: true,
            refused: None,
        }
    }

    /// `template` with `{id}` as each of the three ids.
    fn with(template: &str, mine: &str, theirs: &str, ghost: &str) -> Self {
        Self {
            mine: template.replace("{id}", mine),
            theirs: template.replace("{id}", theirs),
            ghost: template.replace("{id}", ghost),
            names: vec![theirs.into(), ghost.into()],
            ok: 200,
            told_apart: true,
            refused: Some(404),
        }
    }

    fn answers(mut self, ok: u16) -> Self {
        self.ok = ok;
        self
    }

    fn refused(mut self, status: u16) -> Self {
        self.refused = Some(status);
        self
    }

    fn the_same_for_all(mut self) -> Self {
        self.told_apart = false;
        self
    }

    /// `text` without this question's own names.
    fn blank(&self, text: &str) -> String {
        self.names
            .iter()
            .fold(text.to_owned(), |text, name| text.replace(name, "#"))
    }
}

/// The seeded hub and the keys that read it.
pub(super) struct World {
    pub(super) addr: std::net::SocketAddr,
    store: Store,
    // NOTE: after `store`, so the database is closed before its directory goes
    _dir: Scratch,
    hub: Hub,
    /// Sees everything.
    pub(super) owner: String,
    /// Every permission, limited to the first workspace.
    pub(super) limited: String,
    limited_id: i64,
    /// What must be in none of the limited key's answers.
    forbidden: Vec<String>,
    /// The notes' slugs, the launches', the conflicts' and the harness
    /// entries' ids, per marker.
    ids: BTreeMap<(&'static str, &'static str), String>,
    /// Every notification the hub would have sent, per device.
    sent: push::Recorder,
    /// The notifications that wait or are shown, with each prompt's own
    /// secret: what no device is ever sent.
    notes: watch::Receiver<Vec<Note>>,
}

impl World {
    fn id(&self, ws: &'static str, what: &'static str) -> &str {
        self.ids
            .get(&(ws, what))
            .unwrap_or_else(|| panic!("the seed has no {what} of {ws}"))
    }

    /// What to ask a route that takes a parameter with. None for a path
    /// this does not know: the walk fails there, so a new route with a
    /// parameter is given its ids here.
    pub(super) fn asks(&self, path: &str) -> Option<Ask> {
        let id = |what: &'static str| (self.id(MINE, what), self.id(THEIRS, what));
        Some(match path {
            "/sessions/{id}" => Ask::with(path, MINE_LIVE, THEIRS_LIVE, GHOST_SESSION),
            // NOTE: every seeded session has a subagent of this id
            "/sessions/{id}/agents/{agent}" => {
                let path = path.replace("{agent}", AGENT);
                Ask::with(&path, MINE_LIVE, THEIRS_LIVE, GHOST_SESSION)
            }
            "/past/{id}" | "/past/{id}/conversation" => {
                Ask::with(path, MINE_PAST, THEIRS_PAST, GHOST_SESSION)
            }
            "/launches/{id}" => {
                let (mine, theirs) = id("launch");
                Ask::with(path, mine, theirs, "0000000000000000")
            }
            "/attachments/{id}" => Ask::with(path, MINE_FILE, THEIRS_FILE, GHOST_FILE),
            "/harness/{id}" => {
                let (mine, theirs) = id("harness");
                Ask::with(path, mine, theirs, GHOST_ENTRY)
            }
            "/harness/found/{id}" => {
                let (mine, theirs) = id("found");
                Ask::with(path, mine, theirs, GHOST_ENTRY)
            }
            "/graph" => Ask::named("/graph?workspace={ws}").refused(400),
            // NOTE: a workspace's skills are listed for the workspace asked for
            "/skills" => Ask::named("/skills?host=desk&workspace={ws}"),
            // NOTE: the stand-in machine has every directory: only the hub can refuse one
            "/paths" => Ask::named("/paths?host=desk&workspace={ws}").refused(404),
            "/notes/{workspace}/{slug}" => {
                let (mine, theirs) = id("note");
                let mut ask = Ask::named("/notes/{ws}/{slug}");
                ask.mine = ask.mine.replace("{slug}", mine);
                ask.theirs = ask.theirs.replace("{slug}", theirs);
                ask.ghost = ask.ghost.replace("{slug}", &theirs.replace(THEIRS, GHOST));
                ask.refused(404)
            }
            "/reports/{workspace}/{slug}/file" | "/reports/{workspace}/{slug}/view" => {
                Ask::named(&path.replace("{workspace}", "{ws}").replace("{slug}", "{ws}-report"))
                    .refused(404)
            }
            "/manage/projects/{workspace}/{name}" => Ask::named("/manage/projects/{ws}/{ws}-app").refused(404),
            "/manage/directories/{workspace}" => Ask::named("/manage/directories/{ws}").refused(404),
            "/manage/project-check" => {
                Ask::named("/manage/project-check?workspace={ws}&name={ws}-app").refused(404)
            }
            // NOTE: the hub's repository of the unit is empty: git has nothing to bundle
            "/manage/projects/{workspace}/{name}/bundle" => {
                Ask::named("/manage/projects/{ws}/{ws}-app/bundle").answers(409).refused(404)
            }
            "/manage/projects/{workspace}/{name}/notes" => {
                Ask::named("/manage/projects/{ws}/{ws}-app/notes").refused(404)
            }
            "/worktrees/changes" => Ask::named(&format!(
                "/worktrees/changes?host={HOST}&path={ROOT}/{{ws}}/{{ws}}-app/.claude/worktrees/{{ws}}-wt"
            ))
            .answers(409)
            .refused(404),
            "/workspace/history/{*unit}" => {
                Ask::named("/workspace/history/{ws}/{ws}-app").the_same_for_all().refused(404)
            }
            "/workspace/conflicts/{id}/blob" => {
                let (mine, theirs) = id("conflict");
                Ask::with(
                    "/workspace/conflicts/{id}/blob?side=mine",
                    mine,
                    theirs,
                    "987654",
                )
                .answers(404)
            }
            _ => return None,
        })
    }

    /// The marker or id of `forbidden` that `text` holds, if any.
    fn leak(&self, text: &str) -> Option<&str> {
        let text = text.to_lowercase();
        self.forbidden
            .iter()
            .find(|needle| text.contains(needle.as_str()))
            .map(String::as_str)
    }

    pub(super) async fn get(&self, key: &str, path: &str) -> (u16, String) {
        read(
            self.addr,
            &Method::GET,
            &format!("/api/v1{path}"),
            Some(key),
            None,
        )
        .await
    }

    async fn send(&self, key: &str, method: Method, path: &str, body: Value) -> (u16, String) {
        read(
            self.addr,
            &method,
            &format!("/api/v1{path}"),
            Some(key),
            Some(body),
        )
        .await
    }

    /// The owner's write that seeds something: it must work.
    async fn owner_puts(&self, method: Method, path: &str, body: Value) -> Value {
        let (status, answer) = call(
            self.addr,
            &method,
            &format!("/api/v1{path}"),
            Some(&self.owner),
            Some(body),
        )
        .await;
        assert!(
            (200..300).contains(&status),
            "seeding {method} {path}: {status} {answer}"
        );
        answer
    }

    /// Seeds an instruction of the harness in the workspace `ws`, every
    /// text of it with the workspace's marker: its id.
    async fn instruction(&self, ws: &str, name: &str) -> i64 {
        let made = self
            .owner_puts(
                Method::POST,
                "/harness",
                json!({
                    "kind": "instruction",
                    "scope": { "at": "workspace", "workspace": ws },
                    "name": name,
                    "files": [{ "path": format!("{name}.md"), "content": format!("{ws} rule\n") }],
                    "note": format!("{ws} note"),
                }),
            )
            .await;
        made["entry"]["id"].as_i64().unwrap()
    }

    /// Checks one question's three forms: the limited key reads the first
    /// workspace's, is told nothing of the second's, and is answered for
    /// the second's as for names the hub has nothing of.
    async fn check(&self, what: &str, ask: &Ask) {
        let (status, body) = self.get(&self.limited, &ask.mine).await;
        assert_eq!(
            status, ask.ok,
            "{what}: GET {} as the limited key: {body}",
            ask.mine
        );
        if let Some(found) = self.leak(&body) {
            panic!("LEAK in GET {}: the limited key reads {found:?}", ask.mine);
        }
        let theirs = self.get(&self.limited, &ask.theirs).await;
        let ghost = self.get(&self.limited, &ask.ghost).await;
        if let Some(found) = self.leak(&ask.blank(&theirs.1)) {
            panic!(
                "LEAK in GET {}: the limited key reads {found:?} beyond its own question",
                ask.theirs
            );
        }
        assert_eq!(
            (theirs.0, ask.blank(&theirs.1)),
            (ghost.0, ask.blank(&ghost.1)),
            "LEAK in GET {}: the limited key is answered otherwise than for {}, \
            which the hub has nothing of",
            ask.theirs,
            ask.ghost
        );
        if let Some(refused) = ask.refused {
            assert_eq!(
                theirs.0, refused,
                "{what}: GET {} as the limited key: {}",
                ask.theirs, theirs.1
            );
        }
        // the second workspace's id is real: the owner is answered otherwise
        let known = self.get(&self.owner, &ask.theirs).await;
        let unknown = self.get(&self.owner, &ask.ghost).await;
        assert_eq!(
            (known.0, ask.blank(&known.1)) != (unknown.0, ask.blank(&unknown.1)),
            ask.told_apart,
            "{what}: the seed's {} and {} answer the owner {} and {}: the walk proves nothing here",
            ask.theirs,
            ask.ghost,
            known.0,
            unknown.0
        );
    }
}

fn envelope(source: Source, ts: i64, payload: Value) -> Envelope {
    Envelope {
        v: 1,
        source,
        ts,
        pid: None,
        remote_id: None,
        applied_title: None,
        launch: None,
        project: None,
        started_by: None,
        branch: Some("main".into()),
        private: false,
        payload,
    }
}

/// A session of `ws` (its marker) in `cwd`, as its hooks report it: the
/// start, its name, a prompt.
async fn session(hub: &Hub, id: &str, ws: &str, cwd: &str, ts: i64) {
    let hook = |at: i64, event: &str, extra: Value| {
        let mut payload = json!({ "session_id": id, "cwd": cwd, "hook_event_name": event });
        payload
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        envelope(Source::Hook, at, payload)
    };
    let name = envelope(
        Source::Statusline,
        ts + 1,
        json!({
            "session_id": id,
            "cwd": cwd,
            "session_name": format!("{ws} title"),
            "model": { "id": "claude-opus-5-5", "display_name": "Opus" },
            "cost": { "total_cost_usd": 1.5, "total_lines_added": 3, "total_lines_removed": 1 },
            "context_window": { "used_percentage": 12.0 },
        }),
    );
    for envelope in [
        hook(ts, "SessionStart", json!({ "source": "startup" })),
        name,
        hook(
            ts + 2,
            "UserPromptSubmit",
            json!({ "prompt": format!("{ws} prompt of a session"), "permission_mode": "default" }),
        ),
        hook(
            ts + 2,
            "PreToolUse",
            json!({ "tool_name": "Agent", "tool_input": { "subagent_type": "Explore",
                "description": format!("{ws} agent"), "prompt": format!("{ws} task") } }),
        ),
        hook(
            ts + 2,
            "SubagentStart",
            json!({ "agent_id": AGENT, "agent_type": "Explore" }),
        ),
    ] {
        hub.send(Cmd::Input(HOST.into(), Input::Envelope(envelope)))
            .await
            .unwrap();
    }
}

/// The transcript of a past session of `ws`, as the state sync holds it.
fn transcript(ws: &str, cwd: &str) -> Vec<u8> {
    let lines = [
        json!({ "type": "user", "timestamp": "2026-10-20T10:00:00Z", "cwd": cwd,
            "gitBranch": "main", "version": "2.1.312", "entrypoint": "cli",
            "promptSource": "typed",
            "message": { "role": "user", "content": format!("{ws} prompt of the past") } }),
        json!({ "type": "assistant", "timestamp": "2026-10-20T10:01:00Z",
            "message": { "model": "claude-opus-5-5",
                "content": [{ "type": "text", "text": format!("{ws} reply of the past") }] } }),
        json!({ "type": "ai-title", "aiTitle": format!("{ws} title of the past") }),
    ];
    let mut data = Vec::new();
    for line in lines {
        data.extend(serde_json::to_vec(&line).unwrap());
        data.push(b'\n');
    }
    data
}

/// What the machine has in `dir`: the workspaces in the root, in each its
/// project and its private one, and in any other a name that says where.
fn path_names(dir: &str) -> Vec<String> {
    match dir.strip_prefix(ROOT).map(|rest| rest.trim_matches('/')) {
        Some("") => vec![MINE.into(), THEIRS.into()],
        Some(ws) if !ws.contains('/') => vec![app(ws), format!("{ws}-secret")],
        _ => vec![format!("in-{}", dir.replace('/', "-"))],
    }
}

/// What the machine has at `dir` when it is asked about a directory: in
/// each workspace its project and one that is none yet.
fn directory_at(dir: &str) -> DirectoryFacts {
    let rest = dir.strip_prefix(ROOT).unwrap_or(dir).trim_matches('/');
    let (ws, name) = rest.split_once('/').unwrap_or((rest, ""));
    let names = [app(ws), format!("{ws}-extra")];
    if !name.is_empty() {
        return DirectoryFacts {
            exists: names.iter().any(|n| n == name),
            ..DirectoryFacts::default()
        };
    }
    DirectoryFacts {
        exists: true,
        directories: names.map(|name| Below { name, git: false }).to_vec(),
        ..DirectoryFacts::default()
    }
}

/// What a machine's collector is asked while the test runs: answered
/// with an error at once, so no request waits for its timeout.
fn stand_in(hub: Hub, mut rx: tokio::sync::mpsc::Receiver<ToCollector>) {
    tokio::spawn(async move {
        while let Some(message) = rx.recv().await {
            let error = Some("the stand-in machine does nothing".to_owned());
            let answer = match message {
                ToCollector::ProjectAsk { id, .. } => Cmd::ProjectAnswer {
                    host: HOST.into(),
                    id,
                    facts: None,
                    done: None,
                    error,
                },
                ToCollector::WorktreeAsk { id, .. } => Cmd::WorktreeAnswer {
                    host: HOST.into(),
                    id,
                    changes: None,
                    done: None,
                    error,
                },
                ToCollector::DirectoryAsk { id, dir, .. } => Cmd::DirectoryAnswer {
                    host: HOST.into(),
                    id,
                    facts: Some(directory_at(&dir)),
                    done: None,
                    error: None,
                },
                ToCollector::PathAsk { id, dir, .. } => {
                    let names = path_names(&dir);
                    Cmd::PathAnswer {
                        host: HOST.into(),
                        id,
                        listed: Some(Listed {
                            // NOTE: a link out of the first workspace into the second
                            real: dir.replace(&format!("{}/aside", cwd(MINE)), &cwd(THEIRS)),
                            entries: names
                                .into_iter()
                                .map(|name| PathEntry { name, dir: true })
                                .collect(),
                            more: false,
                        }),
                        error: None,
                    }
                }
                ToCollector::Terminal { ask, .. } => Cmd::TerminalAnswer {
                    host: HOST.into(),
                    ask,
                    error,
                },
                _ => continue,
            };
            if hub.send(answer).await.is_err() {
                break;
            }
        }
    });
}

/// A hub with the two workspaces and what stands in none, served on
/// loopback behind the bootstrap token `boot`.
pub(super) async fn world(name: &str) -> World {
    let dir = Scratch::new(&format!("ccdash-leak-{name}"));
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    {
        // NOTE: each workspace's project and its private one
        let conn = rusqlite::Connection::open(dir.join("t.db")).unwrap();
        for ws in [MINE, THEIRS] {
            for name in [app(ws), format!("{ws}-secret")] {
                registry::add(
                    &conn,
                    ws,
                    &name,
                    &Actor::Panel(None),
                    registry::Origin::Created,
                    1,
                )
                .unwrap();
            }
        }
        // NOTE: nothing is due before a test says so: a note goes out once, and a device
        // that subscribes later (a slow machine) is never sent it
        for wait in ["notify.delay_secs", "notify.desk_delay_secs"] {
            crate::settings::seed(&conn, wait, json!(3600), 1).unwrap();
        }
    }
    let workspaces = recorded(&[
        (MINE, &[(HOST, &format!("{ROOT}/{MINE}"))]),
        (THEIRS, &[(HOST, &format!("{ROOT}/{THEIRS}"))]),
    ]);
    let repos =
        Arc::new(wshub::Repos::open(&dir.join("workspace"), setup::Travels::UNITS).unwrap());
    // NOTE: the composer started long ago: what the seed opens notifies
    let (notes_tx, notes) = watch::channel(Vec::new());
    let delays = Delays::new(3, 15, 120);
    let hub = Hub::spawn(
        "hub".into(),
        "http://hub".into(),
        workspaces.clone(),
        store.clone(),
        Some(Notes {
            composer: Composer::new("http://hub".into(), 0),
            delays: delays.clone(),
            tx: notes_tx,
        }),
        0,
        Some(repos.clone()),
        BTreeMap::new(),
        true,
    );
    let (push, sent) = push::Push::recording(
        &dir,
        store.clone(),
        hub.private_changes(),
        workspaces.clone(),
    );
    tokio::spawn(notify::run(delays, notes.clone(), push.clone()));
    let mirror = sync::hub::Mirror::open(store.clone(), &dir.join("sync"), hub.clone()).unwrap();
    let tree = mirror.tree.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let files = attachments::Attachments::open(&dir.join("attachments"), Default::default());
    let reports = Arc::new(reports::Reports::open(&dir.join("reports"), 1).unwrap());
    let catalog = Catalog::open(&dir.join("catalog.db"), &dir.join("t.db")).unwrap();
    tokio::spawn(serve(
        listener,
        hub.clone(),
        store.clone(),
        Arc::new("boot".into()),
        workspaces,
        Tokens::new(BTreeMap::new()),
        "http://hub".into(),
        Some(push),
        dir.join("web"),
        mirror,
        Some(wshub::GitState {
            repos: repos.clone(),
            cmds: hub.sender(),
        }),
        reports.clone(),
        Some(Arc::new(files.unwrap())),
        catalog.clone(),
        crate::terminal::hub::Terminals::new().unwrap(),
    ));

    // --- the machine, and what it reports
    let (tx, rx) = tokio::sync::mpsc::channel(256);
    hub.send(Cmd::CollectorOpen {
        host: HOST.into(),
        conn: 1,
        protocol: crate::protocol::VERSION,
        unknown_keys: Vec::new(),
        terminals: Vec::new(),
        features: HostFeatures {
            launch: true,
            sync: true,
            workspace: true,
            attachments: true,
            ..HostFeatures::default()
        },
        place: Place {
            home: Some("/home/u".into()),
            root: Some(ROOT.into()),
        },
        addr: None,
        tx,
    })
    .await
    .unwrap();
    stand_in(hub.clone(), rx);
    let now = now_ms();
    let nowhere = format!("/tmp/{NOWHERE}");
    session(&hub, MINE_LIVE, MINE, &cwd(MINE), now - 60_000).await;
    session(&hub, THEIRS_LIVE, THEIRS, &cwd(THEIRS), now - 50_000).await;
    session(&hub, NOWHERE_LIVE, NOWHERE, &nowhere, now - 40_000).await;
    let both = [MINE, THEIRS];
    hub.send(Cmd::Dirs {
        host: HOST.into(),
        dirs: both
            .iter()
            .map(|ws| ((*ws).to_owned(), vec![app(ws)]))
            .collect(),
    })
    .await
    .unwrap();
    hub.send(Cmd::Skills {
        host: HOST.into(),
        skills: both
            .iter()
            .map(|ws| Skill {
                command: format!("{ws}-skill"),
                description: format!("what {ws} does"),
                scope: SkillScope::Workspace,
                workspace: Some((*ws).to_owned()),
            })
            .collect(),
    })
    .await
    .unwrap();
    hub.send(Cmd::Worktrees {
        host: HOST.into(),
        worktrees: both
            .iter()
            .map(|ws| Worktree {
                workspace: (*ws).to_owned(),
                project: Some(app(ws)),
                name: format!("{ws}-wt"),
                path: format!("{}/.claude/worktrees/{ws}-wt", cwd(ws)),
                branch: Some(format!("{ws}-wt")),
                head: "0123abcd".into(),
                base: Some("main".into()),
                ahead: Some(1),
                behind: Some(0),
                changed: 1,
                untracked: 0,
                size: None,
                changed_at: 7,
                missing: false,
                locked: false,
                made_by: None,
                made_at: Some(5),
                tried: false,
            })
            .collect(),
    })
    .await
    .unwrap();
    let shell = |id: &str, ws: &str, cwd: String, session: &str| crate::terminal::Shell {
        id: id.into(),
        cwd,
        command: "fish".into(),
        title: Some(format!("{ws} shell")),
        session: Some(session.into()),
        created_at: 5,
        attached: false,
        doing: Default::default(),
        timeout_mins: None,
    };
    hub.send(Cmd::Terminals {
        host: HOST.into(),
        shells: vec![
            shell(MINE_SHELL, MINE, cwd(MINE), MINE_LIVE),
            shell(THEIRS_SHELL, THEIRS, cwd(THEIRS), THEIRS_LIVE),
            shell(NOWHERE_SHELL, NOWHERE, nowhere.clone(), NOWHERE_LIVE),
        ],
    })
    .await
    .unwrap();
    hub.send(Cmd::SyncStatus {
        host: HOST.into(),
        status: sync::SyncStatus {
            files: 4,
            error: Some(format!(
                "cannot read projects/{}",
                sync::dir_name(&cwd(THEIRS))
            )),
            ..sync::SyncStatus::default()
        },
    })
    .await
    .unwrap();

    // --- the workspace sync: a unit each, with a conflict, traffic and a repository
    hub.send(Cmd::WorkspaceSeen {
        host: HOST.into(),
        units: both
            .iter()
            .map(|ws| SeenUnit {
                unit: unit(ws),
                kind: UnitKind::Git,
                size: 100,
                selected: true,
                excluded: BTreeMap::from([(format!("{ws}-cache"), 9000)]),
                unsyncable: None,
            })
            .collect(),
    })
    .await
    .unwrap();
    hub.send(Cmd::WorkspaceReport {
        host: HOST.into(),
        status: WorkspaceStatus {
            root: ROOT.into(),
            units: 2,
            error: Some(format!("{}: the push failed", unit(THEIRS))),
            ..WorkspaceStatus::default()
        },
        units: both
            .iter()
            .map(|ws| UnitStatus {
                unit: unit(ws),
                kind: UnitKind::Git,
                state: UnitState::InStep,
                detail: Some(format!("{ws} detail")),
                snapshot: None,
                files: 3,
                last_pass: Some(now),
                failing_since: None,
                conflicts: vec![crate::workspace::ConflictReport {
                    path: format!("src/{ws}.rs"),
                    kind: "text".into(),
                    ours: String::new(),
                    theirs: String::new(),
                    other_host: "laptop".into(),
                    at: now,
                }],
                held: None,
                diverged: Vec::new(),
                ignored: Vec::new(),
            })
            .collect(),
        full: true,
    })
    .await
    .unwrap();
    for ws in both {
        repos.ensure(&unit(ws)).unwrap();
    }
    repos.sizes_stale();
    // NOTE: the hub has taken every report before the store is written beside it
    hub.snapshot().await.unwrap();
    // NOTE: the reported conflicts are written by a task of their own: wait for both
    for tries in 0.. {
        let open = store
            .exec(|conn| {
                conn.query_row(
                    "SELECT count(*) FROM workspace_conflicts WHERE resolved_at IS NULL",
                    [],
                    |r| r.get::<_, i64>(0),
                )
            })
            .await
            .unwrap()
            .unwrap();
        if open == 2 {
            break;
        }
        assert!(tries < 200, "the reported conflicts were not recorded");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    // --- the store: files, conflicts, the state sync, the past sessions
    let mut ids = BTreeMap::new();
    let conflicts = store
        .exec(move |conn| -> Result<Vec<i64>> {
            let mut conflicts = Vec::new();
            for (ws, file, live, past) in [
                (MINE, MINE_FILE, MINE_LIVE, MINE_PAST),
                (THEIRS, THEIRS_FILE, THEIRS_LIVE, THEIRS_PAST),
            ] {
                let attachment =
                    |id: &str, name: String, session: Option<&str>, ws: Option<&str>| {
                        crate::attachments::Attachment {
                            id: id.into(),
                            name,
                            kind: crate::attachments::Kind::Image,
                            mime: "image/png".into(),
                            bytes: 3,
                            sha256: "00".into(),
                            session: session.map(str::to_owned),
                            workspace: ws.map(str::to_owned),
                            created_at: now,
                            fetched_at: None,
                            pinned: false,
                            source: crate::attachments::Source::Panel,
                            caption: None,
                            metadata: Default::default(),
                            expires_at: None,
                            url: None,
                        }
                    };
                crate::attachments::insert(
                    conn,
                    &attachment(file, format!("{ws}-shot.png"), Some(live), Some(ws)),
                )?;
                if ws == MINE {
                    crate::attachments::insert(
                        conn,
                        &attachment(NOWHERE_FILE, format!("{NOWHERE}.png"), None, None),
                    )?;
                }
                conflicts.push(conn.query_row(
                    "SELECT id FROM workspace_conflicts WHERE unit = ?1 AND resolved_at IS NULL",
                    [unit(ws)],
                    |r| r.get::<_, i64>(0),
                )?);
                let moved = BTreeMap::from([(HOST.to_owned(), "a".repeat(40))]);
                setup::set_refs(conn, &unit(ws), &moved, HOST, 700, now)?;
                let transfer = Transfer {
                    host: HOST.into(),
                    unit: unit(ws),
                    kind: "push".into(),
                    bytes: 700,
                    ms: 12,
                    at: now,
                };
                traffic::add_transfer(conn, &transfer)?;
                // the state sync: the past session's transcript, and a conflict on it
                let path = format!("projects/{}/{past}.jsonl", sync::dir_name(&cwd(ws)));
                let put = sync::hub::put(
                    conn,
                    &tree,
                    HOST,
                    &path,
                    0,
                    0,
                    &transcript(ws, &cwd(ws)),
                    None,
                    now,
                )?;
                assert!(matches!(put, sync::hub::Put::Done(_)), "{path}");
                let conflict = sync::ConflictReport {
                    copy: format!("{path}.conflict"),
                    path,
                    size: 9,
                    details: None,
                    former_hub: false,
                };
                sync::conflicts::add(conn, HOST, &conflict, now)?;
            }
            Ok(conflicts)
        })
        .await
        .unwrap()
        .unwrap();
    ids.insert((MINE, "conflict"), conflicts[0].to_string());
    ids.insert((THEIRS, "conflict"), conflicts[1].to_string());
    assert_eq!(
        catalog.pass_now(&dir.join("sync")),
        2,
        "the two transcripts"
    );

    // --- reports: the document and its note
    for ws in both {
        let html = format!("<!doctype html><title>{ws} report</title><p>{ws} findings</p>");
        reports
            .stage(ws, &format!("{ws}-report"), html.as_bytes())
            .unwrap()
            .commit()
            .unwrap();
        let up: Upsert = serde_json::from_value(json!({
            "slug": format!("{ws}-report"),
            "kind": "report",
            "project": app(ws),
            "title": format!("{ws} report"),
            "summary": format!("{ws} findings"),
            "extra": { "bytes": html.len(), "sha256": "x", "host": HOST, "published_at": now,
                "date": "2026-12-16" },
            "body": format!("{ws} findings"),
        }))
        .unwrap();
        store
            .exec(move |conn| knowledge::upsert(conn, ws, &up, &Actor::Hub, now))
            .await
            .unwrap()
            .unwrap();
    }

    let mut world = World {
        addr,
        store,
        _dir: dir,
        hub,
        owner: "boot".into(),
        limited: String::new(),
        limited_id: 0,
        forbidden: [
            THEIRS,
            NOWHERE,
            THEIRS_LIVE,
            THEIRS_PAST,
            NOWHERE_LIVE,
            THEIRS_FILE,
            NOWHERE_FILE,
            THEIRS_SHELL,
            NOWHERE_SHELL,
        ]
        .map(str::to_owned)
        .to_vec(),
        ids,
        sent,
        notes,
    };

    // --- through the API, as the owner: notes, settings, drafts, launches, the sync's rules
    for ws in both {
        let slug = format!("{ws}-note");
        world
            .owner_puts(
                Method::PUT,
                &format!("/notes/{ws}/{slug}"),
                json!({
                    "kind": "memory",
                    "title": format!("{ws} memory"),
                    "body": format!("{ws} is what this note is about. See [[{ws}-report]]."),
                    "summary": format!("{ws} in short"),
                    "project": app(ws),
                }),
            )
            .await;
        world.ids.insert((ws, "note"), slug);
        world
            .owner_puts(
                Method::PUT,
                &format!("/notes/{ws}/{ws}-issue"),
                json!({
                    "kind": "issue",
                    "title": format!("{ws} lacks something"),
                    "body": format!("{ws} is to have it"),
                    "project": app(ws),
                }),
            )
            .await;
        world
            .owner_puts(
                Method::PUT,
                &format!("/notes/{ws}/{ws}-entry"),
                json!({
                    "kind": "progress",
                    "title": format!("{ws} got further"),
                    "body": format!("{ws} is a step on"),
                    "project": app(ws),
                    "extra": { "issue": format!("{ws}-issue") },
                }),
            )
            .await;
        world
            .owner_puts(
                Method::PUT,
                "/settings/notify.turns",
                json!({ "value": false, "workspace": ws, "project": app(ws) }),
            )
            .await;
        world
            .owner_puts(
                Method::PUT,
                "/settings/notify.questions",
                json!({ "value": false, "workspace": ws }),
            )
            .await;
        let live = if ws == MINE { MINE_LIVE } else { THEIRS_LIVE };
        world
            .owner_puts(
                Method::PUT,
                &format!("/drafts/session:{live}"),
                json!({ "text": format!("{ws} draft") }),
            )
            .await;
        let launched = world
            .owner_puts(
                Method::POST,
                "/launches",
                json!({
                    "host": HOST,
                    "workspace": ws,
                    "project": app(ws),
                    "prompt": format!("{ws} prompt of a launch"),
                }),
            )
            .await;
        let id = launched["launch"]["id"].as_str().unwrap().to_owned();
        world.forbidden.extend((ws == THEIRS).then(|| id.clone()));
        world.ids.insert((ws, "launch"), id);
        // the harness: an instruction with a published version and a draft, and a removed one
        let rule = world.instruction(ws, &format!("{ws}-rule")).await;
        world
            .owner_puts(
                Method::POST,
                &format!("/harness/{rule}/versions/1/publish"),
                json!({}),
            )
            .await;
        world
            .owner_puts(
                Method::POST,
                &format!("/harness/{rule}/versions"),
                json!({
                    "base": 1,
                    "files": [{ "path": format!("{ws}-rule.md"), "content": format!("{ws} rule, changed\n") }],
                    "note": format!("{ws} change"),
                }),
            )
            .await;
        world.ids.insert((ws, "harness"), rule.to_string());
        let old = world.instruction(ws, &format!("{ws}-old")).await;
        world
            .owner_puts(Method::DELETE, &format!("/harness/{old}"), json!({}))
            .await;
    }
    // a skill for everywhere: the whole hub's, in no workspace
    let skill = world
        .owner_puts(
            Method::POST,
            "/harness",
            json!({
                "kind": "skill",
                "scope": { "at": "everywhere" },
                "name": format!("{NOWHERE}-skill"),
                "files": [{
                    "path": "SKILL.md",
                    "content": format!("---\nname: {NOWHERE}-skill\ndescription: {NOWHERE} in short\n---\n"),
                }],
                "note": format!("{NOWHERE} note"),
            }),
        )
        .await;
    let skill = skill["entry"]["id"].as_i64().unwrap();
    world
        .owner_puts(
            Method::POST,
            &format!("/harness/{skill}/versions/1/publish"),
            json!({}),
        )
        .await;
    world.ids.insert((NOWHERE, "harness"), skill.to_string());
    // what the machine found on its disk: in its Claude directory, and in each workspace a
    // rule of the root, a file of the project and one of the private project
    let mut report = vec![found_text(
        harness::Place::everywhere(),
        &format!("rules/{NOWHERE}-found.md"),
        NOWHERE,
    )];
    for ws in [MINE, THEIRS] {
        let secret = harness::Place::project(ws, &format!("{ws}-secret"));
        report.extend([
            found_text(
                harness::Place::workspace(ws),
                &format!(".claude/rules/{ws}-found.md"),
                ws,
            ),
            found_text(harness::Place::project(ws, &app(ws)), "CLAUDE.md", ws),
            found_text(secret, "CLAUDE.local.md", ws),
        ]);
    }
    // and how each entry stands on it
    let on = [MINE, THEIRS, NOWHERE].map(|ws| harness::On {
        id: world.id(ws, "harness").parse().unwrap(),
        version: None,
        state: harness::OnState::Taken,
        why: Some(format!("`{ws}.md` is there already")),
    });
    let found = world
        .store
        .exec(move |conn| {
            let names = [MINE.to_owned(), THEIRS.to_owned()];
            harness::machines::stands(conn, HOST, &on, now_ms())?;
            harness::found::replace(conn, HOST, report, &names, now_ms())?;
            harness::found::list(conn, &Viewer::screen(true).sight(&Private::default()))
        })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.len(), 7, "{found:?}");
    for item in found {
        let ws = match item.workspace.as_deref() {
            None => NOWHERE,
            Some(MINE) => MINE,
            Some(_) => THEIRS,
        };
        let what = match item.path.as_str() {
            "CLAUDE.md" => "found-project",
            "CLAUDE.local.md" => "found-secret",
            _ => "found",
        };
        world.ids.insert((ws, what), item.copies[0].id.to_string());
    }
    world
        .owner_puts(
            Method::PUT,
            "/drafts/start",
            json!({ "text": format!("{NOWHERE} draft") }),
        )
        .await;
    world
        .owner_puts(
            Method::PUT,
            "/settings/notify.workspaces",
            json!({ "value": [MINE, THEIRS] }),
        )
        .await;
    let (_, view) = call(addr, &Method::GET, "/api/v1/workspace", Some("boot"), None).await;
    let mut config = view["config"].clone();
    config["include"] = json!([format!("{MINE}/*"), format!("{THEIRS}/*")]);
    config["exclude"] = json!([format!("{THEIRS}/*-old")]);
    config["units"] = json!({ unit(MINE): {}, unit(THEIRS): {} });
    world
        .owner_puts(
            Method::PUT,
            "/workspace/config",
            json!({ "config": config }),
        )
        .await;

    // --- the key under test
    let minted = world
        .owner_puts(
            Method::POST,
            "/tokens",
            json!({ "label": "limited", "kind": "key", "preset": "owner", "workspaces": [MINE] }),
        )
        .await;
    world.limited = minted["secret"].as_str().unwrap().to_owned();
    world.limited_id = minted["token"]["id"].as_i64().unwrap();
    assert_eq!(minted["token"]["workspaces"], json!([MINE]));
    // --- a private project in each: both keys show theirs, so that it is the limit
    // alone that keeps the second workspace's from the limited key
    for ws in both {
        world
            .owner_puts(
                Method::PUT,
                "/settings/private.project",
                json!({ "value": true, "workspace": ws, "project": format!("{ws}-secret") }),
            )
            .await;
    }
    let minted = world
        .owner_puts(
            Method::POST,
            "/tokens",
            json!({ "label": "owner", "kind": "key", "preset": "owner" }),
        )
        .await;
    world.owner = minted["secret"].as_str().unwrap().to_owned();
    for key in [world.owner.clone(), world.limited.clone()] {
        let (status, shown) = world
            .send(&key, Method::PUT, "/private", json!({ "show": true }))
            .await;
        assert_eq!(status, 200, "{shown}");
    }
    world
}

/// A rule or a file a machine found at `path` in `place`, its text with
/// the marker `ws`.
fn found_text(place: harness::Place, path: &str, ws: &str) -> harness::Found {
    let kind = match path.contains("rules/") {
        true => harness::FoundKind::Rule,
        false => harness::FoundKind::File,
    };
    harness::Found {
        place,
        kind,
        path: path.to_owned(),
        link: Some(format!("{ROOT}/{ws}/dotfiles/{ws}.md")),
        problem: None,
        count: 0,
        bytes: 0,
        files: vec![harness::FoundFile {
            path: harness::found_file_name(path).to_owned(),
            content: format!("{ws} found on disk\n"),
            encoding: harness::Encoding::Text,
            executable: false,
        }],
    }
}

/// The writes to an entry of the harness, by its id: asked with the
/// entry of `theirs` (a workspace's marker, or [`NOWHERE`] for the one
/// that is for everywhere), and with an id the hub has no entry of. The
/// seed's entries have a draft as their second version.
fn harness_writes(world: &World, theirs: &'static str) -> Vec<(Method, Ask, Value)> {
    let draft = json!({ "base": 1, "files": [{ "path": "x.md", "content": "x\n" }] });
    [
        ("/harness/{id}/versions", Method::POST, draft),
        ("/harness/{id}/versions/1/restore", Method::POST, json!({})),
        (
            "/harness/{id}/versions/1/restore",
            Method::POST,
            json!({ "note": "x" }),
        ),
        ("/harness/{id}/versions/2/publish", Method::POST, json!({})),
        (
            "/harness/{id}/versions/2/publish",
            Method::POST,
            json!({ "over": 1 }),
        ),
        (
            "/harness/{id}/versions/2/publish",
            Method::POST,
            json!({ "back": true }),
        ),
        ("/harness/{id}/versions/2/reject", Method::POST, json!({})),
        ("/harness/{id}/versions/2/withdraw", Method::POST, json!({})),
        ("/harness/{id}", Method::DELETE, json!({})),
    ]
    .into_iter()
    .map(|(path, method, body)| {
        let ask = Ask::with(
            path,
            world.id(MINE, "harness"),
            world.id(theirs, "harness"),
            GHOST_ENTRY,
        );
        (method, ask, body)
    })
    .collect()
}

/// A request's body that names a workspace: made for a marker.
type Named = Box<dyn Fn(&str) -> Value>;

/// Whether the route's path takes no parameter.
fn plain(path: &str) -> bool {
    !path.contains('{')
}

/// Which workspaces there are is about all of them: a limited key is
/// refused, for its own workspace as for one that does not exist.
#[tokio::test]
async fn a_limited_key_manages_no_workspace() {
    let world = world("workspaces").await;
    let (_, table) = routes().finish();
    let of = |path: &str, ws: &str| match path {
        "/manage/directory" => format!("{path}?host={HOST}&path=/{ws}"),
        "/manage/workspace-check" => format!("{path}?on={HOST}&directory=/{ws}"),
        path => path.replace("{id}", ws).replace("{host}", HOST),
    };
    let mut walked = 0;
    for route in table
        .iter()
        .filter(|r| r.needs == Some(Permission::WorkspacesManage))
    {
        let body = match route.path.rsplit('/').next() {
            _ if route.method == Method::GET => json!({}),
            Some("workspaces") => {
                json!({ "on": HOST, "directory": "/x",
                    "machines": { HOST: { "do": "use" } } })
            }
            Some("rename") => json!({ "name": "x" }),
            Some("{host}") => json!({ "do": "leave_out" }),
            Some("archive" | "restore") => json!({ "confirm": "x" }),
            Some("delete") => json!({ "confirm": "x", "unsync": false }),
            _ => json!({}),
        };
        for ws in [MINE, THEIRS, GHOST] {
            let path = of(route.path, ws);
            let method = route.method.clone();
            let (status, said) = world
                .send(&world.limited, method, &path, body.clone())
                .await;
            assert_eq!(status, 403, "{} {path}: {said}", route.method);
            assert!(said.contains("it sees only some workspaces"), "{said}");
        }
        walked += 1;
    }
    assert!(walked >= 10, "{walked} routes");
}

#[tokio::test]
async fn a_limited_key_reads_nothing_of_another_workspace() {
    let world = world("reads").await;
    let (_, table) = routes().finish();
    let gets: Vec<&str> = table
        .iter()
        .filter(|r| r.method == Method::GET && r.path != "/stream")
        // NOTE: refused to every limited token, see `a_limited_key_manages_no_workspace`
        .filter(|r| r.needs != Some(Permission::WorkspacesManage))
        .map(|r| r.path)
        .collect();
    assert!(gets.len() > 35, "{} GET routes", gets.len());
    let mut seen_mine = 0;
    for path in gets {
        if let Some(ask) = world.asks(path) {
            world.check(path, &ask).await;
            continue;
        }
        assert!(
            plain(path),
            "GET {path} takes a parameter the leak test has no ids for: \
            give `World::asks` the first and the second workspace's"
        );
        let asked = path;
        let (status, body) = world.get(&world.limited, asked).await;
        assert_eq!(status, 200, "GET {asked} as the limited key: {body}");
        if let Some(found) = world.leak(&body) {
            panic!("LEAK in GET {asked}: the limited key reads {found:?}");
        }
        // the walk proves something only where the owner does read the second workspace
        let (status, all) = world.get(&world.owner, asked).await;
        assert_eq!(status, 200, "GET {asked} as the owner: {all}");
        let names = all.to_lowercase().contains(THEIRS);
        assert_eq!(
            names,
            !NAMELESS.iter().any(|(nameless, _)| *nameless == path),
            "GET {asked}: the owner's answer {} the second workspace. A route that names \
            nothing of a workspace is listed in NAMELESS (and in docs/security.md); for any \
            other the seed puts something of both workspaces there",
            if names { "names" } else { "does not name" }
        );
        if all.to_lowercase().contains(MINE) {
            assert!(
                body.to_lowercase().contains(MINE),
                "GET {asked}: the limited key no longer reads its own workspace: {body}"
            );
            seen_mine += 1;
        }
    }
    assert!(seen_mine > 15, "{seen_mine} lists show the first workspace");

    for probe in PROBES {
        world.check(probe, &Ask::named(probe)).await;
    }
    // a session's files and prompts, by its id
    for template in ["/attachments?session={id}", "/prompts?session={id}"] {
        let mut ask = Ask::with(template, MINE_LIVE, THEIRS_LIVE, GHOST_SESSION);
        // NOTE: a filter, not a thing asked for: nothing is found, as for any other id
        ask.refused = None;
        world.check(template, &ask).await;
    }
    // the harness: what is for everywhere is the whole hub's, and none of a limited key's
    let nowhere = format!("/harness/{}", world.id(NOWHERE, "harness"));
    let (status, entry) = world.get(&world.owner, &nowhere).await;
    assert!(status == 200 && entry.contains(NOWHERE), "{status} {entry}");
    let ghost = world
        .get(&world.limited, &format!("/harness/{GHOST_ENTRY}"))
        .await;
    assert_eq!(ghost.0, 404, "{}", ghost.1);
    for path in [
        nowhere.clone(),
        format!("{nowhere}?version=1"),
        format!("/harness/{}?version=2", world.id(THEIRS, "harness")),
    ] {
        let answer = world.get(&world.limited, &path).await;
        assert_eq!(answer, ghost, "GET {path} as the limited key");
    }
    // nor is what a machine found in its Claude directory, or in another workspace's project
    for (ws, what) in [
        (NOWHERE, "found"),
        (THEIRS, "found-project"),
        (THEIRS, "found-secret"),
    ] {
        let path = format!("/harness/found/{}", world.id(ws, what));
        let (status, copy) = world.get(&world.owner, &path).await;
        assert!(status == 200 && copy.contains(ws), "{status} {copy}");
        let ghost = world
            .get(&world.limited, &format!("/harness/found/{GHOST_ENTRY}"))
            .await;
        assert_eq!(ghost.0, 404, "{}", ghost.1);
        let answer = world.get(&world.limited, &path).await;
        assert_eq!(answer, ghost, "GET {path} as the limited key");
    }
    let (_, found) = world.get(&world.limited, "/harness/found").await;
    let found: Value = serde_json::from_str(&found).unwrap();
    let places: Vec<(&Value, &Value)> = found["found"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| (&item["workspace"], &item["project"]))
        .collect();
    let mine = json!(MINE);
    assert_eq!(
        places,
        [
            (&mine, &Value::Null),
            (&mine, &json!(app(MINE))),
            (&mine, &json!(format!("{MINE}-secret")))
        ],
        "what its own workspace's machines found, and no more"
    );
    // nor are the removed entries of another workspace listed, where the owner reads them
    let (status, removed) = world.get(&world.limited, "/harness?removed=1").await;
    assert_eq!(status, 200, "{removed}");
    assert_eq!(world.leak(&removed), None, "GET /harness?removed=1");
    assert!(removed.contains(&format!("{MINE}-old")), "{removed}");
    let (_, all) = world.get(&world.owner, "/harness?removed=1").await;
    assert!(
        all.contains(&format!("{THEIRS}-old")) && all.contains(NOWHERE),
        "{all}"
    );
    // less than a session's whole id finds nothing: whether it is the only one that
    // begins so depends on the sessions out of sight
    for key in [&world.limited, &world.owner] {
        let (status, _) = world
            .get(key, &format!("/sessions/{}", &MINE_LIVE[..6]))
            .await;
        assert_eq!(status == 404, *key == world.limited, "{status}");
    }
    // the reading routes that take their question as a body
    let export = |notes: Value| {
        let world = &world;
        async move {
            world
                .send(
                    &world.limited,
                    Method::POST,
                    "/notes/export",
                    json!({ "notes": notes }),
                )
                .await
        }
    };
    let mine = json!({ "workspace": MINE, "slug": world.id(MINE, "note") });
    let (status, zip) = export(json!([mine])).await;
    assert_eq!(status, 200, "{zip}");
    assert!(
        zip.contains(MINE),
        "the archive holds the first workspace's note"
    );
    assert_eq!(world.leak(&zip), None, "POST /notes/export");
    // with a note of the second workspace: refused whole, as with a note that is none
    let theirs = export(json!([
        mine,
        { "workspace": THEIRS, "slug": world.id(THEIRS, "note") }
    ]))
    .await;
    let ghost = export(json!([
        mine,
        { "workspace": GHOST, "slug": format!("{GHOST}-note") }
    ]))
    .await;
    assert_eq!(theirs.0, 404, "{}", theirs.1);
    assert_eq!(theirs, ghost, "POST /notes/export");
    let config = json!({ "config": { "include": [format!("{MINE}/*"), format!("{THEIRS}/*")] } });
    let (status, preview) = world
        .send(
            &world.limited,
            Method::POST,
            "/workspace/config/preview",
            config.clone(),
        )
        .await;
    assert_eq!(status, 200, "{preview}");
    // NOTE: the question's own glob comes back with its count: none, as for any other name
    let counted: Value = serde_json::from_str(&preview).unwrap();
    let matches = |pattern: String| {
        counted["globs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["pattern"] == pattern.as_str())
            .map(|g| g["matches"].clone())
    };
    assert_eq!(matches(format!("{MINE}/*")), Some(json!(1)));
    assert_eq!(matches(format!("{THEIRS}/*")), Some(json!(0)));
    assert_eq!(
        world.leak(&preview.replace(&format!("{THEIRS}/*"), "#")),
        None,
        "POST /workspace/config/preview"
    );
    let (_, all) = world
        .send(
            &world.owner,
            Method::POST,
            "/workspace/config/preview",
            config,
        )
        .await;
    assert!(
        all.contains(&unit(THEIRS)),
        "the owner's preview names it: {all}"
    );
    for ws in [THEIRS, GHOST] {
        let (status, body) = world
            .send(
                &world.limited,
                Method::POST,
                &format!("/reports/{ws}/{ws}-report/view"),
                json!({}),
            )
            .await;
        assert_eq!(
            (status, body.contains("no such report")),
            (404, true),
            "{ws}"
        );
    }
}

#[tokio::test]
async fn a_stream_names_no_session_it_never_showed() {
    let world = world("told").await;
    let limited = Seen {
        sight: Viewer::Screen {
            shows: true,
            only: Some(BTreeSet::from([MINE.to_owned()])),
        }
        .sight(&Private::default()),
        private: Private::default(),
        shows: true,
        until: None,
        grant: Grant::OWNER,
    };
    let snapshot = world.hub.snapshot().await.unwrap();
    let of = |id: &str| {
        let session = snapshot.sessions.iter().find(|s| s.id == id).unwrap();
        Box::new(session.clone())
    };
    let (shown, mut told) = limited.snapshot(snapshot.clone());
    let ids: Vec<&str> = shown.sessions.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, [MINE_LIVE]);
    assert_eq!(shown.workspaces, [MINE]);
    let removed = |id: &str| Update::Removed {
        host: HOST.into(),
        id: id.into(),
    };
    let kind = |update: Option<Update>| {
        update.map(|u| {
            serde_json::to_value(&u).unwrap()["type"]
                .as_str()
                .unwrap()
                .to_owned()
        })
    };
    // what was never shown is not named: not when it changes, not when it goes
    for id in [THEIRS_LIVE, NOWHERE_LIVE] {
        assert_eq!(
            kind(limited.update(Update::Session { session: of(id) }, &mut told)),
            None
        );
        assert_eq!(kind(limited.update(removed(id), &mut told)), None);
    }
    assert_eq!(
        kind(limited.update(removed(GHOST_SESSION), &mut told)),
        None
    );
    // its own session moves on, leaves the workspace (a removal), and is then no more named
    let mine = Update::Session {
        session: of(MINE_LIVE),
    };
    assert_eq!(
        kind(limited.update(mine, &mut told)).as_deref(),
        Some("session")
    );
    let mut moved = of(MINE_LIVE);
    moved.workspace = Some(THEIRS.into());
    let left = limited.update(Update::Session { session: moved }, &mut told);
    assert_eq!(kind(left).as_deref(), Some("removed"));
    assert_eq!(kind(limited.update(removed(MINE_LIVE), &mut told)), None);
    // notes and launches of the other workspace
    let notes = |ws: &str| Update::Notes {
        workspace: ws.into(),
    };
    assert_eq!(kind(limited.update(notes(THEIRS), &mut told)), None);
    assert_eq!(
        kind(limited.update(notes(MINE), &mut told)).as_deref(),
        Some("notes")
    );
    let launch = |ws: &str| Update::Launch {
        launch: crate::model::Launch {
            id: "l1".into(),
            host: HOST.into(),
            workspace: ws.into(),
            project: None,
            resume: None,
            at: 1,
            state: crate::model::LaunchState::Pending,
        },
    };
    assert_eq!(kind(limited.update(launch(THEIRS), &mut told)), None);
    // the harness: its own workspace's, never what is for everywhere
    let harness = |scope: harness::Scope| Update::Harness { scope };
    for scope in [
        harness::Scope::workspace(THEIRS),
        harness::Scope::Everywhere,
    ] {
        assert_eq!(kind(limited.update(harness(scope), &mut told)), None);
    }
    assert_eq!(
        kind(limited.update(harness(harness::Scope::workspace(MINE)), &mut told)).as_deref(),
        Some("harness")
    );
    assert_eq!(
        kind(limited.update(launch(MINE), &mut told)).as_deref(),
        Some("launch")
    );
}

#[tokio::test]
async fn a_limited_key_s_stream_tells_nothing_of_another_workspace() {
    let world = world("stream").await;
    let limited = Listener::open(world.addr, &world.limited).await;
    let owner = Listener::open(world.addr, &world.owner).await;

    // while both listen: every kind of update, in both workspaces and in none
    let now = now_ms();
    for (ws, id) in [
        (MINE, MINE_LIVE),
        (THEIRS, THEIRS_LIVE),
        (NOWHERE, NOWHERE_LIVE),
    ] {
        let dir = if ws == NOWHERE {
            format!("/tmp/{NOWHERE}")
        } else {
            cwd(ws)
        };
        let prompt = envelope(
            Source::Hook,
            now,
            json!({ "session_id": id, "cwd": dir, "hook_event_name": "UserPromptSubmit",
                "prompt": format!("{ws} prompt while streaming") }),
        );
        world
            .hub
            .send(Cmd::Input(HOST.into(), Input::Envelope(prompt)))
            .await
            .unwrap();
    }
    // a session that starts out of sight, and ends: never shown, never named
    let late = "b3333333-3333-4333-8333-333333333333";
    session(&world.hub, late, THEIRS, &cwd(THEIRS), now).await;
    let end = envelope(
        Source::Hook,
        now + 5,
        json!({ "session_id": late, "cwd": cwd(THEIRS), "hook_event_name": "SessionEnd",
            "reason": "exit" }),
    );
    world
        .hub
        .send(Cmd::Input(HOST.into(), Input::Envelope(end)))
        .await
        .unwrap();
    for ws in [MINE, THEIRS] {
        let live = if ws == MINE { MINE_LIVE } else { THEIRS_LIVE };
        world
            .owner_puts(
                Method::PUT,
                &format!("/drafts/session:{live}"),
                json!({ "text": format!("{ws} draft, changed") }),
            )
            .await;
        world
            .owner_puts(
                Method::PUT,
                &format!("/notes/{ws}/{ws}-note-2"),
                json!({ "kind": "memory", "title": format!("{ws} again"), "body": "More." }),
            )
            .await;
        world
            .owner_puts(
                Method::POST,
                "/launches",
                json!({ "host": HOST, "workspace": ws, "project": app(ws),
                    "prompt": format!("{ws} prompt of a second launch") }),
            )
            .await;
        world
            .owner_puts(
                Method::POST,
                &format!("/sessions/{live}/title"),
                json!({ "title": format!("{ws} title, renamed") }),
            )
            .await;
    }
    for ws in [MINE, THEIRS, NOWHERE] {
        world
            .owner_puts(
                Method::POST,
                &format!("/harness/{}/versions/1/restore", world.id(ws, "harness")),
                json!({}),
            )
            .await;
    }
    world
        .owner_puts(
            Method::PUT,
            "/drafts/start",
            json!({ "text": format!("{NOWHERE} draft, changed") }),
        )
        .await;
    world
        .owner_puts(
            Method::POST,
            &format!("/sessions/{THEIRS_LIVE}/forget"),
            json!({}),
        )
        .await;

    let own = ["draft", "harness", "launch", "notes", "session"];
    let renamed = format!("{MINE} title, renamed");
    limited
        .until(|s| own.iter().all(|k| !s.updates(k).is_empty()) && s.text().contains(&renamed))
        .await;
    owner
        .until(|s| {
            let text = s.text().to_lowercase();
            s.updates("harness").len() >= 3
                && [THEIRS, NOWHERE, late, THEIRS_LIVE]
                    .iter()
                    .all(|needle| text.contains(needle))
        })
        .await;
    limited.quiet().await;
    owner.quiet().await;
    let (text, all) = (limited.text(), owner.text());
    assert!(!limited.ended(), "the stream stays open");
    for needle in world.forbidden.iter().map(String::as_str).chain([late]) {
        assert!(
            !text.to_lowercase().contains(needle),
            "LEAK in the stream: the limited key reads {needle:?}:\n{text}"
        );
    }
    // the same while tells the owner of all three, and the limited key of its own
    for needle in [THEIRS, NOWHERE, late, THEIRS_LIVE] {
        assert!(
            all.to_lowercase().contains(needle),
            "the owner's stream lacks {needle}"
        );
    }
    let kinds = |text: &str| -> Vec<String> {
        let mut kinds: Vec<String> = text
            .lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .filter_map(|data| serde_json::from_str::<Value>(data.trim()).ok())
            .filter_map(|update| update["type"].as_str().map(str::to_owned))
            .collect();
        kinds.sort();
        kinds.dedup();
        kinds
    };
    for kind in own {
        assert!(
            kinds(&text).iter().any(|k| k == kind),
            "the limited key's stream carries its own {kind} updates: {:?}",
            kinds(&text)
        );
    }
    // of the three changes to the harness, the one in its workspace
    let harness = |text: &str| -> Vec<Value> {
        text.lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .filter_map(|data| serde_json::from_str::<Value>(data.trim()).ok())
            .filter(|update| update["type"] == "harness")
            .map(|update| update["scope"].clone())
            .collect()
    };
    assert_eq!(
        harness(&text),
        [json!({ "at": "workspace", "workspace": MINE })]
    );
    assert_eq!(harness(&all).len(), 3, "{:?}", harness(&all));
    assert!(text.contains(&renamed));
}

#[tokio::test]
async fn a_limited_key_writes_nothing_in_another_workspace() {
    let world = world("writes").await;
    let (post, put, patch, delete) = (Method::POST, Method::PUT, Method::PATCH, Method::DELETE);
    let wt = "/home/u/code/{ws}/{ws}-app/.claude/worktrees/{ws}-wt";
    // each with the second workspace's name or id, and with one the hub has nothing of
    let writes: Vec<(Method, Ask, Value)> = [
        ("/sessions/{id}/title", &post, json!({ "title": "x" })),
        ("/sessions/{id}/project", &post, json!({ "project": null })),
        ("/sessions/{id}/reply", &post, json!({ "text": "x" })),
        ("/sessions/{id}/messages", &post, json!({ "text": "x" })),
        ("/sessions/{id}/asks/1", &post, json!({ "action": "allow" })),
        ("/sessions/{id}/stop", &post, json!({})),
        ("/sessions/{id}/interrupt", &post, json!({})),
        ("/sessions/{id}/resolved", &post, json!({})),
        ("/sessions/{id}/resolved", &delete, json!({})),
        ("/sessions/{id}/forget", &post, json!({})),
        ("/sessions/{id}/open", &post, json!({})),
        ("/drafts/session:{id}", &put, json!({ "text": "x" })),
        ("/drafts/session:{id}", &delete, json!({})),
        (
            "/drafts/session:{id}/edit",
            &post,
            json!({ "host": HOST, "text": "x" }),
        ),
        ("/drafts/session:{id}/edit/cancel", &post, json!({})),
        (
            "/attachments?name=x.png&session={id}",
            &post,
            json!({ "x": 1 }),
        ),
    ]
    .into_iter()
    .map(|(path, method, body)| {
        (
            method.clone(),
            Ask::with(path, MINE_LIVE, THEIRS_LIVE, GHOST_SESSION),
            body,
        )
    })
    .chain(
        [
            ("/attachments/{id}", &patch, json!({ "pinned": true })),
            ("/attachments/{id}", &delete, json!({})),
            (
                "/attachments/{id}/transcribe",
                &post,
                json!({ "host": HOST }),
            ),
        ]
        .into_iter()
        .map(|(path, method, body)| {
            (
                method.clone(),
                Ask::with(path, MINE_FILE, THEIRS_FILE, GHOST_FILE),
                body,
            )
        }),
    )
    .chain(
        [
            (format!("/terminals/{{id}}?host={HOST}"), &delete, json!({})),
            (
                "/terminals/{id}/ticket".to_owned(),
                &post,
                json!({ "host": HOST, "cols": 80, "rows": 24 }),
            ),
            (
                "/terminals/{id}/title".to_owned(),
                &post,
                json!({ "host": HOST, "title": "x" }),
            ),
            (
                "/terminals/{id}/timeout".to_owned(),
                &post,
                json!({ "host": HOST, "mins": 60 }),
            ),
        ]
        .into_iter()
        .map(|(path, method, body)| {
            (
                method.clone(),
                Ask::with(&path, MINE_SHELL, THEIRS_SHELL, GHOST_SHELL),
                body,
            )
        }),
    )
    .chain(
        [
            (
                "/notes/{ws}/{ws}-note",
                &put,
                json!({ "kind": "memory", "title": "x", "body": "x" }),
            ),
            (
                "/notes/{ws}/{ws}-note/op",
                &post,
                json!({ "op": "verify", "slug": "x" }),
            ),
            (
                "/workspace/units/{ws}/{ws}-app",
                &post,
                json!({ "op": "exclude" }),
            ),
            (
                "/workspace/held/desk/{ws}/{ws}-app",
                &post,
                json!({ "action": "drop" }),
            ),
            (
                "/manage/projects/{ws}/{ws}-app/remove",
                &post,
                json!({ "confirm": "x", "directory": { "where": "keep" },
                    "notes": { "action": "archive" } }),
            ),
            (
                "/manage/projects/{ws}/{ws}-app/rename",
                &post,
                json!({ "to": "x" }),
            ),
        ]
        .into_iter()
        .map(|(path, method, body)| (method.clone(), Ask::named(path), body)),
    )
    .chain(harness_writes(&world, THEIRS))
    .collect();
    for (method, ask, body) in &writes {
        let theirs = world
            .send(&world.limited, method.clone(), &ask.theirs, body.clone())
            .await;
        let ghost = world
            .send(&world.limited, method.clone(), &ask.ghost, body.clone())
            .await;
        assert_eq!(
            theirs.0, 404,
            "{method} {} as the limited key: {}",
            ask.theirs, theirs.1
        );
        assert_eq!(
            (theirs.0, ask.blank(&theirs.1)),
            (ghost.0, ask.blank(&ghost.1)),
            "{method} {} is answered otherwise than {}",
            ask.theirs,
            ask.ghost
        );
        assert_eq!(
            world.leak(&ask.blank(&theirs.1)),
            None,
            "{method} {}",
            ask.theirs
        );
    }
    // a name in the body: the same answer as for one the hub has nothing of
    let bodies: Vec<(Method, &str, Named, u16)> = vec![
        (
            put.clone(),
            "/settings/notify.turns",
            Box::new(|ws| json!({ "value": true, "workspace": ws, "project": app(ws) })),
            404,
        ),
        (
            put.clone(),
            "/settings/notify.questions",
            Box::new(|ws| json!({ "value": true, "workspace": ws })),
            404,
        ),
        (
            post.clone(),
            "/terminals",
            Box::new(|ws| json!({ "host": HOST, "cwd": cwd(ws), "cols": 80, "rows": 24 })),
            404,
        ),
        (
            post.clone(),
            "/worktrees/remove",
            Box::new(move |ws| json!({ "host": HOST, "path": wt.replace("{ws}", ws) })),
            404,
        ),
        (
            post.clone(),
            "/worktrees/try",
            Box::new(move |ws| json!({ "host": HOST, "path": wt.replace("{ws}", ws) })),
            404,
        ),
        (
            post.clone(),
            "/worktrees/back",
            Box::new(move |ws| json!({ "host": HOST, "path": wt.replace("{ws}", ws) })),
            404,
        ),
        (
            post.clone(),
            "/worktrees/show",
            Box::new(move |ws| json!({ "host": HOST, "path": wt.replace("{ws}", ws) })),
            404,
        ),
        (
            post.clone(),
            "/worktrees/show",
            Box::new(
                move |ws| json!({ "host": HOST, "path": wt.replace("{ws}", ws), "file": "a.rs" }),
            ),
            404,
        ),
        (
            post.clone(),
            "/workspace/desk/resync",
            Box::new(|ws| json!({ "unit": unit(ws) })),
            404,
        ),
        // NOTE: a launch refuses a project out of sight as it does a private one: 422
        (
            post.clone(),
            "/launches",
            Box::new(
                |ws| json!({ "host": HOST, "workspace": ws, "project": app(ws), "prompt": "x" }),
            ),
            422,
        ),
        (
            post.clone(),
            "/manage/projects",
            Box::new(|ws| json!({ "workspace": ws, "name": "new", "machines": { HOST: "make" } })),
            422,
        ),
        // NOTE: a workspace out of sight is one the hub does not have: 400, as a filter's
        (
            post.clone(),
            "/harness",
            Box::new(|ws| {
                json!({
                    "kind": "instruction",
                    "scope": { "at": "workspace", "workspace": ws },
                    "name": "new",
                    "files": [{ "path": "new.md", "content": "x\n" }],
                })
            }),
            400,
        ),
    ];
    let blank = |text: &str| text.replace(THEIRS, "#").replace(GHOST, "#");
    for (method, path, body, status) in &bodies {
        let theirs = world
            .send(&world.limited, method.clone(), path, body(THEIRS))
            .await;
        let ghost = world
            .send(&world.limited, method.clone(), path, body(GHOST))
            .await;
        assert_eq!(theirs.0, *status, "{method} {path}: {}", theirs.1);
        assert_eq!(
            (theirs.0, blank(&theirs.1)),
            (ghost.0, blank(&ghost.1)),
            "{method} {path}"
        );
        assert_eq!(world.leak(&blank(&theirs.1)), None, "{method} {path}");
    }
    // the settings' reset names its place in the query
    for key in ["notify.turns", "notify.questions"] {
        let at = |ws: &str| format!("/settings/{key}?workspace={ws}");
        let theirs = world
            .send(&world.limited, delete.clone(), &at(THEIRS), json!({}))
            .await;
        let ghost = world
            .send(&world.limited, delete.clone(), &at(GHOST), json!({}))
            .await;
        assert_eq!(
            (theirs.0, blank(&theirs.1)),
            (404, blank(&ghost.1)),
            "{key}"
        );
    }
    // the conflicts of both syncs, by their ids
    for (path, method, body) in [
        (
            "/workspace/conflicts/{id}",
            &post,
            json!({ "action": "dismiss" }),
        ),
        ("/sync/conflicts/{id}", &delete, json!({})),
        (
            "/sync/conflicts/{id}/resolve",
            &post,
            json!({ "keep": "hub" }),
        ),
    ] {
        // NOTE: both tables number their rows from one: the second row is the second workspace's
        let ask = Ask::with(path, "1", "2", "987654");
        let theirs = world
            .send(&world.limited, method.clone(), &ask.theirs, body.clone())
            .await;
        let ghost = world
            .send(&world.limited, method.clone(), &ask.ghost, body)
            .await;
        assert_eq!(theirs.0, 404, "{method} {}: {}", ask.theirs, theirs.1);
        assert_eq!(
            ask.blank(&theirs.1),
            ask.blank(&ghost.1),
            "{method} {}",
            ask.theirs
        );
    }
    // what stands in no workspace is out of its sight too
    for (method, path, body) in [
        (
            put.clone(),
            "/drafts/start".to_owned(),
            json!({ "text": "x" }),
        ),
        (
            delete.clone(),
            format!("/attachments/{NOWHERE_FILE}"),
            json!({}),
        ),
        (
            post.clone(),
            format!("/sessions/{NOWHERE_LIVE}/stop"),
            json!({}),
        ),
        (
            post.clone(),
            "/terminals".to_owned(),
            json!({ "host": HOST, "cwd": "/tmp", "cols": 80, "rows": 24 }),
        ),
    ] {
        let (status, answer) = world
            .send(&world.limited, method.clone(), &path, body)
            .await;
        assert_eq!(status, 404, "{method} {path}: {answer}");
    }
    // an entry of the harness for everywhere is out of its sight as well: by its id
    // it is none, and to make one is the whole hub's to do
    for (method, ask, body) in harness_writes(&world, NOWHERE) {
        let theirs = world
            .send(&world.limited, method.clone(), &ask.theirs, body.clone())
            .await;
        let ghost = world
            .send(&world.limited, method.clone(), &ask.ghost, body)
            .await;
        assert_eq!(theirs.0, 404, "{method} {}: {}", ask.theirs, theirs.1);
        assert_eq!(
            ask.blank(&theirs.1),
            ask.blank(&ghost.1),
            "{method} {}",
            ask.theirs
        );
    }
    // several at once: one out of its sight, and none of them is removed
    let mine = world.id(MINE, "harness");
    for theirs in [
        world.id(THEIRS, "harness"),
        world.id(NOWHERE, "harness"),
        GHOST_ENTRY,
    ] {
        let ids = json!({ "ids": [mine.parse::<i64>().unwrap(), theirs.parse::<i64>().unwrap()] });
        let (status, answer) = world
            .send(&world.limited, post.clone(), "/harness/remove", ids)
            .await;
        assert_eq!(status, 404, "{answer}");
        assert_eq!(world.leak(&answer), None);
    }
    let (_, still) = world.get(&world.limited, &format!("/harness/{mine}")).await;
    let still: Value = serde_json::from_str(&still).unwrap();
    assert_eq!(still["entry"]["removed_at"], Value::Null, "{still}");
    let (status, refused) = world
        .send(
            &world.limited,
            post.clone(),
            "/harness",
            json!({
                "kind": "instruction",
                "scope": { "at": "everywhere" },
                "name": "new",
                "files": [{ "path": "new.md", "content": "x\n" }],
            }),
        )
        .await;
    assert_eq!(status, 403, "{refused}");
    assert!(
        refused.contains("it sees only some workspaces"),
        "{refused}"
    );
    assert_eq!(world.leak(&refused), None);
    // the hub's own configuration of the sync is not a limited key's to replace
    let (status, refused) = world
        .send(
            &world.limited,
            put.clone(),
            "/workspace/config",
            json!({ "config": { "include": [format!("{MINE}/*")] } }),
        )
        .await;
    assert_eq!(status, 403, "{refused}");
    assert_eq!(world.leak(&refused), None);
    let (status, refused) = world
        .send(
            &world.limited,
            put.clone(),
            "/settings/notify.workspaces",
            json!({ "value": [MINE] }),
        )
        .await;
    assert_eq!(status, 403, "{refused}");
    assert_eq!(world.leak(&refused), None);
    // nothing of all this happened: the owner still reads what the seed put there
    let (_, session) = world
        .get(&world.owner, &format!("/sessions/{THEIRS_LIVE}"))
        .await;
    assert!(session.contains(&format!("{THEIRS} title")), "{session}");
    let (_, note) = world
        .get(&world.owner, &format!("/notes/{THEIRS}/{THEIRS}-note"))
        .await;
    assert!(note.contains(&format!("{THEIRS} memory")), "{note}");
    let (_, settings) = world.get(&world.owner, "/settings").await;
    assert!(settings.contains(THEIRS), "{settings}");
    for ws in [THEIRS, NOWHERE] {
        let path = format!("/harness/{}", world.id(ws, "harness"));
        let (_, entry) = call(
            world.addr,
            &Method::GET,
            &format!("/api/v1{path}"),
            Some(&world.owner),
            None,
        )
        .await;
        let versions = entry["versions"].as_array().unwrap();
        assert_eq!(versions.len(), if ws == THEIRS { 2 } else { 1 }, "{entry}");
        assert_eq!(entry["entry"]["published"]["version"], 1, "{entry}");
        assert_eq!(entry["entry"]["removed_at"], Value::Null, "{entry}");
    }
    let (_, list) = world.get(&world.owner, "/harness").await;
    assert!(!list.contains("\"new\""), "{list}");
    // in its own workspace the same writes are the limited key's to make
    let mine = world.id(MINE, "harness");
    for (path, body) in [
        (format!("/harness/{mine}/versions/2/publish"), json!({})),
        (format!("/harness/{mine}/versions/1/restore"), json!({})),
        (format!("/harness/{mine}/versions/3/reject"), json!({})),
        (
            format!("/harness/{mine}/versions/1/restore"),
            json!({ "note": "once more" }),
        ),
        (format!("/harness/{mine}/versions/4/withdraw"), json!({})),
        (
            "/harness".to_owned(),
            json!({
                "kind": "instruction",
                "scope": { "at": "workspace", "workspace": MINE },
                "name": "new",
                "files": [{ "path": "new.md", "content": "x\n" }],
            }),
        ),
    ] {
        let (status, answer) = world.send(&world.limited, post.clone(), &path, body).await;
        assert_eq!(status, 200, "POST {path}: {answer}");
        assert_eq!(world.leak(&answer), None, "POST {path}");
    }
}

#[tokio::test]
async fn a_limited_key_hands_out_only_what_it_sees() {
    let world = world("grants").await;
    let (post, patch, delete) = (Method::POST, Method::PATCH, Method::DELETE);
    let tokens = |method: &Method, path: &str, body: Value| {
        let (method, path) = (method.clone(), format!("/tokens{path}"));
        let world = &world;
        async move {
            let (status, text) = world.send(&world.limited, method, &path, body).await;
            let json: Value = serde_json::from_str(&text).unwrap_or_default();
            (status, json, text)
        }
    };
    let key = |workspaces: Value| {
        json!({ "label": "made", "kind": "key", "preset": "read-only",
        "workspaces": workspaces })
    };

    // it makes a key limited as it is, or to less; left out, the key is limited as its maker
    let (status, made, _) = tokens(&post, "", key(json!([MINE]))).await;
    assert_eq!(
        (status, &made["token"]["workspaces"]),
        (200, &json!([MINE]))
    );
    let sibling = made["token"]["id"].as_i64().unwrap();
    let (status, made, _) = tokens(
        &post,
        "",
        json!({ "label": "as its maker", "kind": "key", "preset": "read-only" }),
    )
    .await;
    assert_eq!(
        (status, &made["token"]["workspaces"]),
        (200, &json!([MINE]))
    );

    // never one that sees more: all of them, the second workspace, or a name of none
    let (status, all, text) = tokens(&post, "", key(Value::Null)).await;
    assert_eq!(status, 403, "{text}");
    assert_eq!(
        (&all["required"], &all["missing"]),
        (&json!([]), &json!([]))
    );
    assert!(
        all["message"]
            .as_str()
            .unwrap()
            .contains("sees only some workspaces")
    );
    let (status, theirs, text) = tokens(&post, "", key(json!([MINE, THEIRS]))).await;
    assert_eq!(status, 403, "{text}");
    assert_eq!(world.leak(&text), None, "the refusal names no workspace");
    let (_, ghost, _) = tokens(&post, "", key(json!([MINE, GHOST]))).await;
    assert_eq!(
        theirs, ghost,
        "a workspace out of sight is refused as one the hub has not"
    );
    let (status, _, text) = tokens(&post, "", key(json!([]))).await;
    assert_eq!(status, 422, "{text}");

    // it does not lift a limit: its own, or the one of a key it made
    let own = format!("/{}", world.limited_id);
    for (path, body) in [
        (own.clone(), json!({ "workspaces": null })),
        (own.clone(), json!({ "workspaces": [MINE, THEIRS] })),
        (format!("/{sibling}"), json!({ "workspaces": null })),
        (format!("/{sibling}"), json!({ "workspaces": [THEIRS] })),
    ] {
        let (status, _, text) = tokens(&patch, &path, body.clone()).await;
        assert_eq!(status, 403, "PATCH /tokens{path} {body}: {text}");
        assert_eq!(world.leak(&text), None);
    }
    let (_, me, _) = {
        let (status, text) = world.get(&world.limited, "/me").await;
        (status, serde_json::from_str::<Value>(&text).unwrap(), text)
    };
    assert_eq!(me["workspaces"], json!([MINE]), "its limit stands");

    // it reaches no token that sees more: the owner's device, a key of both workspaces
    let wide = world
        .owner_puts(
            post.clone(),
            "/tokens",
            json!({ "label": "wide", "kind": "key", "preset": "read-only",
                "workspaces": [MINE, THEIRS] }),
        )
        .await["token"]["id"]
        .as_i64()
        .unwrap();
    let unlimited = world
        .owner_puts(
            post.clone(),
            "/tokens",
            json!({ "label": "all", "kind": "key", "preset": "read-only" }),
        )
        .await["token"]["id"]
        .as_i64()
        .unwrap();
    for id in [wide, unlimited] {
        for (method, path, body) in [
            (&patch, format!("/{id}"), json!({ "label": "renamed" })),
            (&patch, format!("/{id}"), json!({ "workspaces": [MINE] })),
            (&post, format!("/{id}/renew"), json!({})),
            (&delete, format!("/{id}"), json!({})),
        ] {
            let (status, _, text) = tokens(method, &path, body).await;
            assert_eq!(status, 403, "{method} /tokens{path}: {text}");
            assert!(text.contains("a token that sees more"), "{text}");
            assert_eq!(world.leak(&text), None);
        }
    }
    // the list says that they see more, and not what
    let (status, listed) = world.get(&world.limited, "/tokens").await;
    assert_eq!(status, 200);
    assert_eq!(world.leak(&listed), None, "GET /tokens");
    let listed: Value = serde_json::from_str(&listed).unwrap();
    let row = |id: i64| {
        listed["tokens"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == id)
            .unwrap_or_else(|| panic!("no token {id} in {listed}"))
            .clone()
    };
    assert_eq!(
        (&row(wide)["workspaces"], &row(wide)["sees_more"]),
        (&json!([MINE]), &json!(true))
    );
    assert_eq!(
        (&row(unlimited)["workspaces"], &row(unlimited)["sees_more"]),
        (&Value::Null, &json!(true))
    );
    assert_eq!(
        (&row(sibling)["workspaces"], &row(sibling)["sees_more"]),
        (&json!([MINE]), &json!(false))
    );

    // a key that sees all limits and lifts: the limited key's stream ends with the change
    let listening = Listener::open(world.addr, &world.limited).await;
    let changed = world
        .owner_puts(
            patch.clone(),
            &format!("/tokens/{}", world.limited_id),
            json!({ "workspaces": [MINE, THEIRS] }),
        )
        .await;
    assert_eq!(changed["token"]["workspaces"], json!([MINE, THEIRS]));
    listening.until(Listener::ended).await;
    assert!(listening.ended(), "a changed limit ends the token's stream");
    let (_, session) = world
        .get(&world.limited, &format!("/sessions/{THEIRS_LIVE}"))
        .await;
    assert!(
        session.contains(&format!("{THEIRS} title")),
        "it sees the second now"
    );
    let lifted = world
        .owner_puts(
            patch.clone(),
            &format!("/tokens/{}", world.limited_id),
            json!({ "workspaces": null }),
        )
        .await;
    assert_eq!(lifted["token"]["workspaces"], Value::Null);
    // a name the hub does not have is refused to who sees all, by name
    let (status, unknown) = world
        .send(&world.owner, post.clone(), "/tokens", key(json!([GHOST])))
        .await;
    assert_eq!(status, 422, "{unknown}");
    assert!(unknown.contains(GHOST), "{unknown}");
}

#[tokio::test]
async fn a_session_only_its_transcript_tells_of_opens_to_who_sees_it() {
    let world = world("transcript").await;
    let path = |id: &str| format!("/sessions/{id}");
    for token in [&world.owner, &world.limited] {
        let (status, body) = world.get(token, &path(MINE_PAST)).await;
        assert_eq!(status, 200, "{body}");
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["session"]["id"], MINE_PAST);
        assert_eq!(body["session"]["activity"], "gone");
        assert_eq!(body["session"]["workspace"], MINE);
        assert_eq!(body["conversation"]["exchanges"], json!([]));
    }
    assert_eq!(world.get(&world.owner, &path(THEIRS_PAST)).await.0, 200);
    let theirs = world.get(&world.limited, &path(THEIRS_PAST)).await;
    let ghost = world.get(&world.limited, &path(GHOST_SESSION)).await;
    assert_eq!(theirs, ghost, "refused as one there is not");
    assert_eq!(theirs.0, 404);
}

#[tokio::test]
async fn a_limited_key_s_figures_are_those_of_its_workspaces() {
    let world = world("figures").await;
    // what the limited key reads everywhere is what the owner reads of that workspace alone
    let until = now_ms();
    let span = format!("since={}&until={until}", until - 86_400_000);
    for path in [
        format!("/history?{span}"),
        format!("/analytics?{span}"),
        "/prompts?limit=50".to_owned(),
        "/past?limit=50".to_owned(),
    ] {
        let path = path.as_str();
        let (status, limited) = world.get(&world.limited, path).await;
        let (_, scoped) = world
            .get(&world.owner, &format!("{path}&workspace={MINE}"))
            .await;
        assert_eq!(status, 200, "{limited}");
        let (mut limited, mut scoped): (Value, Value) = (
            serde_json::from_str(&limited).unwrap(),
            serde_json::from_str(&scoped).unwrap(),
        );
        // NOTE: the account's limits are one figure for all the work, and a clock
        for answer in [&mut limited, &mut scoped] {
            if let Some(fields) = answer.as_object_mut() {
                // NOTE: and how many sessions the list knows of is a count of what is in sight
                fields.retain(|key, _| !matches!(key.as_str(), "limits" | "now" | "indexed"));
            }
        }
        assert_eq!(limited, scoped, "GET {path}");
        let (_, all) = world.get(&world.owner, path).await;
        assert_ne!(
            serde_json::from_str::<Value>(&all).unwrap(),
            scoped,
            "GET {path}: the owner's figures hold more than the first workspace's"
        );
    }
    // the workspace sync's pushes, conflicts and transfers are counted over the units in sight
    let counts = |text: &str| {
        let stats: Value = serde_json::from_str(text).unwrap();
        let sum = |rows: &Value, field: &str| -> u64 {
            let rows = rows.as_array().unwrap().iter();
            rows.map(|row| row[field].as_u64().unwrap()).sum()
        };
        let conflicts = stats["conflicts"].as_array().unwrap().iter();
        (
            sum(&stats["pushes"], "pushes"),
            sum(&stats["pushes"], "bytes"),
            conflicts.map(|c| c[1].as_u64().unwrap()).sum::<u64>(),
            stats["transfers"].as_array().unwrap().len(),
        )
    };
    let (_, limited) = world.get(&world.limited, "/workspace/stats").await;
    let (_, all) = world.get(&world.owner, "/workspace/stats").await;
    assert_eq!(counts(&limited), (1, 700, 1, 1), "{limited}");
    assert_eq!(counts(&all), (2, 1400, 2, 2), "{all}");
}

// --- notifications ----------------------------------------------------------

/// Where the stand-in push service has the device named `name`.
fn endpoint(name: &str) -> String {
    format!("https://push.example/{name}")
}

/// Opens a permission prompt in `session` under the collector's id `id`:
/// its notice has the buttons Allow and Deny.
async fn prompt(hub: &Hub, id: &str, session: &str, cwd: &str) {
    let payload = json!({
        "session_id": session,
        "cwd": cwd,
        "hook_event_name": "PermissionRequest",
        "tool_name": "Bash",
        "tool_input": { "command": format!("ls {cwd}"), "description": "List the files" },
    });
    hub.send(Cmd::Ask {
        host: HOST.into(),
        id: id.into(),
        envelope: Box::new(envelope(Source::Hook, now_ms(), payload)),
    })
    .await
    .unwrap();
}

impl World {
    /// Registers a device for notifications as `key`, at the desk or
    /// not; its subscription.
    async fn subscribes(&self, key: &str, name: &str, desk: bool) -> push::Subscription {
        let body = json!({
            "endpoint": endpoint(name),
            "desk": desk,
            "keys": {
                "p256dh": "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
                "auth": "BTBZMqHH6r4Tts7J_aSIgg",
            },
        });
        let (status, answer) = self
            .send(key, Method::POST, "/push/subscriptions", body)
            .await;
        assert_eq!(status, 200, "subscribing {name}: {answer}");
        let all = self
            .store
            .exec(|conn| push::subscriptions(conn))
            .await
            .unwrap()
            .unwrap();
        let found = all.into_iter().find(|s| s.endpoint == endpoint(name));
        found.unwrap_or_else(|| panic!("{name} is not subscribed"))
    }

    /// What the device `name` was sent so far of the kind `kind` (`show`,
    /// `close`): each message's tag and the message.
    fn told(&self, name: &str, kind: &str) -> Vec<(String, Value)> {
        let sent = self.sent.sent().into_iter();
        sent.filter(|m| m.endpoint == endpoint(name) && m.payload["type"] == kind)
            .map(|m| (m.payload["tag"].as_str().unwrap().to_owned(), m.payload))
            .collect()
    }

    /// Waits until the device `name` was sent a message of `kind` for
    /// each of `tags`. With the device that subscribed last, every device
    /// before it has been sent its own by then.
    async fn waits(&self, name: &str, kind: &str, tags: &[&str]) {
        for tries in 0.. {
            let told = self.told(name, kind);
            let missing: Vec<&&str> = tags
                .iter()
                .filter(|tag| !told.iter().any(|(t, _)| t == **tag))
                .collect();
            if missing.is_empty() {
                return;
            }
            assert!(
                tries < 400,
                "{name} was never sent the {kind} of {missing:?}; it has {:?}",
                told.iter().map(|(tag, _)| tag).collect::<Vec<_>>()
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// The notice of `tag` the device `name` was sent.
    fn notice(&self, name: &str, tag: &str) -> Value {
        let told = self.told(name, "show");
        let found = told.into_iter().find(|(t, _)| t == tag);
        found
            .unwrap_or_else(|| panic!("{name} was not sent {tag}"))
            .1
    }

    /// The key in the links of the buttons `name` was sent with `tag`.
    fn key(&self, name: &str, tag: &str) -> String {
        let notice = self.notice(name, tag);
        let key = notice["key"].as_str();
        key.unwrap_or_else(|| panic!("{name}'s notice of {tag} has no key: {notice}"))
            .to_owned()
    }

    /// The own secret of the prompt behind the notice `tag`: what the hub
    /// keeps to itself.
    fn secret(&self, tag: &str) -> String {
        let notes = self.notes.borrow();
        let note = notes.iter().find(|n| n.seq == tag);
        let secret = note.and_then(|n| n.content.secret.clone());
        secret.unwrap_or_else(|| panic!("no prompt waits behind {tag}"))
    }

    /// A press of the button `action` with `key`, as a service worker
    /// sends it: no token, the key alone.
    async fn press(&self, key: &str, action: &str) -> (u16, String) {
        let path = format!("/act/{key}/{action}");
        read(self.addr, &Method::POST, &path, None, None).await
    }

    /// The owner's change of the limited key's token: it must work.
    async fn owner_changes(&self, body: Value) {
        self.owner_puts(Method::PATCH, &format!("/tokens/{}", self.limited_id), body)
            .await;
    }
}

#[tokio::test]
async fn a_device_is_notified_of_nothing_its_key_does_not_see() {
    let world = world("push").await;
    // --- the devices: each key's own, and the hub's configured token's last
    let minted = world
        .owner_puts(
            Method::POST,
            "/tokens",
            json!({ "label": "observer", "kind": "key", "preset": "observer", "workspaces": [MINE] }),
        )
        .await;
    let observer = minted["secret"].as_str().unwrap().to_owned();
    let owner_sub = world.subscribes(&world.owner, "owner", false).await;
    // NOTE: at the desk: told at the desk's time, before the witness, and no more for it
    let limited_sub = world.subscribes(&world.limited, "limited", true).await;
    let observer_sub = world.subscribes(&observer, "observer", false).await;
    let witness_sub = world.subscribes("boot", "witness", false).await;
    assert_eq!(limited_sub.token_id, Some(world.limited_id));
    assert!(limited_sub.desk && !witness_sub.desk);
    assert_eq!(witness_sub.token_id, None, "the hub's own token has no row");
    // --- every session notifies, and at once
    world
        .owner_puts(
            Method::PUT,
            "/settings/notify.workspaces",
            json!({ "value": [] }),
        )
        .await;
    for wait in ["notify.delay_secs", "notify.desk_delay_secs"] {
        world
            .owner_puts(
                Method::PUT,
                &format!("/settings/{wait}"),
                json!({ "value": 0 }),
            )
            .await;
    }
    let secret_cwd = format!("{ROOT}/{MINE}/{MINE}-secret");
    session(
        &world.hub,
        SECRET_LIVE,
        MINE,
        &secret_cwd,
        now_ms() - 30_000,
    )
    .await;
    let nowhere = format!("/tmp/{NOWHERE}");
    let mine = ["ask-m1", "ask-m2", "ask-m3", "ask-m4"];
    for (id, session, cwd) in [
        ("m1", MINE_LIVE, cwd(MINE)),
        ("m2", MINE_LIVE, cwd(MINE)),
        ("m3", MINE_LIVE, cwd(MINE)),
        ("m4", MINE_LIVE, cwd(MINE)),
        ("t1", THEIRS_LIVE, cwd(THEIRS)),
        ("n1", NOWHERE_LIVE, nowhere),
        ("s1", SECRET_LIVE, secret_cwd.clone()),
    ] {
        prompt(&world.hub, id, session, &cwd).await;
    }
    let conflict = |ws: &str| format!("ws-conflict-{HOST}-{}-src/{ws}.rs", unit(ws));
    let (mine_conflict, their_conflict) = (conflict(MINE), conflict(THEIRS));
    let mut everything = mine.to_vec();
    everything.extend([
        "ask-t1",
        "ask-n1",
        "ask-s1",
        &mine_conflict,
        &their_conflict,
    ]);
    world.waits("witness", "show", &everything).await;

    // --- the seed tells: a device that sees everything is sent the other workspace's
    // prompt, the one in no workspace and the other workspace's conflict
    let tags = |name: &str| -> BTreeSet<String> {
        world
            .told(name, "show")
            .into_iter()
            .map(|(tag, _)| tag)
            .collect()
    };
    let all: BTreeSet<String> = everything.iter().map(|tag| (*tag).to_owned()).collect();
    assert_eq!(tags("owner"), all);
    assert_eq!(tags("witness"), all);
    for (tag, marker) in [
        ("ask-t1", THEIRS),
        ("ask-n1", NOWHERE),
        (their_conflict.as_str(), THEIRS),
    ] {
        let notice = world.notice("owner", tag).to_string();
        assert!(
            notice.contains(marker),
            "the seed's notice {tag} names no {marker}: the test proves nothing: {notice}"
        );
    }
    // --- and a key held to the first workspace is sent nothing of the rest
    let within: BTreeSet<String> = mine
        .iter()
        .copied()
        .chain(["ask-s1", mine_conflict.as_str()])
        .map(str::to_owned)
        .collect();
    let theirs: Vec<&str> = within.iter().map(String::as_str).collect();
    for name in ["limited", "observer"] {
        // NOTE: each device is sent its own; the witness having all of its is no word on these
        world.waits(name, "show", &theirs).await;
        assert_eq!(tags(name), within, "what {name}'s device was sent");
        for sent in world.sent.sent() {
            if sent.endpoint != endpoint(name) {
                continue;
            }
            if let Some(found) = world.leak(&sent.payload.to_string()) {
                panic!(
                    "LEAK in a notification: {name}'s device is sent {found:?}: {}",
                    sent.payload
                );
            }
        }
    }
    // --- the buttons follow the key: an observer's notice opens the panel and answers nothing
    let buttons = |name: &str, tag: &str| world.notice(name, tag)["buttons"].clone();
    let both = json!([
        { "label": "Allow", "action": "allow" },
        { "label": "Deny", "action": "deny" },
    ]);
    assert_eq!(buttons("limited", "ask-m1"), both);
    assert_eq!(buttons("owner", "ask-t1"), both);
    let seen = world.notice("observer", "ask-m1");
    assert_eq!((&seen["buttons"], seen.get("key")), (&json!([]), None));
    let full = world.notice("limited", "ask-m1");
    assert_eq!(
        (
            &seen["title"],
            &seen["body"],
            &seen["url"],
            &seen["session"]
        ),
        (
            &full["title"],
            &full["body"],
            &full["url"],
            &full["session"]
        ),
        "the notice itself is the same"
    );
    // a private project's prompt: in full for the key that shows them, in plain for the others
    assert_eq!(
        world.notice("limited", "ask-s1")["session"],
        json!(SECRET_LIVE)
    );
    for name in ["observer", "witness"] {
        let plain = world.notice(name, "ask-s1");
        assert_eq!(
            (
                &plain["title"],
                &plain["session"],
                &plain["buttons"],
                plain.get("key")
            ),
            (
                &json!("A private session needs you"),
                &json!(""),
                &json!([]),
                None
            ),
            "{name}"
        );
    }
    // --- a link is its device's own, and no message holds a prompt's own secret
    let keys: BTreeSet<String> = ["owner", "limited", "witness"]
        .map(|name| world.key(name, "ask-m1"))
        .into();
    assert_eq!(keys.len(), 3, "one key per device");
    assert_ne!(
        world.key("limited", "ask-m1"),
        world.key("limited", "ask-m2")
    );
    let whole: String = world
        .sent
        .sent()
        .iter()
        .map(|m| m.payload.to_string())
        .collect();
    for tag in ["ask-m1", "ask-t1", "ask-n1", "ask-s1"] {
        assert!(
            !whole.contains(&world.secret(tag)),
            "{tag}'s secret was sent"
        );
    }

    // --- at the click: the key's token must still work, hold the code and see the session
    let done = (200, "done".to_owned());
    assert_eq!(
        world.press(&world.key("limited", "ask-m1"), "allow").await,
        done
    );
    // every refusal is the same answer, whatever its reason: first, a prompt that is closed
    let gone = world.press(&world.key("limited", "ask-m1"), "allow").await;
    assert_eq!(gone.0, 410, "{}", gone.1);
    assert!(
        world.leak(&gone.1).is_none() && !gone.1.contains("sessions:"),
        "{}",
        gone.1
    );
    // what the link was before a device had its own: the prompt's secret
    assert_eq!(world.press(&world.secret("ask-m2"), "allow").await, gone);
    // a made-up key, one of the right form, another subscription's proof
    let m2 = world.key("limited", "ask-m2");
    let proof = m2.split_once('.').unwrap().1;
    for made_up in [
        "nonsense".to_owned(),
        format!("{}.{}", limited_sub.id, "0".repeat(32)),
        format!("{}.{proof}", owner_sub.id),
        format!("987654.{proof}"),
    ] {
        assert_eq!(world.press(&made_up, "allow").await, gone, "{made_up}");
    }
    // a button the notice never had
    assert_eq!(world.press(&m2, "stop").await, gone);
    // a key made for the observer's device from the secret: its token answers no prompt
    let forged = push::act_key(&world.secret("ask-m2"), &observer_sub);
    assert_eq!(world.press(&forged, "allow").await, gone);
    // one made for the limited key's device, for what its token does not see
    for tag in ["ask-t1", "ask-n1"] {
        let forged = push::act_key(&world.secret(tag), &limited_sub);
        assert_eq!(world.press(&forged, "allow").await, gone, "{tag}");
    }
    // a lowered grant
    world
        .owner_changes(json!({ "codes": ["sessions:read", "push:manage"] }))
        .await;
    assert_eq!(world.press(&m2, "allow").await, gone);
    world.owner_changes(json!({ "preset": "owner" })).await;
    // a limit that puts the session out of sight
    world.owner_changes(json!({ "workspaces": [THEIRS] })).await;
    assert_eq!(world.press(&m2, "allow").await, gone);
    world.owner_changes(json!({ "workspaces": [MINE] })).await;
    // it was the grant and the limit alone: the same link works again
    // NOTE: allowed, not denied: a denial ends the turn and the session's other prompts
    assert_eq!(world.press(&m2, "allow").await, done);
    // a revoked token
    let m3 = world.key("limited", "ask-m3");
    let (status, answer) = world
        .send(
            &world.owner,
            Method::DELETE,
            &format!("/tokens/{}", world.limited_id),
            Value::Null,
        )
        .await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(world.press(&m3, "allow").await, gone);
    // NOTE: the prompts were open all along: a device that may answers them
    assert_eq!(
        world.press(&world.key("owner", "ask-m3"), "allow").await,
        done
    );
    assert_eq!(
        world.press(&world.key("owner", "ask-t1"), "allow").await,
        done
    );
    assert_eq!(
        world.press(&world.key("witness", "ask-n1"), "deny").await,
        done
    );

    // --- a notice is taken down only where it was shown
    world
        .waits(
            "witness",
            "close",
            &["ask-m1", "ask-m2", "ask-m3", "ask-t1", "ask-n1"],
        )
        .await;
    for name in ["limited", "observer"] {
        for (tag, close) in world.told(name, "close") {
            assert!(
                within.contains(&tag),
                "{name}'s device is told that {tag} ended: {close}"
            );
        }
    }
    let closed: Vec<String> = world
        .told("observer", "close")
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert!(closed.contains(&"ask-m1".to_owned()), "{closed:?}");
}

/// What a device sets of its own subscription (`PUT /push/prefs`): its
/// kinds and whether it stands at the desk, each left as it is when the
/// request leaves it out.
#[tokio::test]
async fn a_device_sets_its_kinds_and_where_it_stands_each_by_itself() {
    let world = world("prefs").await;
    let sub = world.subscribes(&world.owner, "desk", true).await;
    assert!(sub.desk && sub.categories.is_none());
    let put = |body: Value| world.send(&world.owner, Method::PUT, "/push/prefs", body);
    let held = || async {
        let all = world.store.exec(|conn| push::subscriptions(conn)).await;
        let sub = all.unwrap().unwrap().remove(0);
        (sub.categories.map(|kinds| kinds.join(",")), sub.desk)
    };
    let at = endpoint("desk");
    // the kinds alone: it still stands at the desk
    let (status, _) = put(json!({ "endpoint": at, "categories": ["permission"] })).await;
    assert_eq!(
        (status, held().await),
        (200, (Some("permission".into()), true))
    );
    // the desk alone: its kinds stay
    let (status, _) = put(json!({ "endpoint": at, "desk": false })).await;
    assert_eq!(
        (status, held().await),
        (200, (Some("permission".into()), false))
    );
    // null is every kind, which leaving the field out is not
    let (status, _) = put(json!({ "endpoint": at, "categories": null, "desk": true })).await;
    assert_eq!((status, held().await), (200, (None, true)));
    // the panel reads it back with the devices
    let (_, listed) = world
        .send(&world.owner, Method::GET, "/push", Value::Null)
        .await;
    let listed: Value = serde_json::from_str(&listed).unwrap();
    assert_eq!(listed["subscriptions"][0]["desk"], json!(true));
    // what is refused changes nothing
    for (body, refused) in [
        (json!({ "endpoint": endpoint("none"), "desk": false }), 404),
        (
            json!({ "endpoint": at, "categories": ["loud"], "desk": false }),
            422,
        ),
        (json!({ "endpoint": at, "desk": "no" }), 422),
        (json!({ "endpoint": at, "desks": false }), 422),
    ] {
        let (status, answer) = put(body.clone()).await;
        assert_eq!(status, refused, "{body}: {answer}");
    }
    assert_eq!(held().await, (None, true));
}

#[tokio::test]
async fn a_project_request_is_seen_and_answered_only_within_sight() {
    let world = world("requests").await;
    let both = [(MINE, MINE_LIVE), (THEIRS, THEIRS_LIVE)];
    // a directory in each workspace that is no project
    world
        .hub
        .send(Cmd::Dirs {
            host: HOST.into(),
            dirs: both
                .iter()
                .map(|(ws, _)| ((*ws).to_owned(), vec![app(ws), format!("{ws}-extra")]))
                .collect(),
        })
        .await
        .unwrap();
    // two devices: one that only answers prompts, and the limited key's, which also
    // manages projects (subscribed last: the one waited for)
    let minted = world
        .owner_puts(
            Method::POST,
            "/tokens",
            json!({ "label": "answers", "kind": "key",
                "codes": ["sessions:read", "sessions:answer", "push:manage"] }),
        )
        .await;
    let answers = minted["secret"].as_str().unwrap().to_owned();
    world.subscribes(&answers, "answers", false).await;
    world.subscribes(&world.limited, "limited", false).await;
    for wait in ["notify.delay_secs", "notify.desk_delay_secs"] {
        world
            .owner_puts(
                Method::PUT,
                &format!("/settings/{wait}"),
                json!({ "value": 0 }),
            )
            .await;
    }
    // a session asks for each, once the devices are there to be told
    for (n, (ws, live)) in both.iter().enumerate() {
        world
            .hub
            .send(Cmd::Call {
                host: HOST.into(),
                id: 900 + n as u64,
                call: Call::ProjectRequest {
                    who: Who {
                        session: Some((*live).to_owned()),
                        pid: None,
                        cwd: Some(cwd(ws)),
                    },
                    project: format!("{ws}-extra"),
                    why: Some(format!("{ws} notes belong there")),
                },
            })
            .await
            .unwrap();
    }
    let mut open = Vec::new();
    // NOTE: a slow machine takes its time in the store; 30 s is far past it
    for _ in 0..3_000 {
        open = world.hub.requests().await.unwrap();
        if open.len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(open.len(), 2, "{open:?}");
    let ask_of = |ws: &str| {
        open.iter()
            .find(|r| r.workspace == ws)
            .map(|r| r.ask.clone())
            .unwrap()
    };

    // the Projects page: the owner reads both requests, the limited key its own
    let requests = |body: &str| -> Vec<String> {
        serde_json::from_str::<Value>(body).unwrap()["requests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let (status, all) = world.get(&world.owner, "/projects").await;
    assert_eq!(status, 200, "{all}");
    assert_eq!(requests(&all).len(), 2);
    let (status, body) = world.get(&world.limited, "/projects").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(requests(&body), [format!("{MINE}-extra")]);
    if let Some(found) = world.leak(&body) {
        panic!("LEAK in GET /projects: the limited key reads {found:?}");
    }
    // the prompt on the session, and the directories New project offers
    let (status, body) = world
        .get(&world.limited, &format!("/sessions/{MINE_LIVE}"))
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains(&format!("{MINE}-extra")), "{body}");
    let (status, body) = world
        .get(
            &world.limited,
            &format!("/manage/directories/{MINE}?host={HOST}"),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let listed: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        listed["directories"],
        json!([
            { "name": app(MINE), "standing": "listed", "git": false },
            { "name": format!("{MINE}-extra"), "standing": "none", "git": false },
        ])
    );
    // a name on the machines: only of a workspace in sight, and nothing of the other
    let check = |ws: &str| format!("/manage/project-check?workspace={ws}&name={}", app(MINE));
    let (status, body) = world.get(&world.limited, &check(MINE)).await;
    assert_eq!(status, 200, "{body}");
    assert!(world.leak(&body).is_none(), "{body}");
    let said: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        (&said["standing"], &said["machines"][0]["state"]),
        (&json!("listed"), &json!("there"))
    );
    let (status, _) = world.get(&world.limited, &check(THEIRS)).await;
    assert_eq!(status, 404);
    let (status, _) = world
        .get(
            &world.limited,
            &format!("/manage/directories/{THEIRS}?host={HOST}"),
        )
        .await;
    assert_eq!(status, 404);

    // answering: not the other workspace's, and not without managing projects
    let allow = json!({ "action": "allow" });
    let (status, body) = world
        .send(
            &world.limited,
            Method::POST,
            &format!("/sessions/{THEIRS_LIVE}/asks/{}", ask_of(THEIRS)),
            allow.clone(),
        )
        .await;
    assert_eq!(status, 404, "{body}");
    // its own session with the other's prompt: no such prompt there
    let (status, body) = world
        .send(
            &world.limited,
            Method::POST,
            &format!("/sessions/{MINE_LIVE}/asks/{}", ask_of(THEIRS)),
            allow.clone(),
        )
        .await;
    assert_eq!(status, 409, "{body}");
    assert!(world.leak(&body).is_none(), "{body}");
    let mine = format!("/sessions/{MINE_LIVE}/asks/{}", ask_of(MINE));
    let (status, body) = world
        .send(&answers, Method::POST, &mine, allow.clone())
        .await;
    assert_eq!(status, 403, "{body}");
    assert!(body.contains("projects:manage"), "{body}");
    assert_eq!(world.hub.requests().await.unwrap().len(), 2);

    // the notification: its buttons only for the device that manages projects, and
    // the other workspace's request for neither
    let tag = format!("ask-{}", ask_of(MINE));
    world.waits("limited", "show", &[&tag]).await;
    let buttons = |name: &str| world.notice(name, &tag)["buttons"].clone();
    assert_eq!(
        buttons("limited"),
        json!([
            { "label": "Add", "action": "project_allow" },
            { "label": "Refuse", "action": "project_deny" },
        ])
    );
    assert_eq!(buttons("answers"), json!([]));
    assert_eq!(
        world.notice("limited", &tag)["title"],
        json!(format!("Claude wants a new project: {MINE}-extra"))
    );
    let other = format!("ask-{}", ask_of(THEIRS));
    assert!(
        world
            .told("limited", "show")
            .iter()
            .all(|(t, _)| *t != other)
    );
    // an action of another prompt's does not answer it
    let key = world.key("limited", &tag);
    let (status, body) = world.press(&key, "allow").await;
    assert!(status >= 400, "{status} {body}");
    assert_eq!(world.hub.requests().await.unwrap().len(), 2);

    // the limited key manages projects in its workspace: its button adds the directory
    let (status, body) = world.press(&key, "project_allow").await;
    assert!((200..300).contains(&status), "{status} {body}");
    for _ in 0..3_000 {
        if world.hub.requests().await.unwrap().len() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // answered: the panel's answer to the same prompt finds none
    let (status, body) = world.send(&world.limited, Method::POST, &mine, allow).await;
    assert_eq!(status, 409, "{body}");
    let left = world.hub.requests().await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].workspace, THEIRS);
    let (status, body) = world
        .get(
            &world.limited,
            &format!("/manage/directories/{MINE}?host={HOST}"),
        )
        .await;
    assert_eq!(status, 200);
    assert!(
        body.contains(&format!(
            r#"{{"name":"{MINE}-extra","standing":"listed","git":false}}"#
        )),
        "{body}"
    );
}

#[tokio::test]
async fn a_project_is_added_from_its_directory_removed_and_restored() {
    let world = world("registry").await;
    let extra = format!("{MINE}-extra");
    let body = |name: &str, part: &str| json!({ "workspace": MINE, "name": name, "machines": { HOST: part } });
    let add = body(&extra, "use");
    let post = |path: String, body: Value| {
        let world = &world;
        async move { world.send(&world.owner, Method::POST, &path, body).await }
    };
    let projects = || async {
        let (status, body) = world.get(&world.owner, "/projects").await;
        assert_eq!(status, 200, "{body}");
        let all: Value = serde_json::from_str(&body).unwrap();
        let mine = all["workspaces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["name"] == MINE)
            .unwrap()
            .clone();
        let names = |list: &Value, key: &str| -> Vec<String> {
            list.as_array()
                .unwrap()
                .iter()
                .filter_map(|p| p[key].as_str().map(str::to_owned))
                .collect()
        };
        (
            names(&mine["projects"], "project"),
            names(&mine["removed"], "name"),
        )
    };

    // only a directory the machine has is added
    let (status, said) = post("/manage/projects".into(), body("nowhere", "use")).await;
    assert_eq!(status, 409, "{said}");
    assert!(said.contains("has no directory nowhere"), "{said}");
    world
        .hub
        .send(Cmd::Dirs {
            host: HOST.into(),
            dirs: [MINE, THEIRS]
                .iter()
                .map(|ws| ((*ws).to_owned(), vec![app(ws), format!("{ws}-extra")]))
                .collect(),
        })
        .await
        .unwrap();
    // a new directory of that name is refused: the machine has one
    let (status, said) = post("/manage/projects".into(), body(&extra, "make")).await;
    assert_eq!(status, 409, "{said}");
    assert!(said.contains("already"), "{said}");
    assert!(!projects().await.0.contains(&extra));

    let (status, body) = post("/manage/projects".into(), add.clone()).await;
    assert_eq!(status, 201, "{body}");
    // a project without a note has its entry, and sessions start in it
    assert!(projects().await.0.contains(&extra));
    let (_, targets) = world.get(&world.owner, "/launch-targets").await;
    assert!(targets.contains(&extra), "{targets}");
    let (status, body) = post("/manage/projects".into(), add.clone()).await;
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("already"), "{body}");

    // a note under it, then it is removed: a tombstone, its note archived
    let slug = format!("{MINE}-extra-note");
    world
        .owner_puts(
            Method::PUT,
            &format!("/notes/{MINE}/{slug}"),
            json!({ "kind": "memory", "title": "kept", "body": "what is kept", "project": extra }),
        )
        .await;
    let remove = format!("/manage/projects/{MINE}/{extra}/remove");
    let (status, body) = post(
        remove.clone(),
        json!({ "confirm": extra, "directory": { "where": "keep" },
            "notes": { "action": "archive" } }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (listed, removed) = projects().await;
    assert!(
        !listed.contains(&extra) && removed.contains(&extra),
        "{listed:?} {removed:?}"
    );
    let (_, targets) = world.get(&world.owner, "/launch-targets").await;
    assert!(!targets.contains(&extra), "{targets}");
    // what is done to a project is not done to a removed one
    let (status, _) = post(
        remove,
        json!({ "confirm": extra, "directory": { "where": "keep" },
        "notes": { "action": "archive" } }),
    )
    .await;
    assert_eq!(status, 404);
    // its name is taken, and New project is told so
    let path = format!("/manage/project-check?workspace={MINE}&name={extra}");
    let (status, said) = world.get(&world.owner, &path).await;
    assert_eq!(status, 200, "{said}");
    let said: Value = serde_json::from_str(&said).unwrap();
    assert_eq!(said["standing"], "removed");
    // not made again, not renamed onto, no note filed under it
    let (status, body) = post("/manage/projects".into(), add).await;
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("restore it"), "{body}");
    let (status, body) = post(
        format!("/manage/projects/{MINE}/{}/rename", app(MINE)),
        json!({ "to": extra }),
    )
    .await;
    assert_eq!(status, 409, "{body}");
    let (status, body) = world
        .send(
            &world.owner,
            Method::PUT,
            &format!("/notes/{MINE}/{MINE}-other-note"),
            json!({ "kind": "memory", "title": "new", "body": "x", "project": extra }),
        )
        .await;
    assert_eq!(status, 422, "{body}");

    // restored with its notes
    let restore = format!("/manage/projects/{MINE}/{extra}/restore");
    let (status, body) = world
        .send(
            &world.limited,
            Method::POST,
            &restore.replace(MINE, THEIRS),
            json!({ "notes": true }),
        )
        .await;
    assert_eq!(status, 404, "{body}");
    let (status, body) = post(restore.clone(), json!({ "notes": true })).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({ "notes": 1, "directory": null })
    );
    let (listed, removed) = projects().await;
    assert!(
        listed.contains(&extra) && !removed.contains(&extra),
        "{listed:?} {removed:?}"
    );
    let (_, note) = world
        .get(&world.owner, &format!("/notes/{MINE}/{slug}"))
        .await;
    assert!(note.contains(r#""status":"active""#), "{note}");
    let (status, body) = post(restore, json!({ "notes": true })).await;
    assert_eq!(status, 409, "{body}");
}

/// One import of the copy `found` as `key`: the status, and the one
/// result.
async fn import(world: &World, key: &str, found: &str, publish: bool) -> (u16, Value) {
    let body = json!({
        "items": [{ "found": found.parse::<i64>().unwrap(), "name": "imported" }],
        "publish": publish,
    });
    let (status, answer) = world
        .send(key, Method::POST, "/harness/found/import", body)
        .await;
    let answer: Value = serde_json::from_str(&answer).unwrap();
    (status, answer["results"][0].clone())
}

#[tokio::test]
async fn a_limited_key_imports_only_what_its_workspaces_machines_found() {
    let world = world("imports").await;
    let (_, before) = world.get(&world.owner, "/harness?removed=1").await;
    // another workspace's, a project's of it, the Claude directory's: not there, as a
    // copy the hub has none of
    for (ws, what) in [
        (THEIRS, "found"),
        (THEIRS, "found-project"),
        (THEIRS, "found-secret"),
        (NOWHERE, "found"),
    ] {
        for publish in [false, true] {
            let theirs = world.id(ws, what);
            let (status, refused) = import(&world, &world.limited, theirs, publish).await;
            let (_, ghost) = import(&world, &world.limited, GHOST_ENTRY, publish).await;
            assert_eq!(status, 200, "{refused}");
            assert_eq!(
                refused,
                json!({
                    "found": theirs.parse::<i64>().unwrap(),
                    "refused": { "status": 404, "why": "no such found item" },
                }),
                "{ws} {what}"
            );
            assert_eq!(refused["refused"], ghost["refused"]);
        }
    }
    let (_, after) = world.get(&world.owner, "/harness?removed=1").await;
    assert_eq!(after, before, "nothing was made");
    // its own workspace's it imports, and the entry is that workspace's
    let (status, made) = import(&world, &world.limited, world.id(MINE, "found"), true).await;
    assert_eq!(status, 200, "{made}");
    assert_eq!(
        (&made["version"], &made["published"]),
        (&json!(1), &json!(true))
    );
    let path = format!("/harness/{}", made["entry"]);
    let (status, entry) = world.get(&world.limited, &path).await;
    assert_eq!(status, 200, "{entry}");
    assert_eq!(world.leak(&entry), None);
    let entry: Value = serde_json::from_str(&entry).unwrap();
    assert_eq!(
        entry["entry"]["scope"],
        json!({ "at": "workspace", "workspace": MINE })
    );
    assert_eq!(entry["versions"][0]["found"]["machines"], json!([HOST]));
}

#[tokio::test]
async fn what_is_found_in_a_private_project_is_seen_with_the_project_alone() {
    let world = world("found-private").await;
    // a key that sees every workspace and shows no private project
    let minted = world
        .owner_puts(
            Method::POST,
            "/tokens",
            json!({ "label": "plain", "kind": "key", "preset": "owner" }),
        )
        .await;
    let plain = minted["secret"].as_str().unwrap().to_owned();
    let secret = format!("{MINE}-secret");
    let listed = |text: &str| -> Vec<(String, String)> {
        let list: Value = serde_json::from_str(text).unwrap();
        let found = list["found"].as_array().unwrap();
        let place = |item: &Value| (item["workspace"].to_string(), item["project"].to_string());
        found.iter().map(place).collect()
    };
    let (_, all) = world.get(&world.owner, "/harness/found").await;
    let (status, shown) = world.get(&plain, "/harness/found").await;
    assert_eq!(status, 200, "{shown}");
    assert_eq!((listed(&all).len(), listed(&shown).len()), (7, 5));
    assert!(!shown.contains("-secret"), "{shown}");
    // by its id it is not there: to read, and to import
    let id = world.id(MINE, "found-secret");
    let path = format!("/harness/found/{id}");
    let ghost = world
        .get(&plain, &format!("/harness/found/{GHOST_ENTRY}"))
        .await;
    assert_eq!(world.get(&plain, &path).await, ghost);
    assert_eq!(ghost.0, 404);
    for publish in [false, true] {
        let (_, refused) = import(&world, &plain, id, publish).await;
        assert_eq!(refused["refused"]["status"], 404, "{refused}");
        assert_eq!(refused.get("entry"), None, "{refused}");
    }
    // who shows the project imports it; where the draft came from stays with who sees the project
    let (_, made) = import(&world, &world.owner, id, false).await;
    let entry = format!("/harness/{}", made["entry"]);
    for (key, told) in [(&world.owner, true), (&plain, false)] {
        for path in [entry.clone(), "/harness".to_owned()] {
            let (status, answer) = world.get(key, &path).await;
            assert_eq!(status, 200, "{answer}");
            assert_eq!(answer.contains(&secret), told, "GET {path}: {answer}");
        }
    }
    // the answer to a write says no more than a read: of the version, and of its entry
    let write = |key: &str, method: Method, path: String| {
        let publishes = path.ends_with("/publish");
        let body = if publishes {
            json!({ "back": true })
        } else {
            json!({})
        };
        let (key, world) = (key.to_owned(), &world);
        async move { world.send(&key, method, &path, body).await }
    };
    let version = |n: u32, deed: &str| format!("{entry}/versions/{n}/{deed}");
    let again = || async {
        let (_, made) = import(&world, &world.owner, id, false).await;
        made["version"].as_u64().expect("a further draft")
    };
    let (status, answer) = write(&world.owner, Method::POST, version(1, "reject")).await;
    assert!(
        status == 200 && answer.contains(&secret),
        "{status} {answer}"
    );
    assert_eq!(again().await, 2);
    let (status, answer) = write(&plain, Method::POST, version(2, "reject")).await;
    assert_eq!(status, 200, "{answer}");
    assert!(answer.contains("\"found\":null"), "{answer}");
    assert!(!answer.contains(&secret), "{answer}");
    // and so the answer to a removal: the entry with the draft that waits on it
    assert_eq!(again().await, 3);
    let (status, answer) = write(&world.owner, Method::DELETE, entry.clone()).await;
    assert!(
        status == 200 && answer.contains(&secret),
        "{status} {answer}"
    );
    let (status, answer) = write(&world.owner, Method::POST, version(3, "publish")).await;
    assert!(
        status == 200 && answer.contains(&secret),
        "{status} {answer}"
    );
    let (status, answer) = write(&plain, Method::DELETE, entry.clone()).await;
    assert_eq!(status, 200, "{answer}");
    assert!(answer.contains("\"found\":null"), "{answer}");
    assert!(!answer.contains(&secret), "{answer}");
    // shown on that device, it is there
    let (status, _) = world
        .send(&plain, Method::PUT, "/private", json!({ "show": true }))
        .await;
    assert_eq!(status, 200);
    let (status, copy) = world.get(&plain, &path).await;
    assert!(status == 200 && copy.contains(&secret), "{status} {copy}");
}

#[tokio::test]
async fn a_path_is_completed_only_within_sight() {
    let world = world("paths").await;
    let from = format!("/paths?session={MINE_LIVE}");
    let ask = async |key: &str, dir: &str| -> (bool, Vec<String>) {
        let (status, body) = world.get(key, &format!("{from}&dir={dir}")).await;
        assert_eq!(status, 200, "{dir}: {body}");
        let listed: Value = serde_json::from_str(&body).unwrap();
        let names = listed["entries"].as_array().unwrap();
        (
            listed["found"].as_bool().unwrap(),
            names
                .iter()
                .map(|e| e["name"].as_str().unwrap().to_owned())
                .collect(),
        )
    };
    let nothing = (false, Vec::new());
    // from where the session works, up and across: the limit goes by where a path ends up
    let (owner, limited) = (world.owner.clone(), world.limited.clone());
    let mine = (true, vec![format!("in-{}", cwd(MINE).replace('/', "-"))]);
    assert_eq!(ask(&owner, "").await, mine);
    assert_eq!(ask(&limited, "").await, mine);
    assert_eq!(
        ask(&owner, "../../").await,
        (true, vec![MINE.into(), THEIRS.into()])
    );
    for out in [
        "../../".to_owned(),
        format!("../../{THEIRS}/"),
        format!("{ROOT}/{THEIRS}/"),
        format!("../../{MINE}/../{THEIRS}/"),
        // a link out of its own workspace: the machine says where it leads
        "aside/".to_owned(),
        "/etc/".to_owned(),
        "~/".to_owned(),
    ] {
        assert!(ask(&owner, &out).await.0, "{out}");
        assert_eq!(ask(&limited, &out).await, nothing, "{out}");
    }
    // a private project is no name to a device that does not show it
    let minted = world
        .owner_puts(
            Method::POST,
            "/tokens",
            json!({ "label": "plain", "kind": "key", "preset": "owner" }),
        )
        .await;
    let plain = minted["secret"].as_str().unwrap();
    let secret = format!("{MINE}-secret");
    assert_eq!(
        ask(&owner, "../").await,
        (true, vec![app(MINE), secret.clone()])
    );
    assert_eq!(ask(plain, "../").await, (true, vec![app(MINE)]));
    assert!(ask(&owner, &format!("../{secret}/")).await.0);
    assert_eq!(ask(plain, &format!("../{secret}/")).await, nothing);
    // a session out of sight, or none, starts no path; nor does a place half named
    for (key, path, refused) in [
        (&limited, format!("/paths?session={THEIRS_LIVE}"), 404),
        (&owner, format!("/paths?session={GHOST_SESSION}"), 404),
        (&owner, "/paths?host=desk".to_owned(), 400),
        (&owner, format!("/paths?host=nohost&workspace={MINE}"), 404),
        (&owner, format!("{from}&host=nohost"), 409),
        (&owner, format!("{from}&dir={}", "a".repeat(5000)), 400),
    ] {
        let (status, body) = world.get(key, &path).await;
        assert_eq!(status, refused, "{path}: {body}");
    }
}

#[tokio::test]
async fn the_lists_of_projects_name_only_those_in_sight() {
    let world = world("lists-of-projects").await;
    let minted = world
        .owner_puts(
            Method::POST,
            "/tokens",
            json!({ "label": "plain", "kind": "key", "preset": "owner" }),
        )
        .await;
    let plain = minted["secret"].as_str().unwrap().to_owned();
    let secret = |ws: &str| format!("{ws}/{ws}-secret");
    let open = |ws: &str| format!("{ws}/{}", app(ws));
    let path = "/settings/projects.pinned";
    let pinned = json!([secret(MINE), open(THEIRS), open(MINE), secret(THEIRS)]);
    world
        .owner_puts(Method::PUT, path, json!({ "value": pinned }))
        .await;
    let reads = async |key: &str| -> Value {
        let (_, all) = world.get(key, "/settings").await;
        let all: Value = serde_json::from_str(&all).unwrap();
        all["values"]["projects.pinned"]["value"].clone()
    };
    assert_eq!(reads(&world.owner).await, pinned);
    assert_eq!(reads(&plain).await, json!([open(THEIRS), open(MINE)]));
    assert_eq!(
        reads(&world.limited).await,
        json!([secret(MINE), open(MINE)])
    );
    // a write and a reset answer with what is in sight, and keep the rest
    let (status, held) = world
        .send(
            &world.limited,
            Method::PUT,
            path,
            json!({ "value": [open(MINE)] }),
        )
        .await;
    assert_eq!(status, 200, "{held}");
    assert_eq!(world.leak(&held), None);
    assert_eq!(
        reads(&world.owner).await,
        json!([open(MINE), open(THEIRS), secret(THEIRS)])
    );
    let (status, held) = world.send(&plain, Method::DELETE, path, json!({})).await;
    assert_eq!(status, 200, "{held}");
    assert!(!held.contains("-secret"), "{held}");
    assert_eq!(reads(&world.owner).await, json!([secret(THEIRS)]));
}
