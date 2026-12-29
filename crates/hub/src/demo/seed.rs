//! The demo's week of history, written through the hub's own reducer
//! (`State`) into a fresh store, with the notes, the reports, the files
//! and the harness.

use std::{
    collections::{BTreeMap, HashMap},
    io::Write,
    path::Path,
};

use anyhow::{Context, Result};
use ccdash_data::hub::{machines, workspaces as rows};
use ring::digest;
use rusqlite::Connection;
use serde_json::json;

use super::{
    script::{
        ARCHIVED, ARCHIVED_NOTES, ARCHIVED_PROJECTS, AWAY, CLOSED, DemoReport, FILES, HARNESS,
        HARNESS_OWNER, HISTORY, HOME, HarnessStep, LIVE, NOTES, PAGES, PROJECTS, REMOVED,
        REMOVED_NOTES, REPORTS, ROOT, WORK, WORKSPACES,
    },
    timeline::{self, Built, Limits, POLL_MS},
    usage,
};
use crate::{
    actors::Actor,
    attachments::{self, Attachment},
    event::Event,
    events,
    fsx::ModeExt,
    harness,
    hub::{projects as registry, reports::Reports},
    knowledge::{self, NoteKind, NoteOp, Status, Upsert, records::ReportFile},
    report::{self, Meta},
    sessions,
    state::{Effects, ProcPoll, State},
    store::Store,
    wire::{Envelope, Source},
    workspace::Workspaces,
};

const MINUTE: i64 = 60_000;
/// The last line of a demo report's abstract.
const MADE_UP: &str = "Made up for the demo: the figures, the machines and the names are not real.";
const DAY: i64 = 24 * 60 * MINUTE;
/// The newest entry of the storefront's older progress ([`WORK`]), and the
/// time from one to the next.
const OLDER: i64 = 9 * DAY;
const BETWEEN: i64 = 19 * 60 * MINUTE;

enum Item {
    Hook(Envelope),
    /// A file its session (the id) showed.
    Shown(&'static str, Event),
    Polls(Vec<ProcPoll>),
}

/// Writes the history as of `now`, the files into `files` (the hub's
/// `attachments.dir`); what the account had spent by then goes on in
/// `limits`.
pub async fn seed(
    store: &Store,
    reports: &Reports,
    workspaces: &Workspaces,
    files: &Path,
    now: i64,
    limits: &mut Limits,
) -> Result<()> {
    // NOTE: before the sessions, whose rows name their workspace and project by id
    store
        .exec(move |conn| -> Result<()> {
            keep_workspaces(conn, now)?;
            keep_projects(conn, now)
        })
        .await??;
    let earliest = HISTORY
        .iter()
        .max_by_key(|s| s.ago_min)
        .context("the demo has a history")?;
    let (five_anchor, week_anchor) = limits.anchors();
    let before = now - earliest.ago_min * MINUTE;
    let mut usage = usage::made_up(before, five_anchor, week_anchor);
    limits.carry(before, usage.week_pct);
    let mut timeline: Vec<(i64, &'static str, Item)> = Vec::new();
    let mut polls: BTreeMap<(i64, &'static str), Vec<ProcPoll>> = BTreeMap::new();
    for s in HISTORY {
        let built: Built = timeline::build(s, now - s.ago_min * MINUTE, None);
        let mut tick = built.start - built.start.rem_euclid(POLL_MS) + POLL_MS;
        while tick < built.end {
            polls
                .entry((tick, s.host))
                .or_default()
                .push(timeline::poll(s, &built, tick));
            tick += POLL_MS;
        }
        timeline.extend(
            built
                .shown
                .into_iter()
                .map(|(ts, data)| (ts, s.host, Item::Shown(s.id, data))),
        );
        timeline.extend(
            built
                .envelopes
                .into_iter()
                .map(|e| (e.ts, s.host, Item::Hook(e))),
        );
    }
    timeline.extend(
        polls
            .into_iter()
            .map(|((ts, host), polls)| (ts, host, Item::Polls(polls))),
    );
    timeline.sort_by_key(|(ts, ..)| *ts);

    let mut states: HashMap<&str, State> = HashMap::new();
    let mut weeks = Vec::new();
    for (ts, host, item) in timeline {
        let state = states.entry(host).or_insert_with(|| {
            State::new(host.to_owned(), Vec::new(), workspaces.clone())
                .with_tool_output_bytes(8_192)
        });
        let mut fx = Effects::default();
        match item {
            Item::Hook(mut env) => {
                if env.source == Source::Statusline {
                    limits.fill(&mut env);
                    if let Some(pct) =
                        env.payload["rate_limits"]["seven_day"]["used_percentage"].as_f64()
                    {
                        weeks.push((ts, pct));
                    }
                }
                state.apply(&env, &mut fx);
            }
            Item::Polls(polls) => state.resources(polls, ts, &mut fx),
            Item::Shown(session, file) => fx.store.push(timeline::shown(session, ts, file)),
        }
        for msg in fx.store {
            store.send(host, msg);
        }
    }

    usage::follow(&mut usage, &weeks, now, week_anchor);

    let mut published = Vec::with_capacity(REPORTS.len());
    for r in REPORTS {
        let at = now - r.ago * MINUTE;
        let made = r.made.map(|days| knowledge::ymd(now - days * DAY));
        let body = r.body.map_or_else(|| report_body(r), str::to_owned);
        let date = made.clone().unwrap_or_else(|| knowledge::ymd(at));
        let html = report::build(
            &Meta {
                title: r.title,
                date: &date,
            },
            &body,
        );
        reports
            .stage(r.workspace, r.slug, html.as_bytes())
            .with_context(|| format!("the demo report {}", r.slug))?
            .commit()?;
        let file = ReportFile {
            published_at: at,
            date: made,
            bytes: i64::try_from(html.len())?,
            sha256: sha256(html.as_bytes()),
            host: Some(
                if r.workspace == "personal" {
                    "laptop"
                } else {
                    "desk"
                }
                .to_owned(),
            ),
            path: None,
            rebuilt_at: None,
        };
        published.push((r, file));
    }
    let files = files.to_owned();
    store
        .exec(move |conn| -> Result<()> {
            keep_files(conn, &files, now)?;
            keep_harness(conn, now)?;
            keep_away(conn, now)?;
            usage::keep(conn, &usage, earliest.host, now)?;
            let mut slugs = HashMap::new();
            for note in NOTES {
                let op: NoteOp = serde_json::from_str(note.op)
                    .with_context(|| format!("demo note {}", note.op))?;
                let written = knowledge::apply(
                    conn,
                    note.workspace,
                    note.project,
                    &Actor::on("desk", note.by),
                    &op,
                    &crate::visibility::Sight::everything(),
                    now - note.ago_min * MINUTE,
                )?;
                slugs.insert(written.title.clone(), (note.workspace, written.slug));
            }
            for (n, (page, (done, outcome))) in WORK
                .iter()
                .flat_map(|work| PAGES.iter().map(move |page| (page, work)))
                .enumerate()
            {
                let op = NoteOp::Progress {
                    text: format!("{page}: {done}\n\n{outcome}"),
                    project: None,
                    issue: None,
                };
                let at = now - OLDER - n as i64 * BETWEEN;
                let everything = crate::visibility::Sight::everything();
                let by = Actor::Machine("desk".into());
                knowledge::apply(conn, "acme", Some("storefront"), &by, &op, &everything, at)?;
            }
            for (title, ago, by) in CLOSED {
                let (ws, slug) = slugs.get(*title).context("a closed issue the demo lacks")?;
                let op: NoteOp = serde_json::from_value(json!({
                    "op": "issue_update",
                    "slug": slug,
                    "status": "closed",
                    "comment": "Fixed.",
                }))?;
                knowledge::apply(
                    conn,
                    ws,
                    None,
                    &Actor::on("desk", Some(by)),
                    &op,
                    &crate::visibility::Sight::everything(),
                    now - ago * MINUTE,
                )?;
            }
            for (r, file) in published {
                let at = file.published_at;
                let up = Upsert {
                    slug: r.slug.to_owned(),
                    kind: NoteKind::Report,
                    project: r.project.map(str::to_owned),
                    title: r.title.to_owned(),
                    summary: Some(r.summary.to_owned()),
                    status: if r.archived {
                        Status::Archived
                    } else {
                        Status::Active
                    },
                    extra: json!(file),
                    body: format!(
                        "{}\n\n- How: {}, measured and written up by a session.\n- {MADE_UP}",
                        r.summary, r.title
                    ),
                    links: Vec::new(),
                    created_at: Some(at),
                    updated_at: Some(at),
                    verified: true,
                };
                let by = Actor::Machine("desk".into());
                knowledge::upsert(conn, r.workspace, &up, &by, at)?;
            }
            Ok(())
        })
        .await??;
    Ok(())
}

fn sha256(bytes: &[u8]) -> String {
    let digest = digest::digest(&digest::SHA256, bytes);
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// The machine that is off, as the hub knew it last.
fn keep_away(conn: &Connection, now: i64) -> Result<()> {
    let (name, days) = AWAY;
    let status = json!({
        "name": name,
        "connected": false,
        "since": now - days * DAY,
        "place": { "home": HOME },
        "protocol": crate::protocol::VERSION,
    });
    machines::save(conn, name, &serde_json::from_value(status)?, now)
}

/// The workspaces, and the archived one with its projects and notes.
fn keep_workspaces(conn: &Connection, now: i64) -> Result<()> {
    let made = now - 60 * DAY;
    let add = |id: &str| -> Result<()> {
        let path = format!("{ROOT}/{id}");
        // NOTE: one is called otherwise than its identifier
        let name = if id == "personal" {
            "Personal things"
        } else {
            id
        };
        let usual = format!("~/code/{id}");
        rows::add(
            conn,
            (id, name),
            &usual,
            rows::Origin::Existing,
            &Actor::Panel(None),
            made,
        )?;
        for host in ["desk", "laptop"] {
            let used = rows::Standing::Used {
                path: path.clone(),
                real: None,
                seen_at: Some(made),
            };
            rows::stand(conn, id, host, Some(&used), made)?;
        }
        Ok(())
    };
    for name in WORKSPACES {
        add(name)?;
    }
    let (name, days) = ARCHIVED;
    let at = now - days * DAY;
    add(name)?;
    for project in ARCHIVED_PROJECTS {
        let origin = registry::Origin::Existing;
        registry::add(conn, name, project, &Actor::Panel(None), origin, made)?;
    }
    for title in ARCHIVED_NOTES {
        let up = Upsert {
            slug: knowledge::slugify(title),
            kind: NoteKind::Memory,
            project: None,
            title: (*title).to_owned(),
            summary: None,
            status: Status::Active,
            extra: json!({}),
            body: format!("{title}.\n\n{MADE_UP}"),
            links: Vec::new(),
            created_at: Some(at - 5 * DAY),
            updated_at: Some(at),
            verified: false,
        };
        knowledge::upsert(conn, name, &up, &Actor::Panel(None), at)?;
    }
    rows::archive(conn, name, &Actor::Panel(None), at)?;
    Ok(())
}

/// The registry: every project of [`PROJECTS`] a row, and the removed one a
/// tombstone that keeps the notes archived with it.
fn keep_projects(conn: &Connection, now: i64) -> Result<()> {
    let made = now - 60 * DAY;
    for (workspace, names) in PROJECTS {
        for name in *names {
            registry::add(
                conn,
                workspace,
                name,
                &Actor::Panel(None),
                registry::Origin::Created,
                made,
            )?;
        }
    }
    let (workspace, name, days) = REMOVED;
    let at = now - days * DAY;
    registry::add(
        conn,
        workspace,
        name,
        &Actor::Panel(None),
        registry::Origin::Created,
        made,
    )?;
    let mut archived = Vec::new();
    for title in REMOVED_NOTES {
        let up = Upsert {
            slug: knowledge::slugify(title),
            kind: NoteKind::Memory,
            project: Some(name.to_owned()),
            title: (*title).to_owned(),
            summary: None,
            status: Status::Archived,
            extra: json!({}),
            body: format!("{title}.\n\n{MADE_UP}"),
            links: Vec::new(),
            created_at: Some(at - 20 * DAY),
            updated_at: Some(at),
            verified: false,
        };
        archived.push(knowledge::upsert(conn, workspace, &up, &Actor::Panel(None), at)?.slug);
    }
    registry::remove(conn, workspace, name, &archived, &Actor::Panel(None), at)?;
    Ok(())
}

/// The body of a demo report that has none of its own: its summary and
/// two short sections.
fn report_body(r: &DemoReport) -> String {
    format!(
        r#"<p class="lead">{summary}</p>
<h2>What was looked at</h2>
<p>The figures behind the summary above. They are made up: this is the demo's data.</p>
<h2>What to do</h2>
<p>Nothing; the demo publishes it so the Reports table has pages, projects and periods to filter by.</p>"#,
        summary = r.summary
    )
}

/// Keeps [`FILES`] as the hub keeps an upload: each a plain file
/// `dir/<id>` with its row, the kind read from its first bytes.
fn keep_files(conn: &Connection, dir: &Path, now: i64) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    for file in FILES {
        let workspace = HISTORY
            .iter()
            .chain(LIVE.iter().map(|live| &live.session))
            .find(|s| s.id == file.session)
            .and_then(|s| s.dir.split_once('/'))
            .map(|(workspace, _)| workspace.to_owned())
            .with_context(|| format!("{}: a session the demo lacks", file.name))?;
        let id = file.id();
        let (kind, mime) = attachments::sniff(file.bytes);
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(dir.join(&id))
            .and_then(|mut f| f.write_all(file.bytes))
            .with_context(|| format!("keeping {}", file.name))?;
        let created_at = now - file.ago_min * MINUTE;
        attachments::insert(
            conn,
            &Attachment {
                id,
                name: file.name.to_owned(),
                kind,
                mime: mime.to_owned(),
                bytes: file.bytes.len() as u64,
                sha256: sha256(file.bytes),
                session: Some(file.session.to_owned()),
                workspace: Some(workspace),
                created_at,
                fetched_at: file.sent.then_some(created_at + MINUTE / 6),
                pinned: file.pinned,
                source: file.source,
                caption: None,
                metadata: Default::default(),
                expires_at: None,
                url: None,
            },
        )?;
    }
    Ok(())
}

/// Writes [`HARNESS`] through the store's own functions, each step at its
/// time: the versions, and what was published, rejected and removed. Then
/// what the machines have on disk beside them ([`super::found`]).
pub(super) fn keep_harness(conn: &Connection, now: i64) -> Result<()> {
    let sight = crate::visibility::Sight::everything();
    let bounds = harness::Bounds::HUB;
    let owner = harness::Origin::panel(None, HARNESS_OWNER);
    let mut proposed: Vec<(i64, &str, Event)> = Vec::new();
    for entry in HARNESS {
        let scope = match entry.workspace {
            Some(workspace) => harness::Scope::workspace(workspace),
            None => harness::Scope::Everywhere,
        };
        let mut made: Option<harness::Entry> = None;
        for (ago, step) in entry.steps {
            let at = now - ago * MINUTE;
            let id = made.as_ref().map(|entry| entry.id);
            let done = match (step, id) {
                (HarnessStep::Draft { from, note, files }, id) => {
                    let files: Vec<harness::File> = files
                        .iter()
                        .map(|(path, content, executable)| harness::File {
                            path: (*path).to_owned(),
                            content: content.to_vec(),
                            executable: *executable,
                        })
                        .collect();
                    let origin = match from.0 {
                        harness::OriginKind::Panel => owner.clone(),
                        kind => harness::Origin::new(kind, from.1),
                    };
                    let note = (*note).to_owned();
                    match id {
                        None => {
                            let new = harness::NewEntry {
                                kind: entry.kind,
                                scope: scope.clone(),
                                name: entry.name.to_owned(),
                                files,
                                note,
                                origin,
                            };
                            harness::create(conn, &new, &bounds, &sight, at)?
                        }
                        Some(id) => {
                            let published = made.as_ref().and_then(|e| e.published.as_ref());
                            let draft = harness::Draft {
                                base: published.map(|version| version.version),
                                files,
                                note,
                                origin,
                            };
                            harness::draft(conn, id, &draft, &bounds, &sight, at)?
                        }
                    }
                    .map(|written| {
                        proposed.extend(
                            (from.0 == harness::OriginKind::Session)
                                .then(|| (at, from.1, harness::machines::event(&written))),
                        );
                        written.entry
                    })
                }
                (HarnessStep::Publish(version), Some(id)) => {
                    let how = harness::Publish::default();
                    harness::publish(conn, id, *version, how, &owner, &sight, at)?
                        .map(|written| written.entry)
                }
                (HarnessStep::Reject(version), Some(id)) => {
                    harness::reject(conn, id, *version, &owner, &sight, at)?
                        .map(|written| written.entry)
                }
                (HarnessStep::Withdraw(version), Some(id)) => {
                    harness::withdraw(conn, id, *version, &owner, &sight, at)?
                        .map(|written| written.entry)
                }
                (HarnessStep::Remove, Some(id)) => harness::remove(conn, id, &owner, &sight, at)?,
                (_, None) => {
                    anyhow::bail!("the demo's {}: decided before it is made", entry.name)
                }
            };
            match done {
                Ok(entry) => made = Some(entry),
                Err(refused) => {
                    anyhow::bail!("the demo's {}: {}", entry.name, refused.message())
                }
            }
        }
    }
    // the chats of the sessions that proposed say so, as the hub's core has them say it
    let all = HISTORY.iter().chain(LIVE.iter().map(|live| &live.session));
    let hosts: HashMap<&str, &str> = all.map(|s| (s.id, s.host)).collect();
    for (at, session, event) in proposed {
        let Some(host) = hosts.get(session) else {
            anyhow::bail!("the demo's harness: no session {session}");
        };
        let session = sessions::reserve(conn, session, now)?;
        events::put(
            conn,
            session,
            machines::reserve_any(conn, host, now)?,
            at,
            &event,
        )?;
    }
    super::found::keep(conn, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{attachments::Kind, demo::script::PROJECTS, util::now_ms};

    #[tokio::test]
    async fn the_week_goes_through_the_reducer_into_every_table() {
        let dir = std::env::temp_dir().join(format!("ccdash-demo-seed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("ccdash.db"), Default::default()).unwrap();
        let reports = Reports::open(&dir.join("reports"), 32).unwrap();
        let dirs: Vec<String> = WORKSPACES.iter().map(|w| format!("{ROOT}/{w}")).collect();
        let now = now_ms();
        let mut limits = Limits::new(now);
        seed(
            &store,
            &reports,
            &Workspaces::new(&dirs, ""),
            &dir.join("attachments"),
            now,
            &mut limits,
        )
        .await
        .unwrap();
        let counts = store
            .exec(|conn| {
                let n = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
                [
                    n("SELECT count(*) FROM sessions_named"),
                    n("SELECT count(*) FROM sessions WHERE ended_at IS NOT NULL"),
                    n("SELECT count(*) FROM notes"),
                    n("SELECT count(*) FROM events WHERE kind = 'permission'"),
                    n("SELECT count(*) FROM limit_readings WHERE key = 'five_hour'"),
                    n("SELECT count(*) FROM proc_samples"),
                ]
            })
            .await
            .unwrap();
        let [sessions, ended, notes, asks, readings, procs] = counts;
        assert_eq!(sessions, HISTORY.len() as i64);
        assert_eq!(ended, sessions, "every past session ends");
        assert_eq!(
            notes,
            (NOTES.len()
                + PAGES.len() * WORK.len()
                + REPORTS.len()
                + REMOVED_NOTES.len()
                + ARCHIVED_NOTES.len()) as i64,
            "the notes, the older progress, the reports and what a removed project and an archived workspace left"
        );
        assert!(asks > 0 && readings > 0 && procs > 0, "{counts:?}");
        assert!(
            dir.join("reports/acme/dependency-audit--2026-11.html")
                .is_file()
        );
        let files = store
            .exec(|conn| attachments::list(conn, None))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(files.len(), FILES.len());
        for file in &files {
            let kept = std::fs::metadata(dir.join("attachments").join(&file.id)).unwrap();
            assert_eq!(kept.len(), file.bytes, "{}", file.name);
            assert!(file.created_at < now && file.workspace.is_some());
        }
        // NOTE: the panel's scenes (`web/scenes/files.scenes`) walk these
        let of = |kind| files.iter().filter(|f| f.kind == kind).count();
        assert!(of(Kind::Image) >= 3 && of(Kind::Video) >= 2, "{files:?}");
        assert!(of(Kind::Audio) >= 1 && of(Kind::File) >= 1, "{files:?}");
        // the harness, as the panel's list and a machine have it
        let (listed, shown, acme, lone) = store
            .exec(|conn| -> Result<_> {
                let sight = crate::visibility::Sight::everything();
                Ok((
                    harness::list(conn, true, &sight)?,
                    harness::list(conn, false, &sight)?,
                    harness::for_machine(conn, &["acme".to_owned()])?,
                    harness::for_machine(conn, &[])?,
                ))
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(listed.len(), HARNESS.len());
        // NOTE: the removed one is listed unasked: a draft waits on it
        assert_eq!(shown, listed);
        let entry = |name: &str| listed.iter().find(|e| e.name == name).unwrap();
        let waiting = |name: &str| -> Vec<u32> {
            let drafts = entry(name).drafts.iter();
            drafts.map(|draft| draft.version).collect()
        };
        let owner = harness::Origin::panel(None, HARNESS_OWNER);
        let commits = entry("commit-messages");
        let published = commits.published.as_ref().unwrap();
        assert_eq!(published.version, 4);
        assert_eq!(published.decided_by.as_ref(), Some(&owner));
        assert!(published.decided_at.unwrap() < now && published.lines > 3);
        assert_eq!(
            (waiting("commit-messages"), commits.drafts[0].base),
            (vec![3], Some(2)),
            "a draft made from a version that is replaced by now"
        );
        assert_eq!(waiting("incident-notes"), [3, 2]);
        assert!(
            waiting("storefront-tests").is_empty(),
            "its draft was rejected"
        );
        let removed = entry("dotfiles-shell");
        assert_eq!(waiting("dotfiles-shell"), [2]);
        assert!(removed.drafts[0].created_at < removed.removed_at.unwrap());
        let merged = &entry("dotfiles-links").drafts[0];
        assert_eq!(
            (merged.version, merged.base, merged.merged),
            (4, Some(3), Some(3)),
            "made from version 1, and merged with what was published since"
        );
        let never = entry("weekly-review");
        assert_eq!(
            (never.published.as_ref(), waiting("weekly-review")),
            (None, vec![2]),
            "its first draft was withdrawn"
        );
        // publishing the two drafts that are behind is refused, each for its reason
        let (stale_of, removed_of) = (commits.id, removed.id);
        let by = owner.clone();
        let (stale, gone) = store
            .exec(move |conn| -> Result<_> {
                let sight = crate::visibility::Sight::everything();
                let how = harness::Publish::default();
                Ok((
                    harness::publish(conn, stale_of, 3, how, &by, &sight, now)?,
                    harness::publish(conn, removed_of, 2, how, &by, &sight, now)?,
                ))
            })
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(
                stale,
                Err(harness::Refused::Stale {
                    published: Some(4),
                    ..
                })
            ),
            "{stale:?}"
        );
        assert!(
            matches!(gone, Err(harness::Refused::Removed { .. })),
            "{gone:?}"
        );
        // when Claude Code has each: acme has one that is always there, an instruction and a
        // skill for one project's files, and an instruction for those of two
        let applies = |name: &str| entry(name).published.as_ref().map(|p| p.applies.clone());
        let to_paths = |globs: &[&str]| {
            let globs = globs.iter().map(|glob| (*glob).to_owned()).collect();
            Some(harness::Applies::Paths { globs })
        };
        assert_eq!(applies("incident-notes"), Some(harness::Applies::Always));
        assert_eq!(
            applies("storefront-tests"),
            to_paths(&["storefront/src/**/*.ts", "storefront/src/**/*.svelte"])
        );
        assert_eq!(
            applies("product-pages"),
            to_paths(&[
                "storefront/src/routes/products/**",
                "storefront/static/products/**"
            ])
        );
        assert_eq!(
            applies("money-in-cents"),
            to_paths(&["storefront/src/**/*.{ts,svelte}", "billing/src/**/*.rs"])
        );
        // every glob of a workspace's entry starts in a project the demo has there
        for entry in &listed {
            let versions = entry.published.iter().chain(&entry.drafts);
            for version in versions {
                let globs = match &version.applies {
                    harness::Applies::Always => continue,
                    harness::Applies::Paths { globs } => globs,
                    harness::Applies::Unread => panic!("{}: not read", entry.name),
                };
                let workspace = entry.scope.of_workspace().expect(&entry.name);
                let (_, projects) = PROJECTS.iter().find(|(ws, _)| *ws == workspace).unwrap();
                for glob in globs {
                    let project = glob.split('/').next().unwrap();
                    assert!(projects.contains(&project), "{}: {glob}", entry.name);
                }
            }
        }
        // a machine with acme: what is published there and everywhere, no draft's files
        let names: Vec<&str> = acme.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "commit-messages",
                "money-in-cents",
                "storefront-tests",
                "release-checklist",
                "incident-notes",
                "product-pages"
            ]
        );
        assert_eq!(lone.len(), 2, "what is for everywhere");
        let release = &acme[3];
        let runs: Vec<(&str, bool)> = release
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.executable))
            .collect();
        assert_eq!(
            runs,
            [
                ("SKILL.md", false),
                ("reference/changelog.md", false),
                ("reference/workflow.png", false),
                ("scripts/next-version.sh", true),
            ]
        );
        let picture = &release.files[2];
        assert!(std::str::from_utf8(&picture.content).is_err() && picture.content.len() < 4096);
        assert_eq!(
            acme[4].files.len(),
            1,
            "the published skill, not its drafts"
        );
        // each origin and each state is met
        let distinct = |column: &'static str| {
            store.exec(move |conn| -> Result<Vec<String>> {
                let mut stmt = conn.prepare(&format!(
                    "SELECT DISTINCT {column} FROM harness_versions v
                        JOIN actors a ON a.id = v.created_by_id ORDER BY {column}"
                ))?;
                let rows = stmt.query_map([], |row| row.get(0))?;
                Ok(rows.collect::<rusqlite::Result<_>>()?)
            })
        };
        let origins = distinct("a.kind").await.unwrap().unwrap();
        assert_eq!(origins, ["machine", "panel", "session"]);
        let states = distinct("v.state").await.unwrap().unwrap();
        assert_eq!(
            states,
            ["draft", "published", "rejected", "replaced", "withdrawn"]
        );
        // every version passes the rules, and one has a word said of it
        let mut said = Vec::new();
        for demo in HARNESS {
            for (_, step) in demo.steps {
                let HarnessStep::Draft { files, .. } = step else {
                    continue;
                };
                let files: Vec<harness::File> = files
                    .iter()
                    .map(|(path, content, executable)| harness::File {
                        path: (*path).to_owned(),
                        content: content.to_vec(),
                        executable: *executable,
                    })
                    .collect();
                said.extend(harness::check_files(demo.kind, demo.name, &files).unwrap());
            }
        }
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].starts_with(
                "`template.md` holds 1 character a reader does not see, the first on line 5"
            ),
            "{said:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
