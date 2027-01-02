//! The recorded messages of the protocol. `fixtures/p<N>.to_hub.jsonl` and
//! `fixtures/p<N>.to_collector.jsonl` hold, one message a line, what a
//! collector and a hub of protocol `N` send: the hello, the welcome, and
//! every message, call and answer there is, as that build wrote them.
//!
//! This build has to read every line of every file, which is what proves
//! a change additive; and the files of the current number have to be
//! what this build writes, so a message cannot change without the number.
//! After raising `protocol::VERSION`, add what is new to `fresh_to_hub`
//! or `fresh_to_collector` and run
//! `CCDASH_UPDATE_FIXTURES=1 cargo test protocol`: it writes the new
//! number's files from the newest ones. The files of a number below both
//! minimums may go when a breaking change leaves them unreadable.
//!
//! The current number's files hold every message type there is, and each
//! one a hub sends is either answered by the hub itself when a collector
//! does not understand it (`hub::core::unsupported_answer`) or named as
//! one nothing waits for (`hub::core::UNAWAITED`).

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use super::{
    Call, ECHO_MAX, Frame, MIN_COLLECTOR, MIN_HUB, Reply, ToCollector, ToHub, Unknown, VERSION,
    Was, Who, Wire, collector_refused, decode, echo_in, first_time, hub_refused, not_supported,
};
use crate::{
    completion::{Listed, PathEntry},
    directory::{Below, DirectoryFacts, DirectoryOp, RepoFacts},
    harness::{
        Body, Edit, Encoding, Found, FoundFile, FoundKind, FoundPart, Gone, Kind, On, OnState,
        Place, Proposal, Scope, Wanted, WantedFile, digest,
    },
    hub::core::{UNAWAITED, unsupported_answer},
    knowledge::Hit,
    model::{HostFeatures, HostModel},
    terminal::{Doing, Seat, Shell, TerminalAsk},
    worktrees::WorktreeAsk,
};

const DIR: &str = "src/protocol/fixtures";
/// The two directions of the link, as the files are named.
pub(super) const TO_HUB: &str = "to_hub";
pub(super) const TO_COLLECTOR: &str = "to_collector";

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(DIR)
}

/// The protocol numbers recorded for `direction`, oldest first.
pub(super) fn recorded(direction: &str) -> Vec<u32> {
    let mut numbers: Vec<u32> = std::fs::read_dir(dir())
        .unwrap()
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            name.strip_prefix('p')?
                .strip_suffix(&format!(".{direction}.jsonl"))?
                .parse()
                .ok()
        })
        .collect();
    numbers.sort_unstable();
    numbers
}

/// The messages recorded of protocol `n` in `direction`: the hello or the
/// welcome first.
pub(super) fn lines(n: u32, direction: &str) -> Vec<String> {
    let path = dir().join(format!("p{n}.{direction}.jsonl"));
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A direction's messages: the one that opens the link names the number.
trait Numbered: Wire + Serialize {
    fn number(&mut self, n: u32);
}

impl Numbered for ToHub {
    fn number(&mut self, n: u32) {
        if let ToHub::Hello { v, .. } = self {
            *v = n;
        }
    }
}

impl Numbered for ToCollector {
    fn number(&mut self, n: u32) {
        if let ToCollector::Welcome { v, .. } = self {
            *v = n;
        }
    }
}

/// What a collector sends that the number before the current did not have.
fn fresh_to_hub() -> Vec<ToHub> {
    vec![
        ToHub::Hello {
            v: VERSION,
            host: "rig".into(),
            terminals: Vec::new(),
            features: HostFeatures::default(),
            place: crate::workspace::Place::default(),
            unknown_keys: vec!["hub.tokn".into(), "shels".into()],
        },
        // what goes on in a shell, and a timeout of its own (44)
        ToHub::Terminals {
            shells: [
                (
                    "a1b2c3d4e5f6",
                    "bash",
                    Doing::Running {
                        command: "cargo".into(),
                    },
                    None,
                ),
                (
                    "b2c3d4e5f6a1",
                    "fish",
                    Doing::Idle {
                        since: 1_797_428_010_000,
                    },
                    Some(90),
                ),
            ]
            .map(|(id, command, doing, timeout_mins)| Shell {
                id: id.into(),
                cwd: "/home/demo/code/acme".into(),
                command: command.into(),
                title: None,
                session: None,
                created_at: 1_797_428_000_000,
                attached: false,
                doing,
                timeout_mins,
            })
            .to_vec(),
        },
        ToHub::Unsupported {
            kind: "worktree_ask".into(),
            echo: json!({"id": "worktree-7", "path": "/home/demo/code/acme/storefront"})
                .as_object()
                .cloned()
                .unwrap(),
        },
        ToHub::Call {
            id: 41,
            call: Call::ProjectRequest {
                who: Who {
                    session: Some("s-storefront".into()),
                    pid: None,
                    cwd: None,
                },
                project: "storefront".into(),
                why: Some("the notes on its checkout belong under it".into()),
            },
        },
        ToHub::Settled {
            launch: "l-3".into(),
            behind: vec!["acme/storefront".into()],
        },
        ToHub::PathAnswer {
            id: "path-3".into(),
            listed: Some(Listed {
                real: "/home/demo/code/acme/storefront".into(),
                entries: vec![PathEntry {
                    name: "src".into(),
                    dir: true,
                }],
                more: false,
            }),
            error: None,
        },
        ToHub::DirectoryAnswer {
            id: "directory-1".into(),
            facts: Some(DirectoryFacts {
                unfit: 1,
                real: Some("/srv/code/acme".into()),
                exists: true,
                other: false,
                git: true,
                repo: Some(RepoFacts {
                    remotes: vec!["github.com/acme/meta".into()],
                    first: None,
                    empty: false,
                }),
                directories: vec![Below {
                    name: "storefront".into(),
                    git: true,
                }],
                more: false,
            }),
            done: None,
            error: None,
        },
        started_by_another(),
        ToHub::HarnessNeed { id: 1, version: 1 },
        ToHub::HarnessOn {
            entries: vec![On {
                id: 1,
                version: Some(1),
                state: OnState::Changed,
                why: Some("`errors.md` was changed here".into()),
            }],
        },
        ToHub::HarnessChanged(body("Changed on the machine.\n")),
        ToHub::Call {
            id: 42,
            call: Call::HarnessPropose {
                who: Who {
                    session: Some("s-storefront".into()),
                    pid: None,
                    cwd: None,
                },
                proposal: Box::new(Proposal {
                    kind: Kind::Instruction,
                    name: "errors".into(),
                    everywhere: false,
                    why: "the limit was raised".into(),
                    edits: vec![Edit {
                        path: None,
                        old: "Published.".into(),
                        new: "Published twice.".into(),
                    }],
                    files: Vec::new(),
                    remove: Vec::new(),
                }),
            },
        },
        ToHub::HarnessFound(FoundPart {
            walk: 3,
            part: 0,
            last: true,
            items: found(),
        }),
        ToHub::Models {
            models: vec![
                HostModel {
                    value: "opus".into(),
                    resolved: Some("claude-opus-5-6".into()),
                    label: "Opus 5.6".into(),
                    description: "For complex work and everyday tasks".into(),
                    efforts: vec!["low".into(), "high".into()],
                },
                HostModel {
                    value: "claude-haiku-4-5-20251001".into(),
                    resolved: None,
                    label: "Haiku 4.5".into(),
                    description: String::new(),
                    efforts: Vec::new(),
                },
            ],
        },
    ]
}

/// The one file of version 1 of the instruction `errors`, reading `text`.
fn body(text: &str) -> Body {
    Body {
        id: 1,
        version: 1,
        files: vec![FoundFile {
            path: "errors.md".into(),
            content: text.into(),
            encoding: Encoding::Text,
            executable: false,
        }],
    }
}

/// What a machine found of the files Claude Code reads: one of each kind,
/// in each kind of place, and one that was not read.
fn found() -> Vec<Found> {
    let file = |path: &str, content: &str, encoding, executable| FoundFile {
        path: path.into(),
        content: content.into(),
        encoding,
        executable,
    };
    let item = |place: Place, kind, path: &str, files: Vec<FoundFile>| Found {
        place,
        kind,
        path: path.into(),
        link: None,
        problem: None,
        count: 0,
        bytes: 0,
        files,
    };
    let text = |path: &str, content: &str| file(path, content, Encoding::Text, false);
    let skill = "---\nname: deploy\ndescription: Ship the storefront.\n---\n\n# Deploy\n";
    vec![
        Found {
            link: Some("/nix/store/0c5b-claude-home/CLAUDE.md".into()),
            ..item(
                Place::everywhere(),
                FoundKind::File,
                "CLAUDE.md",
                vec![text("CLAUDE.md", "# Everywhere\n")],
            )
        },
        item(
            Place::workspace("acme"),
            FoundKind::Rule,
            ".claude/rules/api/errors.md",
            vec![text("errors.md", "Say why a request failed.\n")],
        ),
        item(
            Place::project("acme", "storefront"),
            FoundKind::Skill,
            ".claude/skills/deploy",
            vec![
                text("SKILL.md", skill),
                file(
                    "scripts/deploy.sh",
                    "IyEvYmluL3NoCg==",
                    Encoding::Base64,
                    true,
                ),
            ],
        ),
        Found {
            problem: Some("70 files: a version has at most 64".into()),
            count: 70,
            bytes: 91_200,
            ..item(
                Place::everywhere(),
                FoundKind::Skill,
                "skills/archive",
                Vec::new(),
            )
        },
    ]
}

/// The same for what a hub sends.
fn fresh_to_collector() -> Vec<ToCollector> {
    vec![
        ToCollector::Result {
            id: 40,
            result: Err(not_supported("the hub", VERSION, VERSION + 1)),
        },
        ToCollector::Result {
            id: 41,
            result: Ok(Reply::Said(
                "storefront is a project in ccdash now: the owner added it.".into(),
            )),
        },
        // a hit that lacks some of the words (41)
        ToCollector::Result {
            id: 42,
            result: Ok(Reply::Hits(vec![hit()])),
        },
        // one file of a worktree (43)
        ToCollector::WorktreeAsk {
            id: "w-3".into(),
            path: "/home/demo/code/acme/storefront/.claude/worktrees/cart-badge".into(),
            what: WorktreeAsk::File {
                file: "src/lib/CartIcon.svelte".into(),
            },
        },
        ToCollector::WorktreeAsk {
            id: "w-4".into(),
            path: "/home/demo/code/acme/storefront/.claude/worktrees/cart-badge".into(),
            what: WorktreeAsk::ShowFile {
                file: "src/lib/CartIcon.svelte".into(),
            },
        },
        // a shell's idle timeout, and its end (44)
        ToCollector::Terminal {
            ask: "a-3".into(),
            id: "a1b2c3d4e5f6".into(),
            what: TerminalAsk::Timeout { mins: Some(90) },
        },
        ToCollector::Terminal {
            ask: "a-4".into(),
            id: "a1b2c3d4e5f6".into(),
            what: TerminalAsk::Expire { idle_ms: 5_400_000 },
        },
        // a browser that joins whoever is on a shell (45)
        ToCollector::Terminal {
            ask: "a-5".into(),
            id: "a1b2c3d4e5f6".into(),
            what: TerminalAsk::Attach {
                cols: 120,
                rows: 40,
                take: false,
                seat: Seat {
                    key: "0f1e2d3c4b5a".into(),
                    name: "phone".into(),
                },
            },
        },
        ToCollector::PathAsk {
            id: "path-3".into(),
            dir: "/home/demo/code/acme/storefront".into(),
            name: "s".into(),
        },
        ToCollector::Launch {
            launch: "l-3".into(),
            cwd: "/home/demo/code/acme".into(),
            prompt: String::new(),
            model: Some("haiku".into()),
            permission_mode: None,
            effort: None,
            resume: Some("2a5eb028-386b-4530-b2f1-48a9ae208f0c".into()),
            private: false,
            name: Some("Retry the checkout".into()),
            was: Was {
                model: Some("claude-opus-5-6".into()),
                effort: Some("high".into()),
            },
        },
        ToCollector::Settle {
            launch: "l-3".into(),
        },
        ToCollector::Left {
            session: "2a5eb028-386b-4530-b2f1-48a9ae208f0c".into(),
        },
        session_on_its_way(),
        session_with_subagents(),
        ToCollector::DirectoryAsk {
            id: "directory-1".into(),
            dir: "/home/demo/code/acme".into(),
            op: DirectoryOp::Look,
        },
        ToCollector::HarnessWanted {
            entries: vec![Wanted {
                id: 1,
                kind: Kind::Instruction,
                scope: Scope::workspace("acme"),
                name: "errors".into(),
                version: 1,
                files: vec![WantedFile {
                    path: "errors.md".into(),
                    digest: digest(b"Published.\n"),
                    executable: false,
                }],
                refused: vec![digest(b"turned down")],
            }],
            gone: vec![Gone {
                kind: Kind::Skill,
                scope: Scope::Everywhere,
                name: "old".into(),
            }],
        },
        ToCollector::HarnessFiles(body("Published.\n")),
        ToCollector::KeepPictures {
            on: true,
            places: vec![
                ("acme".into(), None, false),
                ("acme".into(), Some("storefront".into()), true),
            ],
        },
        session_asked_to_make(),
    ]
}

/// A note found by one of three words.
fn hit() -> Hit {
    let hit = json!({
        "workspace": "acme", "slug": "storefront--retries", "kind": "memory", "project": "storefront",
        "title": "Retries of the checkout", "status": "active", "version": 2, "updated_at": 1_797_428_016_260_i64,
        "recalls": 3, "priority": "normal", "excerpt": "Three, then it says so.",
        "snippet": "Three [retries], then it says so.", "missing": ["timeout", "queue"],
    });
    serde_json::from_value(hit).unwrap()
}

/// A session being moved to another machine, with what is new on one (37).
fn session_on_its_way() -> ToCollector {
    let mut msg = a_recorded_session();
    let session = &mut msg["update"]["session"];
    session["moving"] = json!({ "to": "rig-2", "step": "syncing", "since": 1_797_428_016_260_i64 });
    session["started_in"] = json!("/home/demo/code/acme");
    session["model_id"] = json!("claude-opus-5-6");
    serde_json::from_value(msg).unwrap()
}

/// The first hook of a session that another one's command started (40).
fn started_by_another() -> ToHub {
    serde_json::from_value(json!({
        "type": "envelope",
        "envelope": {
            "v": 1,
            "source": "hook",
            "ts": 1_797_428_016_260_i64,
            "pid": 3_283_901,
            "started_by": "9136f50c-95ce-4cab-a11e-d74b0204e781",
            "payload": {
                "session_id": "5b1f0c9e-4a27-4c55-9a53-0d3c1f6e7a21",
                "cwd": "/home/demo/code/acme/storefront",
                "hook_event_name": "SessionStart",
                "source": "startup",
            },
        },
    }))
    .unwrap()
}

/// A session with a subagent that is done and one under it at work (40).
fn session_with_subagents() -> ToCollector {
    let mut msg = a_recorded_session();
    msg["update"]["session"]["subagents"] = json!([
        {
            "id": "a1f3",
            "agent_type": "Explore",
            "description": "Find the callers",
            "started_at": 1_797_428_016_260_i64,
            "tools": 4,
            "tool": null,
            "parent": null,
            "ended_at": 1_797_428_046_260_i64,
            "said": "Three call it, all in the checkout.",
        },
        {
            "id": "a2c7",
            "agent_type": "general-purpose",
            "description": "Try the retry",
            "started_at": 1_797_428_026_260_i64,
            "tools": 1,
            "tool": null,
            "parent": "a1f3",
            "ended_at": null,
            "said": null,
        },
    ]);
    serde_json::from_value(msg).unwrap()
}

/// A session's update as the recording of 33 has it.
fn a_recorded_session() -> Value {
    let session = r#"{"type":"update","update":{"type":"session""#;
    let line = lines(33, "to_collector")
        .into_iter()
        .find(|line| line.starts_with(session))
        .expect("a session in the recording of 33");
    serde_json::from_str(&line).unwrap()
}

/// A session with the hub's prompt to make a project on it (34). Made of
/// a session recorded at 33: a `Session` has no short literal.
fn session_asked_to_make() -> ToCollector {
    let mut msg = a_recorded_session();
    msg["update"]["session"]["asks"] = json!([{
        "id": "hub-5d0c2a9e41b7f603",
        "agent_id": null,
        "at": 1_797_428_016_260_i64,
        "kind": "project",
        "workspace": "acme",
        "name": "playground",
        "request": "create",
        "why": "a place to try the new parser",
        "removed_at": null,
        "notes": 0,
    }]);
    serde_json::from_value(msg).unwrap()
}

/// The current number's file for `direction`, as this build writes it: the
/// newest recording read and written again, then what is new.
fn current<T: Numbered>(direction: &str, fresh: Vec<T>) -> String {
    let newest = recorded(direction)
        .into_iter()
        .rfind(|n| *n <= VERSION)
        .unwrap_or_else(|| panic!("{DIR} holds no recording for {direction}"));
    let again = lines(newest, direction).into_iter().map(|line| {
        let Frame::Known(mut msg) = decode::<T>(&line) else {
            panic!("p{newest}.{direction}.jsonl is no longer read: {line}")
        };
        msg.number(VERSION);
        msg
    });
    let (mut seen, mut text) = (BTreeSet::new(), String::new());
    for msg in again.chain(fresh) {
        let line = serde_json::to_string(&msg).unwrap();
        if seen.insert(line.clone()) {
            text.push_str(&line);
            text.push('\n');
        }
    }
    text
}

fn current_is_recorded<T: Numbered>(direction: &str, fresh: Vec<T>) {
    let generated = current(direction, fresh);
    let path = dir().join(format!("p{VERSION}.{direction}.jsonl"));
    if std::env::var_os("CCDASH_UPDATE_FIXTURES").is_some() {
        std::fs::write(&path, &generated).unwrap();
    }
    let committed = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        committed == generated,
        "{DIR}/p{VERSION}.{direction}.jsonl is not what this build sends as protocol \
        {VERSION}: a message changed, or the number was raised. Raise `protocol::VERSION` \
        for a change (and a minimum when an older peer could not live with it), add what \
        is new to `fresh_{direction}` and run `CCDASH_UPDATE_FIXTURES=1 cargo test protocol`"
    );
}

#[test]
fn the_current_number_is_recorded_as_this_build_writes_it() {
    current_is_recorded(TO_HUB, fresh_to_hub());
    current_is_recorded(TO_COLLECTOR, fresh_to_collector());
}

/// The message types `T` has, by their names on the wire.
fn kinds<T: DeserializeOwned>() -> BTreeSet<String> {
    // NOTE: serde lists every type it knows when it meets one it does not
    let said = serde_json::from_value::<T>(json!({"type": "no such type"}))
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    let (_, known) = said
        .split_once("expected one of")
        .unwrap_or_else(|| panic!("serde no longer lists the message types it knows: {said}"));
    known
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// Requires the current number's file for `direction` to hold every
/// message type of `T`; gives how many there are.
fn all_recorded<T: DeserializeOwned>(direction: &str) -> usize {
    let held: BTreeSet<String> = lines(VERSION, direction)
        .iter()
        .filter_map(|line| {
            serde_json::from_str::<Value>(line).ok()?["type"]
                .as_str()
                .map(str::to_owned)
        })
        .collect();
    let known = kinds::<T>();
    let missing: Vec<&String> = known.difference(&held).collect();
    assert!(
        missing.is_empty(),
        "{DIR}/p{VERSION}.{direction}.jsonl holds no {missing:?}: a message type of this build \
        that is not recorded. A new message type raises `protocol::VERSION`: add one of it to \
        `fresh_{direction}` and run `CCDASH_UPDATE_FIXTURES=1 cargo test protocol`"
    );
    known.len()
}

#[test]
fn the_current_number_s_recording_holds_every_message_type() {
    assert!(all_recorded::<ToHub>(TO_HUB) > 30);
    assert!(all_recorded::<ToCollector>(TO_COLLECTOR) > 30);
}

#[test]
fn what_a_collector_is_asked_is_answered_for_it_or_waits_for_nothing() {
    let file = format!("{DIR}/p{VERSION}.{TO_COLLECTOR}.jsonl");
    let mut held = BTreeSet::new();
    for (i, line) in lines(VERSION, TO_COLLECTOR).iter().enumerate() {
        let value: Value = serde_json::from_str(line).unwrap();
        let kind = value["type"].as_str().unwrap();
        // NOTE: what a collector that does not know the type sends back of it
        let echo = echo_in(line);
        let answered = unsupported_answer("rig".into(), kind, &echo, "why".into()).is_some();
        let unawaited = UNAWAITED.contains(&kind);
        assert!(
            answered || unawaited,
            "{file}:{}: nothing says what becomes of a `{kind}` that a collector of an older \
            protocol does not understand. Decide it in crates/hub/src/hub/core/cmd.rs. If something on the \
            hub waits for the collector's answer (an HTTP request with a deadline, a pending \
            state the panel shows), give `{kind}` a line in `unsupported_answer` that fails \
            the wait: without it the wait runs to its deadline on a fleet of mixed versions. \
            The line can read what the collector echoes of this message, {:?}; a line that \
            reads another value answers nothing. If nothing waits, add \"{kind}\" to \
            `UNAWAITED`.",
            i + 1,
            echo.keys().collect::<Vec<_>>()
        );
        assert!(
            !(answered && unawaited),
            "`{kind}` has a line in `unsupported_answer` and is in `UNAWAITED` \
            (crates/hub/src/hub/core/cmd.rs): it is a request or it is not, take it out of one"
        );
        held.insert(kind.to_owned());
    }
    for kind in UNAWAITED {
        assert!(
            held.contains(*kind),
            "`UNAWAITED` (crates/hub/src/hub/core/cmd.rs) names `{kind}`, which {file} does not hold: a \
            message type that is gone leaves the list too"
        );
    }
}

fn all_read<T: Wire>(direction: &str) -> usize {
    let mut read = 0;
    for n in recorded(direction) {
        for (i, line) in lines(n, direction).iter().enumerate() {
            if let Frame::Unknown(Unknown { kind, why, .. }) = decode::<T>(line) {
                panic!(
                    "{DIR}/p{n}.{direction}.jsonl:{}: a `{kind}` of protocol {n} is no longer \
                    read ({why}): the change is a breaking one, which raises a minimum",
                    i + 1
                );
            }
            read += 1;
        }
    }
    read
}

#[test]
fn every_recorded_message_of_every_number_is_read() {
    // NOTE: the number before the tolerance (28) is among them
    assert!(recorded(TO_HUB).contains(&28) && recorded(TO_COLLECTOR).contains(&28));
    assert!(all_read::<ToHub>(TO_HUB) > 100);
    assert!(all_read::<ToCollector>(TO_COLLECTOR) > 100);
}

/// Keys whose value is kept as it comes (`serde_json::Value`): nothing in
/// it is a field.
const OPAQUE: &[&str] = &["payload", "decision", "extra", "echo"];
/// Keys whose object is keyed by data, where a new key is a new entry, and
/// `result`, which is Rust's own `Result` and takes one key.
const KEYED: &[&str] = &[
    "dirs", "bundles", "units", "removed", "excluded", "answers", "result",
];

/// Puts a field no build knows into every object of a message that is a
/// struct of the protocol; gives how many it added.
fn grow(value: &mut Value, under: Option<&str>, kind: &str) -> usize {
    if under.is_some_and(|key| OPAQUE.contains(&key))
        || (kind == "telemetry" && under == Some("data"))
    {
        return 0;
    }
    match value {
        Value::Object(map) => {
            let mut grown: usize = map
                .iter_mut()
                .map(|(key, inner)| grow(inner, Some(key), kind))
                .sum();
            if !under.is_some_and(|key| KEYED.contains(&key)) {
                map.insert("field_of_the_future".into(), json!({"n": 1}));
                grown += 1;
            }
            grown
        }
        Value::Array(items) => items.iter_mut().map(|item| grow(item, None, kind)).sum(),
        _ => 0,
    }
}

fn fields_ignored<T: Wire + Serialize>(direction: &str) -> usize {
    let mut grown = 0;
    for n in recorded(direction) {
        for (i, line) in lines(n, direction).iter().enumerate() {
            let mut value: Value = serde_json::from_str(line).unwrap();
            let kind = value["type"].as_str().unwrap().to_owned();
            grown += grow(&mut value, None, &kind);
            let at = format!("{DIR}/p{n}.{direction}.jsonl:{}", i + 1);
            let (Frame::Known(plain), Frame::Known(more)) =
                (decode::<T>(line), decode::<T>(&value.to_string()))
            else {
                panic!("{at}: a `{kind}` with a field of the future is not read: {value}")
            };
            assert_eq!(
                serde_json::to_string(&plain).unwrap(),
                serde_json::to_string(&more).unwrap(),
                "{at}: a field of the future changed what was read"
            );
        }
    }
    grown
}

#[test]
fn every_message_ignores_a_field_it_does_not_know() {
    assert!(fields_ignored::<ToHub>(TO_HUB) > 100);
    assert!(fields_ignored::<ToCollector>(TO_COLLECTOR) > 100);
}

#[test]
fn what_is_not_understood_is_named_not_fatal() {
    // a type of the future: its name and the short values that tell it apart
    let long = "x".repeat(ECHO_MAX + 1);
    let text = json!({
        "type": "from_the_future", "id": "w-9", "n": 3, "on": true,
        "deep": {"a": 1}, "list": [1], "long": long, "nothing": null,
    })
    .to_string();
    let Frame::Unknown(unknown) = decode::<ToCollector>(&text) else {
        panic!("read")
    };
    assert_eq!(unknown.kind, "from_the_future");
    assert_eq!(
        Value::Object(unknown.echo),
        json!({"id": "w-9", "n": 3, "on": true})
    );
    assert!(unknown.why.contains("from_the_future"), "{}", unknown.why);
    // NOTE: the enums are closed: a value of the future costs the whole message, which
    // is then named by its own type
    let ask = r#"{"type":"worktree_ask","id":"w-1","path":"/p","what":"from_the_future"}"#;
    let Frame::Unknown(unknown) = decode::<ToCollector>(ask) else {
        panic!("read")
    };
    assert_eq!(unknown.kind, "worktree_ask");
    assert_eq!(unknown.echo["id"], "w-1");
    let call = r#"{"type":"call","id":7,"call":{"call":"from_the_future","who":{}}}"#;
    let Frame::Unknown(unknown) = decode::<ToHub>(call) else {
        panic!("read")
    };
    assert_eq!(
        (unknown.kind.as_str(), &unknown.echo["id"]),
        ("call", &json!(7))
    );
    // no message at all
    for text in [
        "",
        "the hub speaks protocol 9",
        "[1]",
        "{}",
        r#"{"type":7}"#,
    ] {
        let Frame::Unknown(unknown) = decode::<ToHub>(text) else {
            panic!("read {text}")
        };
        assert_eq!(unknown.kind, "?", "{text}");
    }
    // NOTE: the complaint names no position: one line in the log for a kind, not one a frame
    let again =
        r#"{"type":"worktree_ask","path":"/elsewhere","id":"w-2","what":"from_the_future"}"#;
    let (Frame::Unknown(a), Frame::Unknown(b)) =
        (decode::<ToCollector>(ask), decode::<ToCollector>(again))
    else {
        panic!("read")
    };
    assert_eq!(a.why, b.why);
    assert!(first_time("recorded: a kind") && !first_time("recorded: a kind"));
}

#[test]
fn each_side_takes_a_range_of_numbers() {
    // the hub: from its minimum on, a collector ahead of it included
    assert_eq!(collector_refused(30, 28, 28), None);
    assert_eq!(collector_refused(30, 28, 30), None);
    assert_eq!(collector_refused(30, 28, 31), None);
    let refused = collector_refused(30, 28, 27).unwrap();
    // NOTE: the Windows tray reads its release's number after this phrase
    assert!(
        refused.starts_with("the hub speaks protocol 30 "),
        "{refused}"
    );
    assert!(refused.contains("from protocol 28 on, not 27"), "{refused}");
    // the collector: a hub from its minimum on
    assert_eq!(hub_refused(28, 28), None);
    assert_eq!(hub_refused(28, 40), None);
    let refused = hub_refused(28, 27).unwrap();
    assert!(
        refused.starts_with("the hub speaks protocol 27, "),
        "{refused}"
    );
    // NOTE: a minimum above the number would refuse the build's own kind
    const { assert!(MIN_COLLECTOR <= VERSION && MIN_HUB <= VERSION) };
    assert_eq!(collector_refused(VERSION, MIN_COLLECTOR, VERSION), None);
    assert_eq!(hub_refused(MIN_HUB, VERSION), None);
    let said = not_supported("the hub", 29, 30);
    assert!(said.starts_with("not supported by this version of the hub (protocol 29, "));
    assert!(said.ends_with(": update ccdash there"), "{said}");
    assert!(!not_supported("the collector on rig", 30, 29).contains("update ccdash there"));
}
