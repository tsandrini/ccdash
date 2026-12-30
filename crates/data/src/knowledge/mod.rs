//! The knowledge layer: memories, issues, progress and documents as notes
//! in the hub's database, linked org-roam style (`[[slug]]`), searched
//! with FTS5 and scoped by workspace. Everything here runs on a database
//! connection; the hub calls it on the writer thread, the panel on a
//! reader. `tools` turns tool calls into operations and results into text.

pub mod export;
pub mod lists;
pub mod projects;
pub mod records;

pub use ccdash_core::knowledge::*;
pub(crate) use records::{WIDTH, columns, row_note};

use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

use anyhow::{Context, Result, bail};
use records::{NoteRecord, ReportFile, ReportRecord, Said};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    TS,
    actors::{Actor, ActorKind},
    db::{
        Id,
        record::{first, insert, save},
    },
    hub::{machines, projects as registry, workspaces},
    nested,
    util::truncate,
    visibility::{SQL_NOTE_SEEN, SQL_SESSION_SEEN, Sight},
    worktrees,
};

/// The session that wrote a note, of what the note says of it: that is its
/// id, or the word of who else it was ([`ActorKind`]).
fn by_session(by: Option<&str>) -> Option<&str> {
    by.filter(|by| ActorKind::parse(by).is_none())
}

/// The project's notes by kind and status, for the removal dialog.
pub fn project_counts(
    conn: &Connection,
    workspace: &str,
    project: &str,
) -> Result<BTreeMap<String, u32>> {
    let mut out = BTreeMap::new();
    let mut stmt = conn
        .prepare_cached("SELECT kind, count(*) FROM notes WHERE project_id = ?1 GROUP BY kind")?;
    for row in stmt.query_map([registry::id_of(conn, workspace, project)?], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?))
    })? {
        let (kind, n) = row?;
        out.insert(kind, n);
    }
    Ok(out)
}

/// What [`retire_project`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Retired {
    /// How many notes it touched.
    pub notes: usize,
    /// The slugs of the reports deleted (their files go too).
    pub reports: Vec<String>,
    /// The slugs it archived: what a restore of the project brings back.
    pub archived: Vec<String>,
}

/// Does `action` to every note of `project`. Run it in a transaction.
pub fn retire_project(
    conn: &Connection,
    workspace: &str,
    project: &str,
    action: &ProjectNotes,
    by: &Actor,
    now: i64,
) -> Result<Retired> {
    let mut out = Retired::default();
    let Some(id) = registry::id_of(conn, workspace, project)? else {
        return Ok(out);
    };
    let slugs = |sql: &str| -> Result<Vec<String>> {
        Ok(conn
            .prepare(sql)?
            .query_map([id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    };
    out.notes = match action {
        ProjectNotes::Archive => {
            out.archived = slugs(
                "SELECT slug FROM notes WHERE project_id = ?1
                    AND status IN ('active', 'stale') ORDER BY slug",
            )?;
            conn.execute(
                "UPDATE notes SET status = 'archived', archived_at = ?2, archived_by_id = ?3,
                    updated_at = ?2, updated_by_id = ?3, version = version + 1
                    WHERE project_id = ?1 AND status IN ('active', 'stale')",
                params![id, now, by.id(conn, now)?],
            )?
        }
        ProjectNotes::Move { to } => {
            let to = to.as_deref().filter(|t| !t.is_empty());
            if to == Some(project) {
                bail!("the notes are in {project} already");
            }
            let to = to
                .map(|to| registry::reserve(conn, workspace, to, now))
                .transpose()?;
            conn.execute(
                "UPDATE notes SET project_id = ?2, updated_at = ?3, updated_by_id = ?4,
                    version = version + 1
                    WHERE project_id = ?1",
                params![id, to, now, by.id(conn, now)?],
            )?
        }
        ProjectNotes::Delete => {
            out.reports =
                slugs("SELECT slug FROM notes WHERE project_id = ?1 AND kind = 'report'")?;
            conn.execute("DELETE FROM notes WHERE project_id = ?1", [id])?
        }
    };
    Ok(out)
}

fn check(up: &Upsert) -> Result<()> {
    if !valid_slug(&up.slug) {
        bail!(
            "{:?} is not a slug (lowercase words joined with '-')",
            up.slug
        );
    }
    if up.title.trim().is_empty() {
        bail!("the title is empty");
    }
    if up.title.chars().count() > MAX_TITLE {
        bail!("titles are at most {MAX_TITLE} characters");
    }
    if up.body.len() > MAX_BODY {
        bail!("bodies are at most {} KB", MAX_BODY / 1024);
    }
    if !up.extra.is_object() {
        bail!("extra must be an object");
    }
    Ok(())
}

pub fn get(conn: &Connection, workspace: &str, slug: &str) -> Result<Option<Note>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {} FROM notes_named n WHERE n.workspace = ?1 AND n.slug = ?2",
            columns("n")
        ))?
        .query_row(params![workspace, slug], row_note)
        .optional()?)
}

/// Every note of `kind`, across workspaces, by workspace and slug.
pub fn of_kind(conn: &Connection, kind: NoteKind) -> Result<Vec<Note>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {} FROM notes_named n WHERE n.kind = ?1 ORDER BY n.workspace, n.slug",
            columns("n")
        ))?
        .query_map([kind], row_note)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Keeps what became of a report's file when the hub put it into a newer
/// design: the report says what it said, so its version stays.
pub fn report_rebuilt(
    conn: &Connection,
    workspace: &str,
    slug: &str,
    bytes: usize,
    sha256: &str,
    now: i64,
) -> Result<()> {
    conn.execute(
        "UPDATE reports SET bytes = ?2, sha256 = ?3, rebuilt_at = ?4, updated_at = ?4 WHERE id = ?1",
        params![
            id_of(conn, workspace, slug)?,
            i64::try_from(bytes)?,
            sha256,
            now
        ],
    )?;
    Ok(())
}

fn id_of(conn: &Connection, workspace: &str, slug: &str) -> Result<Option<Id<NoteRecord>>> {
    Ok(conn
        .prepare_cached("SELECT id FROM notes_named WHERE workspace = ?1 AND slug = ?2")?
        .query_row(params![workspace, slug], |r| r.get(0))
        .optional()?)
}

/// Stores `up` under its slug in `workspace`: creates the note, or
/// replaces its content when something differs, which is a new version; the
/// one before it is kept. A workspace and a project that are none are held
/// for it by name ([`registry::reserve`]); whoever is to see them listed
/// adds them first.
///
/// What `up` does not know is left as it is: the explicit links the note
/// has, the facts of a report's file.
///
/// # Errors
///
/// `up` is no note (its slug, its title, its size), the slug is a note's of
/// another kind, the issue it is on is none, or the store failed. Nothing
/// is written then.
pub fn upsert(
    conn: &Connection,
    workspace: &str,
    up: &Upsert,
    by: &Actor,
    now: i64,
) -> Result<Written> {
    check(up)?;
    let written = |note: &NoteRecord, created, changed, kept| Written {
        slug: note.slug.clone(),
        kind: note.kind,
        title: note.title.clone(),
        status: note.status,
        version: note.version,
        created,
        changed,
        kept,
    };
    let old: Option<NoteRecord> = first(
        conn,
        "WHERE workspace_id = (SELECT id FROM workspaces WHERE identifier = ?1) AND slug = ?2",
        params![workspace, up.slug],
    )?;
    if let Some(old) = &old {
        if old.kind != up.kind {
            bail!(
                "{} is a {}, not a {}; pick another slug",
                up.slug,
                old.kind,
                up.kind
            );
        }
        // NOTE: imports carry the file's mtime; what the hub changed after it stays
        if up.updated_at.is_some_and(|at| old.updated_at > at) {
            return Ok(written(old, false, false, true));
        }
    }

    let conn = nested::begin(conn)?;
    let said = Said::of(up.kind, &up.extra);
    let issue_id = match &said.issue {
        None => None,
        Some(slug) => Some(
            id_of(&conn, workspace, slug)?.with_context(|| format!("no note {slug:?} to be on"))?,
        ),
    };
    let mut note = match &old {
        Some(old) => old.clone(),
        None => NoteRecord::new(workspaces::reserve(&conn, workspace, now)?, up, now),
    };
    note.project_id = match &up.project {
        None => None,
        Some(name) => Some(registry::reserve(&conn, workspace, name, now)?),
    };
    note.title.clone_from(&up.title);
    note.summary.clone_from(&up.summary);
    note.status = up.status;
    note.priority = said.priority;
    note.issue_id = issue_id;
    note.metadata = said.metadata;
    note.body.clone_from(&up.body);
    let file = match said.file {
        None => None,
        Some(file) => file_to_save(&conn, note.id, file, now)?,
    };
    if old.as_ref() == Some(&note) && file.is_none() {
        return Ok(written(&note, false, false, false));
    }

    note.version += 1;
    note.updated_at = match &old {
        Some(_) => up.updated_at.unwrap_or(now),
        None => up.updated_at.unwrap_or(note.created_at),
    };
    note.updated_by_id = Some(by.id(&conn, now)?);
    if old.is_none() {
        note.created_by_id = note.updated_by_id;
    }
    if up.verified {
        note.verified_at = Some(now);
    }
    if note.status != Status::Stale {
        note.stale_reason = None;
    }
    let was = old.as_ref().map(|old| old.status);
    if note.status != Status::Archived {
        (note.archived_at, note.archived_by_id) = (None, None);
    } else if was != Some(Status::Archived) && (was.is_some() || *by != Actor::Import) {
        // NOTE: a box that was ticked when its plan was imported was done at a time nobody knows
        (note.archived_at, note.archived_by_id) = (Some(note.updated_at), note.updated_by_id);
    }
    if old.is_some() {
        save(&conn, &note)?;
    } else {
        note.id = insert(&conn, &note)?;
    }
    if let Some(file) = file {
        save(
            &conn,
            &ReportRecord {
                id: note.id,
                ..file
            },
        )?;
    }
    let mut links = up.links.clone();
    links.extend(said.issue.map(|issue| (issue, LinkKind::Relates)));
    relink(&conn, &note, &links, now)?;
    conn.commit()?;
    Ok(written(&note, old.is_none(), true, false))
}

/// The row for what is said of the file of the report `note`; none when it
/// is there already.
fn file_to_save(
    conn: &Connection,
    note: Id<NoteRecord>,
    file: ReportFile,
    now: i64,
) -> Result<Option<ReportRecord>> {
    let old: Option<ReportRecord> = first(conn, "WHERE id = ?1", [note])?;
    let mut new = ReportRecord {
        id: note,
        published_at: file.published_at,
        made_on: file.date,
        bytes: file.bytes,
        sha256: file.sha256,
        machine_id: machines::reserve_any(conn, &file.host.unwrap_or_default(), now)?,
        path: file.path,
        rebuilt_at: file.rebuilt_at,
        created_at: old.as_ref().map_or(now, |old| old.created_at),
        updated_at: old.as_ref().map_or(now, |old| old.updated_at),
    };
    if old.as_ref() == Some(&new) {
        return Ok(None);
    }
    new.updated_at = now;
    Ok(Some(new))
}

/// Brings the links out of `note` to what it says now: the `[[…]]`s of its
/// body, and `more`. A link that was made otherwise than by a `[[…]]` stays.
fn relink(
    conn: &Connection,
    note: &NoteRecord,
    more: &[(String, LinkKind)],
    now: i64,
) -> Result<()> {
    let mut mentions: BTreeMap<String, usize> = BTreeMap::new();
    for (slug, pos) in wiki_links(&note.body) {
        mentions.entry(slug).or_insert(pos);
    }
    let named: Vec<&String> = mentions.keys().collect();
    conn.prepare_cached(
        "DELETE FROM note_links WHERE note_id = ?1 AND kind = 'mentions'
            AND slug NOT IN (SELECT value FROM json_each(?2))",
    )?
    .execute(params![note.id, serde_json::to_string(&named)?])?;
    let mut put = conn.prepare_cached(
        "INSERT INTO note_links (note_id, slug, kind, pos, created_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?5)
            ON CONFLICT (note_id, slug, kind) DO UPDATE
                SET pos = excluded.pos, updated_at = excluded.updated_at
                WHERE pos <> excluded.pos",
    )?;
    let more = more
        .iter()
        .filter(|(slug, _)| valid_slug(slug))
        .map(|(slug, kind)| (slug, *kind, 0));
    for (slug, kind, pos) in mentions
        .iter()
        .map(|(slug, pos)| (slug, LinkKind::Mentions, *pos))
        .chain(more)
    {
        if *slug != note.slug {
            put.execute(params![note.id, slug, kind, i64::try_from(pos)?, now])?;
        }
    }
    Ok(())
}

/// Applies a session's write, or one like it, that `by` makes. A note out of
/// the session's `sight` is as good as missing, and what it writes must stay
/// where its sight allows ([`Sight::may_write`]).
///
/// # Errors
///
/// What it asks for is no note or out of its reach, or the store failed.
/// Nothing is written then.
pub fn apply(
    conn: &Connection,
    workspace: &str,
    project: Option<&str>,
    by: &Actor,
    op: &NoteOp,
    sight: &Sight,
    now: i64,
) -> Result<Written> {
    let tx = nested::begin(conn)?;
    let written = apply_in(&tx, workspace, project, by, op, sight, now)?;
    tx.commit()?;
    Ok(written)
}

fn apply_in(
    conn: &Connection,
    workspace: &str,
    project: Option<&str>,
    by: &Actor,
    op: &NoteOp,
    sight: &Sight,
    now: i64,
) -> Result<Written> {
    let seen = |slug: &str| -> Result<Option<Note>> {
        Ok(get(conn, workspace, slug)?.filter(|n| sight.sees(workspace, n.project.as_deref())))
    };
    // NOTE: slugs are unique per workspace, so a hidden note still holds its slug
    let free = |slug: &str| -> Result<()> {
        if get(conn, workspace, slug)?.is_some() && seen(slug)?.is_none() {
            bail!("the slug {slug:?} is taken; pick another");
        }
        Ok(())
    };
    let stays = |up_project: Option<&str>, old: Option<&Note>| -> Result<()> {
        let old_ok = old.is_none_or(|o| sight.may_write(workspace, o.project.as_deref()));
        if old_ok && sight.may_write(workspace, up_project) {
            return Ok(());
        }
        match sight.confined() {
            Some(p) => bail!(
                "this session works in the private project {p}: what it writes stays in {p} \
                    (no workspace-wide note, no other project's)"
            ),
            None => bail!("no such project in this workspace"),
        }
    };
    match op {
        NoteOp::Remember {
            title,
            body,
            slug,
            project: given,
            summary,
            supersedes,
            status,
        } => {
            let slug = match slug {
                Some(s) if !s.trim().is_empty() => s.trim().to_owned(),
                _ => slugify(title),
            };
            free(&slug)?;
            let old = seen(&slug)?;
            let mut up = Upsert {
                slug,
                kind: NoteKind::Memory,
                project: match given.as_deref() {
                    Some("") => None,
                    Some(p) => Some(p.to_owned()),
                    None => project.map(str::to_owned),
                },
                title: title.trim().to_owned(),
                summary: summary.clone().map(|s| s.trim().to_owned()),
                status: status.unwrap_or(Status::Active),
                extra: old.as_ref().map_or_else(|| json!({}), |o| o.extra.clone()),
                body: body.trim().to_owned(),
                links: Vec::new(),
                created_at: None,
                updated_at: None,
                verified: true,
            };
            if let Some(old) = &old {
                // NOTE: a rewrite keeps the project and summary unless given
                if given.is_none() {
                    up.project = old.project.clone();
                }
                if summary.is_none() {
                    up.summary = old.summary.clone();
                }
            }
            if let Some(target) = supersedes
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
            {
                let Some(retired) = seen(target)? else {
                    bail!("no note {target:?} to supersede");
                };
                stays(retired.project.as_deref(), None)?;
                up.links.push((target.to_owned(), LinkKind::Supersedes));
            }
            stays(up.project.as_deref(), old.as_ref())?;
            let written = upsert(conn, workspace, &up, by, now)?;
            if let Some((target, _)) = up.links.first() {
                conn.execute(
                    "UPDATE notes SET status = 'superseded', updated_at = ?2, updated_by_id = ?3,
                        version = version + 1
                        WHERE id = ?1 AND status IN ('active', 'stale')",
                    params![id_of(conn, workspace, target)?, now, by.id(conn, now)?],
                )?;
            }
            Ok(written)
        }
        NoteOp::Verify { slug } => {
            let note =
                seen(slug)?.with_context(|| format!("no note {slug:?} in this workspace"))?;
            let status = match note.status {
                Status::Stale => Status::Active,
                other => other,
            };
            conn.execute(
                "UPDATE notes SET verified_at = ?2, status = ?3, stale_reason = NULL WHERE id = ?1",
                params![id_of(conn, workspace, slug)?, now, status],
            )?;
            Ok(Written {
                slug: slug.clone(),
                kind: note.kind,
                title: note.title,
                status,
                version: note.version,
                created: false,
                changed: note.status != status,
                kept: false,
            })
        }
        NoteOp::IssueAdd {
            title,
            body,
            project: given,
            priority,
        } => {
            let project = match given.as_deref() {
                Some("") => None,
                Some(p) => Some(p.to_owned()),
                None => project.map(str::to_owned),
            };
            let base = match &project {
                Some(p) => format!("{}--{}", slugify(p), slugify(title)),
                None => slugify(title),
            };
            stays(project.as_deref(), None)?;
            let slug = free_slug(conn, workspace, &base)?;
            let up = Upsert {
                slug,
                kind: NoteKind::Issue,
                project,
                title: title.trim().to_owned(),
                summary: None,
                status: Status::Active,
                extra: json!({ "priority": priority.unwrap_or(Priority::Normal) }),
                body: body.clone().unwrap_or_default().trim().to_owned(),
                links: Vec::new(),
                created_at: None,
                updated_at: None,
                verified: false,
            };
            upsert(conn, workspace, &up, by, now)
        }
        NoteOp::IssueUpdate {
            slug,
            status,
            title,
            body,
            priority,
            comment,
            project: moved,
        } => {
            let old =
                seen(slug)?.with_context(|| format!("no issue {slug:?} in this workspace"))?;
            if old.kind != NoteKind::Issue {
                bail!("{slug} is a {}, not an issue", old.kind);
            }
            let mut extra = old.extra.clone();
            if let Some(p) = priority {
                extra["priority"] = json!(p);
            }
            let status = match status.as_deref().map(str::trim) {
                None | Some("") => old.status,
                Some("open") | Some("active") => Status::Active,
                Some("closed") | Some("done") | Some("archived") => Status::Archived,
                Some(other) => bail!("status is open or closed, not {other:?}"),
            };
            let mut text = body.clone().unwrap_or(old.body.clone());
            if let Some(c) = comment.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                let who = by.signed().map_or(String::new(), |by| format!(" ({by})"));
                text = format!("{}\n\n— {}{who}: {c}", text.trim_end(), ymd(now));
            }
            let up = Upsert {
                slug: slug.clone(),
                kind: NoteKind::Issue,
                project: match moved.as_deref() {
                    None => old.project.clone(),
                    Some("") => None,
                    Some(p) => Some(p.to_owned()),
                },
                title: title.clone().unwrap_or(old.title.clone()),
                summary: old.summary.clone(),
                status,
                extra,
                body: text,
                links: Vec::new(),
                created_at: None,
                updated_at: None,
                verified: false,
            };
            stays(up.project.as_deref(), Some(&old))?;
            upsert(conn, workspace, &up, by, now)
        }
        NoteOp::Progress {
            text,
            issue,
            project: given,
        } => {
            let text = text.trim();
            if text.is_empty() {
                bail!("the progress text is empty");
            }
            let title = truncate(
                text.lines()
                    .next()
                    .unwrap_or_default()
                    .trim_matches(['-', '*', ' ']),
                100,
            );
            let issue = issue.as_deref().map(str::trim).filter(|i| !i.is_empty());
            let mut project = match given.as_deref() {
                Some("") => None,
                Some(p) => Some(p.to_owned()),
                None => project.map(str::to_owned),
            };
            if let Some(issue) = issue {
                let target = seen(issue)?
                    .with_context(|| format!("no note {issue:?} to log progress on"))?;
                if given.is_none() && target.project.is_some() {
                    project = target.project.clone();
                }
            }
            stays(project.as_deref(), None)?;
            let slug = free_slug(conn, workspace, &format!("progress--{}", stamp(now)))?;
            let up = Upsert {
                slug,
                kind: NoteKind::Progress,
                project,
                title,
                summary: None,
                status: Status::Active,
                extra: json!({ "issue": issue }),
                body: text.to_owned(),
                links: Vec::new(),
                created_at: None,
                updated_at: None,
                verified: false,
            };
            upsert(conn, workspace, &up, by, now)
        }
        NoteOp::DocWrite {
            slug,
            title,
            body,
            base_version,
        } => {
            free(slug)?;
            let old = seen(slug)?;
            if let Some(old) = &old {
                if old.kind != NoteKind::Doc {
                    bail!("{slug} is a {}, not a document", old.kind);
                }
                match base_version {
                    Some(v) if *v == old.version => {}
                    Some(v) => bail!(
                        "conflict: {slug} is at version {} (you based the edit on {v}); \
                            re-read it and retry",
                        old.version
                    ),
                    None => bail!(
                        "{slug} exists at version {}; pass base_version to update it",
                        old.version
                    ),
                }
            }
            let title = title
                .clone()
                .or_else(|| old.as_ref().map(|o| o.title.clone()))
                .or_else(|| heading(body))
                .unwrap_or_else(|| slug.clone());
            let up = Upsert {
                slug: slug.clone(),
                kind: NoteKind::Doc,
                project: old
                    .as_ref()
                    .map_or_else(|| project.map(str::to_owned), |o| o.project.clone()),
                title,
                summary: old.as_ref().and_then(|o| o.summary.clone()),
                status: Status::Active,
                extra: old.as_ref().map_or_else(|| json!({}), |o| o.extra.clone()),
                body: body.trim_end().to_owned(),
                links: Vec::new(),
                created_at: None,
                updated_at: None,
                verified: false,
            };
            stays(up.project.as_deref(), old.as_ref())?;
            upsert(conn, workspace, &up, by, now)
        }
    }
}

/// The first `# heading` of a markdown body.
pub fn heading(body: &str) -> Option<String> {
    body.lines()
        .map(str::trim)
        .find_map(|l| l.strip_prefix("# "))
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty())
}

/// `base`, or `base-2`, `base-3`… when taken.
fn free_slug(conn: &Connection, workspace: &str, base: &str) -> Result<String> {
    // NOTE: a project prefix or a `-N` suffix must not push it past MAX_SLUG
    let base = cut_slug(if base.is_empty() { "note" } else { base }, MAX_SLUG - 4);
    if id_of(conn, workspace, base)?.is_none() {
        return Ok(base.to_owned());
    }
    for n in 2..1000 {
        let candidate = format!("{base}-{n}");
        if id_of(conn, workspace, &candidate)?.is_none() {
            return Ok(candidate);
        }
    }
    bail!("too many notes named {base}")
}

/// A note with its links and backlinks resolved; none out of `sight`,
/// and no link to or from a note out of it.
pub fn view(
    conn: &Connection,
    workspace: &str,
    slug: &str,
    sight: &Sight,
) -> Result<Option<NoteView>> {
    let Some(note) = get(conn, workspace, slug)? else {
        return Ok(None);
    };
    if !sight.sees(workspace, note.project.as_deref()) {
        return Ok(None);
    }
    // NOTE: a link to a hidden note is left out, not shown as "no such note yet"
    let links = conn
        .prepare_cached(&format!(
            "SELECT l.slug, l.kind, n.title, n.kind, n.status
                FROM note_links l JOIN notes_named s ON s.id = l.note_id
                LEFT JOIN notes n ON n.workspace_id = s.workspace_id AND n.slug = l.slug
                WHERE s.workspace = :ws AND s.slug = :slug AND (n.id IS NULL OR {SQL_NOTE_SEEN})
                ORDER BY l.pos, l.slug"
        ))?
        .query_map(
            rusqlite::named_params! { ":ws": workspace, ":slug": slug, ":sight": sight.sql() },
            link_ref,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let backlinks = conn
        .prepare_cached(&format!(
            "SELECT n.slug, l.kind, n.title, n.kind, n.status
                FROM note_links l JOIN notes_named n ON n.id = l.note_id
                WHERE n.workspace = :ws AND l.slug = :slug AND {SQL_NOTE_SEEN}
                ORDER BY n.updated_at DESC"
        ))?
        .query_map(
            rusqlite::named_params! { ":ws": workspace, ":slug": slug, ":sight": sight.sql() },
            link_ref,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some(NoteView {
        note,
        links,
        backlinks,
    }))
}

fn link_ref(r: &rusqlite::Row<'_>) -> rusqlite::Result<LinkRef> {
    Ok(LinkRef {
        slug: r.get(0)?,
        kind: r.get(1)?,
        title: r.get(2)?,
        note_kind: r.get(3)?,
        status: r.get(4)?,
    })
}

/// Which notes a list covers.
#[derive(Debug, Clone)]
pub struct Filter<'a> {
    pub kinds: &'a [NoteKind],
    pub statuses: &'a [Status],
    pub project: Option<&'a str>,
    pub limit: usize,
    /// What the one asking does not see.
    pub sight: &'a Sight,
}

/// The notes of `workspace` the filter covers as cards, newest first.
pub fn list(conn: &Connection, workspace: &str, filter: &Filter<'_>) -> Result<Vec<Card>> {
    let kinds = serde_json::to_string(&filter.kinds.iter().map(|k| k.name()).collect::<Vec<_>>())?;
    let statuses =
        serde_json::to_string(&filter.statuses.iter().map(|s| s.name()).collect::<Vec<_>>())?;
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {} FROM notes_named n
            WHERE n.workspace = :ws
            AND (:kinds = '[]' OR n.kind IN (SELECT value FROM json_each(:kinds)))
            AND (:statuses = '[]' OR n.status IN (SELECT value FROM json_each(:statuses)))
            AND (:project IS NULL OR n.project IS :project)
            AND {SQL_NOTE_SEEN}
            ORDER BY n.updated_at DESC LIMIT :limit",
        columns("n")
    ))?;
    let cards = stmt
        .query_map(
            rusqlite::named_params! {
                ":ws": workspace,
                ":kinds": kinds,
                ":statuses": statuses,
                ":project": filter.project,
                ":sight": filter.sight.sql(),
                ":limit": filter.limit as i64,
            },
            |r| Ok(row_note(r)?.card()),
        )?
        .collect::<rusqlite::Result<Vec<Card>>>()?;
    Ok(cards)
}

/// The live notes of a workspace, bodies included: what collectors cache.
pub fn active(conn: &Connection, workspace: &str) -> Result<Vec<Note>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {} FROM notes_named n
                WHERE n.workspace = ?1 AND n.status IN ('active', 'stale')
                ORDER BY n.updated_at DESC",
            columns("n")
        ))?
        .query_map([workspace], row_note)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// A word in FTS5's terms: it, or what begins with it.
fn fts_word(word: &str) -> String {
    format!("\"{word}\"*")
}

/// An FTS5 query for free text: any of its words, so a natural phrase
/// finds notes with some of them and bm25 ranks the ones with more of them
/// first.
fn fts_query(text: &str) -> Option<String> {
    let words: Vec<String> = words(text).into_iter().map(fts_word).collect();
    (!words.is_empty()).then(|| words.join(" OR "))
}

/// Full-text search in a workspace, best first; stale notes rank as they
/// match but say so, retired ones are left out.
pub fn search(
    conn: &Connection,
    workspace: &str,
    query: &Query,
    sight: &Sight,
) -> Result<Vec<Hit>> {
    let limit = query.limit.unwrap_or(10).clamp(1, 50);
    if query.text.as_deref().and_then(fts_query).is_none() {
        let cards = list(
            conn,
            workspace,
            &Filter {
                kinds: &query.kinds,
                statuses: &[Status::Active, Status::Stale],
                project: query.project.as_deref(),
                limit,
                sight,
            },
        )?;
        return Ok(cards
            .into_iter()
            .map(|card| Hit {
                snippet: card.excerpt.clone(),
                card,
                missing: Vec::new(),
            })
            .collect());
    }
    let query = Query {
        limit: Some(limit),
        ..query.clone()
    };
    search_all(
        conn,
        &[workspace.to_owned()],
        &[Status::Active, Status::Stale],
        &query,
        sight,
    )
}

/// Full-text hits over several workspaces and statuses in one ranking, the
/// live notes ahead of the retired ones, each with the words it lacks. The
/// note whose slug was searched for is the first. No searchable word, no
/// hits.
pub fn search_all(
    conn: &Connection,
    workspaces: &[String],
    statuses: &[Status],
    query: &Query,
    sight: &Sight,
) -> Result<Vec<Hit>> {
    let text = query.text.as_deref().unwrap_or_default();
    let Some(match_expr) = fts_query(text) else {
        return Ok(Vec::new());
    };
    let limit = query.limit.unwrap_or(10) as i64;
    let kinds = serde_json::to_string(&query.kinds.iter().map(|k| k.name()).collect::<Vec<_>>())?;
    let statuses = serde_json::to_string(&statuses.iter().map(|s| s.name()).collect::<Vec<_>>())?;
    let sql = format!(
        "SELECT {cols}, snippet(notes_fts, 2, '[', ']', '…', 20), n.id
            FROM notes_fts JOIN notes_named n ON n.id = notes_fts.rowid
            WHERE notes_fts MATCH :q
            AND n.workspace IN (SELECT value FROM json_each(:workspaces))
            AND n.status IN (SELECT value FROM json_each(:statuses))
            AND (:kinds = '[]' OR n.kind IN (SELECT value FROM json_each(:kinds)))
            AND (:project IS NULL OR n.project IS :project)
            AND {seen}
            ORDER BY n.slug = :text DESC, n.status IN ('archived', 'superseded'), bm25(notes_fts, 5.0, 3.0, 1.0, 5.0)
            LIMIT :limit",
        cols = columns("n"),
        seen = SQL_NOTE_SEEN,
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(
        rusqlite::named_params! {
            ":q": match_expr,
            ":text": text.trim(),
            ":workspaces": serde_json::to_string(workspaces)?,
            ":statuses": statuses,
            ":kinds": kinds,
            ":project": query.project,
            ":sight": sight.sql(),
            ":limit": limit,
        },
        |r| {
            Ok((
                row_note(r)?,
                r.get::<_, String>(WIDTH)?,
                r.get::<_, i64>(WIDTH + 1)?,
            ))
        },
    )?;
    let mut hits = Vec::new();
    let mut ids = Vec::new();
    for row in rows {
        let (note, snippet, id) = row?;
        let card = note.card();
        let snippet = if snippet.trim().is_empty() {
            card.excerpt.clone()
        } else {
            snippet.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        hits.push(Hit {
            card,
            snippet,
            missing: Vec::new(),
        });
        ids.push(id);
    }
    let words = words(text);
    // NOTE: of a single word a hit has it, or it were none
    if words.len() > 1 {
        for word in words {
            let having = having(conn, word, &ids)?;
            for (hit, id) in hits.iter_mut().zip(&ids) {
                if !having.contains(id) {
                    hit.missing.push(word.to_owned());
                }
            }
        }
    }
    Ok(hits)
}

/// Which of the notes `ids` have `word`, as the search takes it.
fn having(conn: &Connection, word: &str, ids: &[i64]) -> Result<HashSet<i64>> {
    let mut stmt = conn.prepare_cached(
        "SELECT rowid FROM notes_fts
            WHERE notes_fts MATCH ?1 AND +rowid IN (SELECT value FROM json_each(?2))",
    )?;
    let rows = stmt.query_map(params![fts_word(word), serde_json::to_string(ids)?], |r| {
        r.get(0)
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Counts a recall of the notes `slugs` name.
pub fn recalled(conn: &Connection, workspace: &str, slugs: &[String], now: i64) -> Result<()> {
    let mut stmt = conn.prepare_cached(
        "UPDATE notes SET recalls = recalls + 1, recalled_at = ?3
            WHERE id = (SELECT id FROM notes_named WHERE workspace = ?1 AND slug = ?2)",
    )?;
    for slug in slugs {
        stmt.execute(params![workspace, slug, now])?;
    }
    Ok(())
}

/// Someone else's recent edit of a file, for the PreToolUse injection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct RecentEdit {
    pub session: String,
    pub host: String,
    pub title: Option<String>,
    pub at: i64,
    /// Where the edit was made when not in the very file asked about: the
    /// same file in another checkout of its repository.
    pub elsewhere: Option<String>,
}

/// Other sessions of `workspace` that edited `path` (absolute) in the
/// last day, newest first and one entry per session, from the stored tool
/// events; none out of `sight`. The same file in another checkout of its
/// repository counts too (a worktree, or the base checkout of one),
/// marked by `elsewhere`.
pub fn recent_edits(
    conn: &Connection,
    session: &str,
    path: &str,
    workspace: &str,
    sight: &Sight,
    now: i64,
) -> Result<Vec<RecentEdit>> {
    /// How many sessions are named.
    const MOST: usize = 5;
    let base = worktrees::base_path(path);
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT session, host, title, at, file FROM (
            SELECT x.uuid AS session, x.host, x.title, e.at,
                CASE WHEN substr(e.summary, 1, 1) = '/' THEN e.summary
                    ELSE x.cwd || '/' || e.summary END AS file
                FROM events e JOIN sessions_named x ON x.id = e.session_id
                WHERE e.kind = 'tool' AND e.at > :since AND x.uuid <> :session
                AND x.workspace = :ws AND {SQL_SESSION_SEEN}
                AND e.tool IN ('Edit', 'Write', 'MultiEdit', 'NotebookEdit'))
            WHERE file = :path OR file = :base OR file LIKE '%/.claude/worktrees/%'
            ORDER BY at DESC"
    ))?;
    let rows = stmt.query_map(
        rusqlite::named_params! {
            ":session": session,
            ":since": now - DAY_MS,
            ":path": path,
            ":base": base,
            ":ws": workspace,
            ":sight": sight.sql(),
        },
        |r| {
            Ok((
                RecentEdit {
                    session: r.get(0)?,
                    host: r.get(1)?,
                    title: r.get(2)?,
                    at: r.get(3)?,
                    elsewhere: None,
                },
                r.get::<_, String>(4)?,
            ))
        },
    )?;
    let mut edits: Vec<RecentEdit> = Vec::new();
    for row in rows {
        let (mut edit, file) = row?;
        if worktrees::base_path(&file) != base || edits.iter().any(|e| e.session == edit.session) {
            continue;
        }
        if file != path {
            edit.elsewhere = Some(match worktrees::name_of(&file) {
                Some(name) => format!("the worktree {name}"),
                None => "the base checkout".to_owned(),
            });
        }
        edits.push(edit);
        if edits.len() == MOST {
            break;
        }
    }
    Ok(edits)
}

/// The nightly lifecycle pass: memories unverified for `unverified_days`
/// or not recalled for `unrecalled_days` turn stale (still searchable,
/// no longer injected); notes an active note supersedes retire. Returns
/// what changed as `(workspace, slug, reason)`.
pub fn reflect(
    conn: &Connection,
    now: i64,
    unverified_days: u32,
    unrecalled_days: u32,
) -> Result<Vec<(String, String, String)>> {
    let mut flagged = Vec::new();
    let mut flag = |sql: &str, cutoff: i64, reason: &str| -> Result<()> {
        let rows: Vec<(i64, String, String)> = conn
            .prepare(sql)?
            .query_map([cutoff], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, ws, slug) in rows {
            conn.execute(
                "UPDATE notes SET status = 'stale', stale_reason = ?2
                    WHERE id = ?1 AND status = 'active'",
                params![id, reason],
            )?;
            flagged.push((ws, slug, reason.to_owned()));
        }
        Ok(())
    };
    if unverified_days > 0 {
        flag(
            "SELECT id, workspace, slug FROM notes_named
                WHERE kind = 'memory' AND status = 'active'
                AND COALESCE(verified_at, created_at) < ?1",
            now - i64::from(unverified_days) * DAY_MS,
            &format!("not verified in {unverified_days} days"),
        )?;
    }
    if unrecalled_days > 0 {
        flag(
            "SELECT id, workspace, slug FROM notes_named
                WHERE kind = 'memory' AND status = 'active'
                AND COALESCE(recalled_at, verified_at, created_at) < ?1",
            now - i64::from(unrecalled_days) * DAY_MS,
            &format!("not recalled in {unrecalled_days} days"),
        )?;
    }
    let superseded: Vec<(i64, String, String)> = conn
        .prepare(
            "SELECT n.id, n.workspace, n.slug FROM note_links l
                JOIN notes s ON s.id = l.note_id AND s.status IN ('active', 'stale')
                JOIN notes_named n ON n.workspace_id = s.workspace_id AND n.slug = l.slug
                WHERE l.kind = 'supersedes' AND n.status IN ('active', 'stale')",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, ws, slug) in superseded {
        conn.execute(
            "UPDATE notes SET status = 'superseded', updated_at = ?2, updated_by_id = ?3,
                version = version + 1 WHERE id = ?1",
            params![id, now, Actor::Hub.id(conn, now)?],
        )?;
        flagged.push((ws, slug, "superseded".to_owned()));
    }
    // NOTE: `rank` 1 holds the index against the notes, without it only against itself
    conn.execute_batch("INSERT INTO notes_fts (notes_fts, rank) VALUES ('integrity-check', 1)")
        .or_else(|_| conn.execute_batch("INSERT INTO notes_fts (notes_fts) VALUES ('rebuild')"))?;
    Ok(flagged)
}

/// Markdown with `[[slug]]` links as `note:` URLs, for the panel.
pub fn render_body(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(start) = rest.find("[[") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find("]]") {
            Some(end) if !after[..end].contains('\n') => {
                let inner = &after[..end];
                let (target, label) = match inner.split_once('|') {
                    Some((t, l)) => (t.trim(), l.trim()),
                    None => (inner.trim(), inner.trim()),
                };
                if valid_slug(target) {
                    out.push_str(&format!("[{label}](note:{target})"));
                } else {
                    out.push_str(&rest[start..start + 2 + end + 2]);
                }
                rest = &after[end + 2..];
            }
            _ => {
                out.push_str("[[");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    crate::markdown::render_notes(&out)
}

/// Writes every note as markdown with frontmatter under `dir`:
/// `<workspace>/<kind>/<slug>.md`. Returns how many files it wrote.
pub fn export(conn: &Connection, dir: &Path, reports: Option<&Path>) -> Result<usize> {
    let notes = conn
        .prepare(&format!(
            "SELECT {} FROM notes_named n ORDER BY n.workspace, n.kind, n.slug",
            columns("n")
        ))?
        .query_map([], row_note)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut n = 0;
    for note in &notes {
        let folder = dir.join(&note.workspace).join(note.kind.name());
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join(format!("{}.md", note.slug)), frontmatter(note))?;
        if note.kind == NoteKind::Report
            && let Some(dir) = reports
            && let Some(html) = crate::hub::reports::export_file(dir, &note.workspace, &note.slug)
        {
            std::fs::write(folder.join(format!("{}.html", note.slug)), html)?;
        }
        n += 1;
    }
    Ok(n)
}

/// The note as a markdown file: YAML-ish frontmatter the importer reads
/// back, then the body.
pub fn frontmatter(note: &Note) -> String {
    let mut head = BTreeMap::new();
    head.insert("name", json!(note.slug));
    head.insert("title", json!(note.title));
    head.insert("kind", json!(note.kind.name()));
    head.insert("status", json!(note.status.name()));
    if let Some(p) = &note.project {
        head.insert("project", json!(p));
    }
    if let Some(s) = &note.summary {
        head.insert("description", json!(s));
    }
    head.insert("version", json!(note.version));
    head.insert("created", json!(ymd(note.created_at)));
    head.insert("updated", json!(ymd(note.updated_at)));
    if let Some(v) = note.verified_at {
        head.insert("verified", json!(ymd(v)));
    }
    let mut out = String::from("---\n");
    for (k, v) in head {
        let text = match v {
            Value::String(s) => yaml_string(&s),
            other => other.to_string(),
        };
        out.push_str(&format!("{k}: {text}\n"));
    }
    if note.extra.as_object().is_some_and(|m| !m.is_empty()) {
        out.push_str(&format!("extra: {}\n", note.extra));
    }
    out.push_str("---\n\n");
    out.push_str(&note.body);
    out.push('\n');
    out
}

fn yaml_string(s: &str) -> String {
    if s.is_empty()
        || s.contains([
            '#', ':', '"', '\'', '\n', '[', ']', '{', '}', '|', '>', '&', '*',
        ])
        || s.starts_with([' ', '-', '?', '!', '%', '@', '`'])
        || s.ends_with(' ')
    {
        serde_json::to_string(s).unwrap_or_default()
    } else {
        s.to_owned()
    }
}

#[cfg(test)]
mod tests;
