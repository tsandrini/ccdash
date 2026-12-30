use std::fs;

use super::*;
use crate::{
    actors::Actor,
    config::HubConfig,
    conversation, events,
    hub::projects,
    sync::files::{Written, wrote},
};

const A: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const B: &str = "bbbbbbbb-0000-4000-8000-000000000002";
const MINUTE: i64 = 60_000;

struct Fixture {
    dir: PathBuf,
    tree: PathBuf,
    store: Store,
    catalog: Catalog,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn start() -> i64 {
    parse_rfc3339("2026-07-01T10:00:00Z").unwrap()
}

fn at(minute: i64) -> String {
    format!(
        "2026-07-01T{:02}:{:02}:00.000Z",
        10 + minute / 60,
        minute % 60
    )
}

/// A prompt at `minute` and Claude's answer to it, written by `by`.
fn turn(by: &str, minute: i64, prompt: &str) -> Vec<Value> {
    let line = |kind: &str, message: Value| {
        json!({
            "type": kind, "uuid": format!("{kind}-{by}-{minute}"), "timestamp": at(minute),
            "session_id": by, "cwd": "/work/repo", "message": message,
        })
    };
    let answer = json!({
        "id": format!("m-{by}-{minute}"), "model": "claude-opus-5-5", "stop_reason": "end_turn",
        "content": [{ "type": "text", "text": format!("Re: {prompt}") }],
        "usage": { "input_tokens": 3, "output_tokens": 4 },
    });
    vec![
        line("user", json!({ "content": prompt })),
        line("assistant", answer),
    ]
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ccdash-replay-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let tree = dir.join("claude");
        fs::create_dir_all(tree.join("projects/-work-repo")).unwrap();
        let db = dir.join("ccdash.db");
        let store = Store::open(&db, HubConfig::default().store.keep()).unwrap();
        let catalog = Catalog::open(&dir.join("catalog.db"), &db).unwrap();
        Self {
            dir,
            tree,
            store,
            catalog,
        }
    }

    /// A transcript as the state sync has it, read into the catalog.
    fn transcript(&self, id: &str, lines: &[Value]) -> PathBuf {
        self.transcript_in("-work-repo", id, lines)
    }

    fn transcript_in(&self, dir: &str, id: &str, lines: &[Value]) -> PathBuf {
        let path = format!("projects/{dir}/{id}.jsonl");
        fs::create_dir_all(self.tree.join("projects").join(dir)).unwrap();
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        fs::write(self.tree.join(&path), &text).unwrap();
        let (at, size) = (path.clone(), text.len() as u64);
        self.store
            .exec_waiting(move |conn| {
                let written = Written {
                    path: &at,
                    size,
                    appended: false,
                    host: "desk",
                    mtime: None,
                };
                wrote(conn, written, 1).unwrap();
            })
            .unwrap();
        self.catalog.pass_now(&self.tree);
        self.tree.join(path)
    }

    fn event(&self, id: &str, ts: i64, kind: &'static str, data: Value) {
        let id = id.to_owned();
        self.store
            .exec_waiting(move |conn| events::put_json(conn, "desk", &id, ts, kind, data))
            .unwrap();
    }

    fn row(&self, id: &str, started_at: i64) {
        let id = id.to_owned();
        self.store
            .exec_waiting(move |conn| {
                sessions::put(conn, &id, "desk", "/work/repo", started_at, "")
            })
            .unwrap();
    }

    fn replay(&self) -> Replay {
        let workspaces = Workspaces::new(&["/work".into()], "/home/u");
        Replay::new(self.store.clone(), workspaces, 8192)
    }

    fn pass(&self) -> Brought {
        let mut replay = self.replay().at_once();
        replay.pass(&self.catalog, &self.tree).unwrap()
    }

    /// What is asked in a session's chat, and the kinds of its events.
    fn prompts(&self, id: &str) -> Vec<String> {
        let conn = self.store.reader().unwrap();
        let chat = conversation::conversation(&conn, id, None, 50).unwrap();
        chat.exchanges
            .into_iter()
            .filter_map(|e| e.prompt)
            .collect()
    }

    fn events(&self, id: &str) -> Vec<(i64, String)> {
        let conn = self.store.reader().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT e.at, e.kind FROM events e JOIN sessions s ON s.id = e.session_id
                    WHERE s.uuid = ?1 ORDER BY e.at, e.id",
            )
            .unwrap();
        let rows = stmt.query_map([id], |r| {
            Ok(((r.get::<_, i64>(0)? - start()) / MINUTE, r.get(1)?))
        });
        rows.unwrap().map(Result::unwrap).collect()
    }

    fn session(&self, id: &str) -> (i64, Option<i64>, Option<String>, Option<String>) {
        let conn = self.store.reader().unwrap();
        conn.query_row(
            "SELECT started_at, ended_at, continues, model FROM sessions_named WHERE uuid = ?1",
            [id],
            |r| {
                Ok((
                    (r.get::<_, i64>(0)? - start()) / MINUTE,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                ))
            },
        )
        .unwrap()
    }
}

#[test]
fn a_session_nobody_saw_comes_in_whole_and_once() {
    let f = Fixture::new("whole");
    let lines = [turn(A, 0, "First"), turn(A, 5, "Second")].concat();
    let path = f.transcript(A, &lines);
    let agents = path.with_extension("").join("subagents");
    fs::create_dir_all(&agents).unwrap();
    let agent: String = turn("x", 1, "Look")
        .iter()
        .map(|l| format!("{l}\n"))
        .collect();
    fs::write(agents.join("agent-a1.jsonl"), agent).unwrap();
    fs::write(
        agents.join("agent-a1.meta.json"),
        r#"{"agentType": "Explore"}"#,
    )
    .unwrap();

    let brought = f.pass();
    assert_eq!(brought.sessions, 1);
    assert_eq!(f.prompts(A), ["First", "Second"]);
    let kinds: Vec<String> = f.events(A).into_iter().map(|(_, kind)| kind).collect();
    assert_eq!(
        kinds,
        [
            "start",
            "activity",
            "prompt",
            "message",
            "activity",
            "reply",
            "agent_start",
            "subagent",
            "activity",
            "prompt",
            "message",
            "activity",
            "reply",
            "activity",
            "end",
        ]
    );
    let (started, ended, continues, model) = f.session(A);
    assert_eq!(
        (started, continues, model.as_deref()),
        (0, None, Some("Opus 5.5"))
    );
    assert_eq!(ended, Some(start() + 5 * MINUTE));
    let conn = f.store.reader().unwrap();
    let tokens: i64 = conn
        .query_row(
            "SELECT sum(r.output_tokens) FROM api_requests r JOIN sessions s ON s.id = r.session_id
                WHERE s.uuid = ?1",
            [A],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tokens, 12, "the subagent's too");
    let run = conversation::agent_run(&conn, A, "a1").unwrap().unwrap();
    assert_eq!(run.agent_type, "Explore");

    assert_eq!(f.pass(), Brought::default());
}

#[test]
fn a_session_seen_from_the_middle_gets_its_beginning() {
    let f = Fixture::new("middle");
    f.transcript(
        A,
        &[
            turn(A, 0, "Before"),
            turn(A, 5, "Also before"),
            turn(A, 90, "Seen"),
        ]
        .concat(),
    );
    f.row(A, start() + 80 * MINUTE);
    let seen = start() + 90 * MINUTE;
    f.event(
        A,
        seen - 10 * MINUTE,
        "activity",
        json!({ "from": "gone", "state": "idle" }),
    );
    // the hook ran a moment after the line was written
    f.event(A, seen + 40, "prompt", json!({ "text": "Seen" }));
    f.event(A, seen + MINUTE, "reply", json!({ "text": "Re: Seen" }));

    assert_eq!(f.pass().sessions, 1);
    assert_eq!(f.prompts(A), ["Before", "Also before", "Seen"]);
    let events = f.events(A);
    assert!(events.iter().all(|(_, kind)| kind != "end"), "{events:?}");
    let states: Vec<i64> = events
        .iter()
        .filter(|(_, kind)| kind == "activity")
        .map(|(minute, _)| *minute)
        .collect();
    // working, answered, twice; gone until the hub saw it
    assert_eq!(states, [0, 0, 5, 5, 5, 80]);
    assert_eq!(f.session(A).0, 0);
    assert_eq!(f.pass(), Brought::default());
}

#[test]
fn a_session_the_hub_saw_whole_is_only_looked_at() {
    let f = Fixture::new("seen");
    f.transcript(A, &turn(A, 0, "Seen"));
    f.row(A, start());
    f.event(A, start() + 300, "prompt", json!({ "text": "Seen" }));
    assert_eq!(f.pass(), Brought::default());
    assert_eq!(f.events(A).len(), 1);
    let conn = f.store.reader().unwrap();
    let marks: i64 = conn
        .query_row("SELECT count(*) FROM replayed", [], |r| r.get(0))
        .unwrap();
    assert_eq!(marks, 1, "and not again");
}

#[test]
fn a_copy_goes_on_from_the_session_whose_lines_it_starts_with() {
    let f = Fixture::new("copy");
    let shared = [turn(A, 0, "Shared"), turn(A, 2, "Shared too")].concat();
    // both went on: the lines say who wrote them
    let copy = [shared.clone(), turn(B, 9, "In the copy")].concat();
    f.transcript(B, &copy);
    f.transcript(A, &[shared, turn(A, 20, "In the first")].concat());

    assert_eq!(f.pass().sessions, 2);
    assert_eq!(f.session(A).2, None);
    let (started, _, continues, _) = f.session(B);
    assert_eq!((started, continues.as_deref()), (9, Some(A)));
    assert_eq!(f.prompts(A), ["Shared", "Shared too", "In the first"]);
    assert_eq!(f.prompts(B), ["Shared", "Shared too", "In the copy"]);
    let conn = f.store.reader().unwrap();
    let prompts: i64 = conn
        .query_row(
            "SELECT count(*) FROM events WHERE kind = 'prompt'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(prompts, 4, "each counts once");
}

#[test]
fn which_of_two_was_first_is_the_same_from_both_sides() {
    let lines = |id: &str, own: Option<i64>, by: Option<&str>| Lines {
        id: id.into(),
        continued_in: None,
        cost: None,
        lines: [("shared".to_owned(), (1, by.map(str::to_owned)))]
            .into_iter()
            .chain(own.map(|at| (format!("own-{id}"), (at, None))))
            .collect(),
    };
    let first = |a: &Lines, b: &Lines| {
        assert_ne!(a.precedes(b), b.precedes(a));
        a.precedes(b)
    };
    // who wrote the shared line
    assert!(first(
        &lines("a", Some(9), Some("a")),
        &lines("b", Some(5), Some("a"))
    ));
    // nobody here did: the one that never went on, then the one that did first
    assert!(first(
        &lines("a", None, Some("x")),
        &lines("b", Some(5), Some("x"))
    ));
    assert!(first(
        &lines("b", Some(4), None),
        &lines("a", Some(5), None)
    ));
    assert!(first(&lines("a", None, None), &lines("b", None, None)));
    // what Claude Code itself noted goes over all of it
    let mut noted = lines("b", Some(9), Some("a"));
    noted.continued_in = Some("a".into());
    assert!(first(&noted, &lines("a", Some(5), Some("a"))));
}

#[test]
fn a_turn_broken_off_does_not_last_until_the_next_prompt() {
    let f = Fixture::new("broken");
    let mut first = turn(A, 0, "Cut off");
    first[1]["message"]["stop_reason"] = "tool_use".into();
    f.transcript(A, &[first, turn(A, 300, "Much later")].concat());
    f.pass();
    let events = f.events(A);
    let near: Vec<_> = events
        .iter()
        .filter(|(_, kind)| matches!(kind.as_str(), "start" | "end" | "prompt"))
        .map(|(minute, kind)| (*minute, kind.as_str()))
        .collect();
    assert_eq!(
        near,
        [
            (0, "start"),
            (0, "prompt"),
            (0, "end"),
            (300, "start"),
            (300, "prompt"),
            (300, "end")
        ]
    );
    let conn = f.store.reader().unwrap();
    let stats = conversation::stats(&conn, A, start(), start() + 300 * MINUTE, false).unwrap();
    assert!(stats.working_ms < MINUTE, "{}", stats.working_ms);
}

#[test]
fn a_transcript_waits_until_it_is_quiet_and_its_hooks_had_their_time() {
    let f = Fixture::new("quiet");
    f.transcript(A, &turn(A, 0, "Go"));
    assert_eq!(
        f.replay().pass(&f.catalog, &f.tree).unwrap(),
        Brought::default()
    );
    let mut quiet = f.replay().at_once();
    quiet.quiet_ms = i64::MAX / 2;
    assert_eq!(quiet.pass(&f.catalog, &f.tree).unwrap(), Brought::default());

    // hooks that came while it was read: it is looked at again
    let due = f.replay().at_once();
    let conn = f.catalog.reader().unwrap();
    let one = due.due(&conn, now_ms()).unwrap().remove(0);
    let before = stored(&conn, "store.", A).unwrap();
    f.row(A, start());
    f.event(A, start(), "prompt", json!({ "text": "Go" }));
    assert_eq!(due.write(&one, before, Vec::new(), None).unwrap(), 0);
    assert_eq!(due.due(&conn, now_ms()).unwrap().len(), 1);
}

/// The sum of what a session's samples say it cost, as Analytics adds it up.
fn spent(f: &Fixture, id: &str) -> Vec<f64> {
    let conn = f.store.reader().unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT m.cost_usd FROM samples m JOIN sessions s ON s.id = m.session_id
                WHERE s.uuid = ?1 AND m.cost_usd IS NOT NULL ORDER BY m.at",
        )
        .unwrap();
    let rows = stmt.query_map([id], |r| r.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

fn cost(usd: f64) -> Value {
    json!({ "type": "cost-state", "totalCostUSD": usd })
}

#[test]
fn what_a_session_cost_counts_once() {
    let f = Fixture::new("cost");
    // over in a minute: its cost is there all the same
    f.transcript(A, &[turn(A, 0, "Go"), vec![cost(4.0)]].concat());
    let copy = [turn(A, 0, "Go"), turn(B, 9, "On"), vec![cost(10.0)]].concat();
    f.transcript(B, &copy);
    f.pass();
    assert_eq!(spent(&f, A), [4.0]);
    assert_eq!(spent(&f, B), [6.0], "without what the first had spent");

    // seen from the middle on: the hub's own totals have the beginning too
    let f = Fixture::new("cost-middle");
    f.transcript(
        A,
        &[turn(A, 0, "Before"), turn(A, 90, "Seen"), vec![cost(10.0)]].concat(),
    );
    f.row(A, start() + 90 * MINUTE);
    f.event(
        A,
        start() + 90 * MINUTE,
        "prompt",
        json!({ "text": "Seen" }),
    );
    assert_eq!(f.pass().sessions, 1);
    assert_eq!(spent(&f, A), [0.0; 0]);
}

#[test]
fn a_copy_is_known_by_its_lines_whatever_stands_before_them() {
    let f = Fixture::new("copy-late");
    f.transcript(A, &[turn(A, 0, "Dropped"), turn(A, 5, "Shared")].concat());
    // only the end of the first came along, after a line of the copy's own
    let own = json!({
        "type": "system", "uuid": "own", "timestamp": at(3), "session_id": B, "cwd": "/work/repo",
    });
    f.transcript(
        B,
        &[vec![own], turn(A, 5, "Shared"), turn(B, 9, "On")].concat(),
    );
    f.pass();
    assert_eq!(f.session(B).2.as_deref(), Some(A));
    let conn = f.store.reader().unwrap();
    let count = "SELECT count(*) FROM events e JOIN sessions s ON s.id = e.session_id
        WHERE e.kind = 'prompt' AND s.uuid = ?1";
    let prompts: i64 = conn.query_row(count, [B], |r| r.get(0)).unwrap();
    assert_eq!(prompts, 1, "the shared one is the first's");
}

#[test]
fn a_copy_of_two_alike_goes_on_from_who_wrote_its_last_copied_line() {
    const C: &str = "cccccccc-0000-4000-8000-000000000003";
    let f = Fixture::new("siblings");
    let shared = turn(C, 0, "Shared");
    f.transcript(
        C,
        &[shared.clone(), turn(C, 50, "On in the first")].concat(),
    );
    f.transcript(A, &[shared.clone(), turn(A, 9, "On in a copy")].concat());
    f.transcript(B, &[shared, turn(B, 20, "On in another")].concat());
    f.pass();
    for copy in [A, B] {
        assert_eq!(f.session(copy).2.as_deref(), Some(C));
        assert_eq!(f.prompts(copy).len(), 2);
    }
    // the first went on by itself after both: it is no session that goes on elsewhere
    let conn = f.store.reader().unwrap();
    assert_eq!(store::continued_as(&conn, C).unwrap(), None);
}

#[test]
fn a_session_is_placed_where_the_list_had_it() {
    let f = Fixture::new("placed");
    let renamed = |conn: &mut rusqlite::Connection| -> anyhow::Result<usize> {
        projects::add(
            conn,
            "work",
            "repo",
            &Actor::Panel(None),
            projects::Origin::Created,
            1,
        )?;
        crate::hub::removals::relabel(conn, "work", "repo", "hidden", 2)
    };
    f.store
        .exec_waiting(move |conn| renamed(conn))
        .unwrap()
        .unwrap();
    f.transcript(A, &turn(A, 0, "Go"));
    let replay = f.replay();
    let before = {
        let conn = f.catalog.reader().unwrap();
        let open = HashSet::new();
        let past = catalog::find(&conn, &replay.workspaces, &open, A)
            .unwrap()
            .unwrap();
        (past.workspace, past.project)
    };
    assert_eq!(before.1.as_deref(), Some("hidden"), "{before:?}");
    f.pass();
    let conn = f.store.reader().unwrap();
    let row: (Option<String>, Option<String>) = conn
        .query_row(
            "SELECT workspace, project FROM sessions_named WHERE uuid = ?1",
            [A],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(row, before);
}

#[test]
fn nobody_works_for_days_on_what_was_left() {
    let working = |f: &Fixture, id: &str| {
        let conn = f.store.reader().unwrap();
        let end = start() + 100_000 * MINUTE;
        let stats = conversation::stats(&conn, id, start(), end, false).unwrap();
        stats.working_ms / MINUTE
    };
    let local = |minute: i64, by: &str| {
        let mut line = turn(
            by,
            minute,
            "<local-command-stdout>Bye</local-command-stdout>",
        );
        line.truncate(1);
        line
    };
    // a prompt nobody answered, and a line of Claude Code's own much later
    let f = Fixture::new("left");
    let mut unanswered = turn(A, 0, "Go");
    unanswered.truncate(1);
    f.transcript(A, &[unanswered.clone(), local(5000, A)].concat());
    f.pass();
    assert!(working(&f, A) < 1, "{}", working(&f, A));
    assert_eq!(
        f.session(A).1,
        Some(start()),
        "it ended when it was last heard of"
    );

    // a call whose result Claude Code made up when the session was opened again
    let f = Fixture::new("left-call");
    let mut called = turn(A, 1, "");
    called.remove(0);
    called[0]["message"]["stop_reason"] = "tool_use".into();
    called[0]["message"]["content"] =
        json!([{ "type": "tool_use", "id": "t1", "name": "Bash", "input": {} }]);
    let mut result = turn(A, 900, "");
    result.truncate(1);
    result[0]["message"]["content"] =
        json!([{ "type": "tool_result", "tool_use_id": "t1", "content": "gone" }]);
    f.transcript(
        A,
        &[unanswered, called, result, turn(A, 901, "On")].concat(),
    );
    f.pass();
    assert!(working(&f, A) < 5, "{}", working(&f, A));
}

#[test]
fn a_session_with_two_files_is_read_from_both() {
    let f = Fixture::new("two");
    f.transcript_in("-work-repo", A, &turn(A, 0, "One"));
    f.transcript_in(
        "-work-other",
        A,
        &[turn(A, 0, "One"), turn(A, 5, "Two")].concat(),
    );
    assert_eq!(f.pass().sessions, 1);
    assert_eq!(f.prompts(A), ["One", "Two"]);
    let starts = f
        .events(A)
        .iter()
        .filter(|(_, kind)| kind == "start")
        .count();
    assert_eq!(starts, 1);
    // quiet is what the newest of them is
    let f = Fixture::new("two-quiet");
    f.transcript_in("-work-repo", A, &turn(A, 0, "One"));
    let mut fresh = turn(A, 0, "Two");
    for line in &mut fresh {
        line["uuid"] = format!("fresh-{}", line["type"]).into();
        line["timestamp"] = "2999-01-01T00:00:00Z".into();
    }
    f.transcript_in("-work-other", A, &fresh);
    assert_eq!(f.pass(), Brought::default());
}

#[test]
fn one_that_ends_with_an_interrupt_ends_after_it() {
    let f = Fixture::new("interrupted");
    let mut stopped = turn(A, 3, "[Request interrupted by user]");
    stopped.truncate(1);
    let mut asked = turn(A, 0, "Go");
    asked.truncate(1);
    f.transcript(A, &[asked, stopped].concat());
    f.pass();
    let events = f.events(A);
    assert_eq!(events.last().unwrap(), &(3, "end".to_owned()), "{events:?}");
}

#[test]
fn what_the_hub_knows_of_a_session_stays() {
    let f = Fixture::new("known");
    let mut broken = turn(A, 0, "Cut off");
    broken[1]["message"]["stop_reason"] = "tool_use".into();
    let mut phone = turn(
        A,
        200,
        "<channel source=\"ccdash\">From the phone</channel>",
    );
    phone[0]["origin"] = json!({ "kind": "channel" });
    phone[0]["isMeta"] = true.into();
    f.transcript(A, &[broken, phone, turn(A, 300, "Seen")].concat());
    f.row(A, start() + 290 * MINUTE);
    f.store
        .exec_waiting(|conn| {
            let parent = sessions::reserve(conn, "p-1", 0).unwrap();
            conn.execute(
                "UPDATE sessions SET parent_id = ?1 WHERE uuid = ?2",
                params![parent, A],
            )
        })
        .unwrap()
        .unwrap();
    f.event(A, start() + 1000, "start", json!({ "source": "startup" }));
    f.event(
        A,
        start() + 300 * MINUTE,
        "prompt",
        json!({ "text": "Seen" }),
    );
    assert_eq!(f.pass().sessions, 1);
    let conn = f.store.reader().unwrap();
    let parent: Option<String> = conn
        .query_row(
            "SELECT parent FROM sessions_named WHERE uuid = ?1",
            [A],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(parent.as_deref(), Some("p-1"));
    let first: Vec<_> = f
        .events(A)
        .into_iter()
        .filter(|(at, k)| *at == 0 && k == "start")
        .collect();
    assert_eq!(first.len(), 1, "the hub saw it start");
    assert_eq!(f.prompts(A).len(), 3);
}

#[test]
fn a_beginning_of_messages_from_the_phone_is_one() {
    let f = Fixture::new("phone");
    let mut phone = turn(A, 0, "<channel source=\"ccdash\">From the phone</channel>");
    phone[0]["origin"] = json!({ "kind": "channel" });
    phone[0]["isMeta"] = true.into();
    f.transcript(A, &[phone, turn(A, 90, "Seen")].concat());
    f.row(A, start() + 80 * MINUTE);
    f.event(
        A,
        start() + 90 * MINUTE,
        "prompt",
        json!({ "text": "Seen" }),
    );
    assert_eq!(f.pass().sessions, 1);
    assert_eq!(f.prompts(A).len(), 2);
}

#[test]
fn a_workflows_subagents_are_the_sessions_too() {
    let f = Fixture::new("workflow");
    let path = f.transcript(A, &turn(A, 0, "Go"));
    let run = path.with_extension("").join("subagents/workflows/w1");
    fs::create_dir_all(&run).unwrap();
    let agent: String = turn("x", 1, "Look")
        .iter()
        .map(|l| format!("{l}\n"))
        .collect();
    fs::write(run.join("agent-a1.jsonl"), agent).unwrap();
    f.pass();
    let conn = f.store.reader().unwrap();
    assert!(conversation::agent_run(&conn, A, "a1").unwrap().is_some());
}
