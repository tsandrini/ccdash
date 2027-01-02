//! Shared settings: what is the same from every device, kept on the hub.
//!
//! A setting has one of three homes. What runs where is the hub's and the
//! collectors' files (`config`); how one screen looks is that browser's;
//! everything else is here. A setting is **defined once** ([`defs`]): its
//! key, what kind of value it holds, its default, at which scopes it can
//! be set, and the words the panel shows for it. Its value lives in one
//! table, and the panel reads and writes it through one API, drawing its
//! control from the definition.
//!
//! A value is set at a **scope**: everywhere, at a workspace, or at a
//! project. The one in effect is the most specific that is set, else the
//! default. A stored value its definition no longer takes (after an
//! upgrade) counts as not set.
//!
//! The definitions also go to the panel as a file
//! (`web/src/lib/api/settings.json`, written by `cargo test api` like the
//! types), so it has the defaults before the hub answers.

use std::{
    collections::{BTreeMap, HashMap},
    sync::LazyLock,
};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    TS,
    actors::{Actor, ActorRecord},
    db::{
        Id, Metadata,
        record::{first, insert},
    },
    hub::{
        projects::{self, ProjectRecord},
        workspaces::{self, WorkspaceRecord},
    },
    nested, record,
    util::now_ms,
    visibility::{self, Sight},
};

pub mod defs;
mod get;

record! {
    /// A setting's value where it is set: at a workspace, at a project, or
    /// everywhere (neither).
    #[derive(Debug, Clone)]
    pub struct SettingRecord in "settings" [id] {
        pub id: Id<SettingRecord>,
        pub key: String,
        pub workspace_id: Option<Id<WorkspaceRecord>>,
        pub project_id: Option<Id<ProjectRecord>>,
        /// As JSON; what the setting's definition does not take counts as
        /// not set.
        pub value: String,
        pub created_at: i64,
        pub updated_at: i64,
        pub updated_by_id: Option<Id<ActorRecord>>,
        pub metadata: Metadata,
    }
}

record! {
    /// A key whose value was taken over from a daemon's file ([`seed`]).
    #[derive(Debug, Clone)]
    pub struct SeededRecord in "settings_seeded" [id] {
        pub id: Id<SeededRecord>,
        pub key: String,
        pub at: i64,
    }
}

/// What a setting is set at, the most general first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "SettingScope")]
#[serde(rename_all = "snake_case")]
pub enum ScopeKind {
    Everywhere,
    Workspace,
    Project,
}

impl ScopeKind {
    fn name(self) -> &'static str {
        match self {
            Self::Everywhere => "everywhere",
            Self::Workspace => "workspace",
            Self::Project => "project",
        }
    }
}

/// The workspace or the project a row of `settings` is at; neither for
/// everywhere.
type Place = (Option<Id<WorkspaceRecord>>, Option<Id<ProjectRecord>>);

/// One place a setting is set at: everywhere, a workspace, or a project
/// of a workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub kind: ScopeKind,
    /// Nothing, the workspace's name, or `<workspace>/<project>`.
    id: String,
}

impl Scope {
    pub fn everywhere() -> Self {
        Self {
            kind: ScopeKind::Everywhere,
            id: String::new(),
        }
    }

    pub fn workspace(workspace: &str) -> Self {
        Self {
            kind: ScopeKind::Workspace,
            id: workspace.to_owned(),
        }
    }

    pub fn project(workspace: &str, project: &str) -> Self {
        Self {
            kind: ScopeKind::Project,
            id: format!("{workspace}/{project}"),
        }
    }

    /// The scope the API names: neither name is everywhere, a workspace
    /// alone is that workspace, both are the project.
    ///
    /// # Errors
    ///
    /// A project without its workspace, an empty name, or one with a `/`
    /// (a workspace and a project are each one directory's name).
    pub fn of(workspace: Option<&str>, project: Option<&str>) -> Result<Self, String> {
        if [workspace, project]
            .iter()
            .flatten()
            .any(|n| n.contains('/'))
        {
            return Err("a workspace or project is named without a /".into());
        }
        match (workspace, project) {
            (None, None) => Ok(Self::everywhere()),
            (Some(""), _) | (_, Some("")) => Err("a workspace or project has a name".into()),
            (Some(ws), None) => Ok(Self::workspace(ws)),
            (Some(ws), Some(project)) => Ok(Self::project(ws, project)),
            (None, Some(_)) => Err("a project is named with its workspace".into()),
        }
    }

    /// Where a session's settings are looked for: its project when it has
    /// one, else its workspace, else everywhere.
    pub fn of_session(workspace: Option<&str>, project: Option<&str>) -> Self {
        match (workspace, project) {
            (Some(workspace), Some(project)) => Self::project(workspace, project),
            (Some(workspace), None) => Self::workspace(workspace),
            (None, _) => Self::everywhere(),
        }
    }

    /// The workspace and the project this scope names.
    fn names(&self) -> (Option<&str>, Option<&str>) {
        match self.kind {
            ScopeKind::Everywhere => (None, None),
            ScopeKind::Workspace => (Some(&self.id), None),
            ScopeKind::Project => match self.id.split_once('/') {
                Some((workspace, project)) => (Some(workspace), Some(project)),
                None => (Some(&self.id), None),
            },
        }
    }

    /// The rows this scope stands for; none where nothing is kept under its
    /// names, so nothing is set there.
    fn place(&self, conn: &Connection) -> Result<Option<Place>> {
        Ok(match self.names() {
            (Some(workspace), Some(project)) => {
                projects::id_of(conn, workspace, project)?.map(|id| (None, Some(id)))
            }
            (Some(workspace), None) => {
                workspaces::id_of(conn, workspace)?.map(|id| (Some(id), None))
            }
            (None, _) => Some((None, None)),
        })
    }

    /// Whether `other` is narrower than this one and inside it.
    fn holds(&self, other: &Scope) -> bool {
        match (self.kind, other.kind) {
            (ScopeKind::Everywhere, kind) => kind != ScopeKind::Everywhere,
            (ScopeKind::Workspace, ScopeKind::Project) => other.names().0 == Some(self.id.as_str()),
            _ => false,
        }
    }

    /// Where a value is looked for, the most specific first.
    fn chain(&self) -> Vec<Scope> {
        let mut chain = vec![self.clone()];
        if self.kind == ScopeKind::Project
            && let Some((workspace, _)) = self.id.split_once('/')
        {
            chain.push(Self::workspace(workspace));
        }
        if self.kind != ScopeKind::Everywhere {
            chain.push(Self::everywhere());
        }
        chain
    }
}

/// One of a choice's values, with what the panel calls it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "SettingChoice")]
pub struct Choice {
    /// A text or a number.
    #[ts(type = "string | number")]
    pub value: Value,
    pub label: String,
}

/// What kind of value a setting holds: how it is checked here and which
/// control the panel draws for it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "SettingKind")]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kind {
    /// On or off.
    Switch,
    /// A whole number from `min` to `max`.
    Number {
        #[ts(type = "number")]
        min: i64,
        #[ts(type = "number")]
        max: i64,
        /// What it counts, for the panel ("seconds").
        unit: String,
    },
    /// One of a few values.
    Choice { options: Vec<Choice> },
    /// A text of at most `max` characters; `code` is set in a fixed-width
    /// font, `multiline` may have line breaks.
    Text {
        max: usize,
        multiline: bool,
        code: bool,
    },
    /// Short texts in an order: at most `max_items`, each of at most `max`
    /// characters. Empty ones are dropped.
    List { max_items: usize, max: usize },
    /// A value with a shape and an editor of its own, named for the panel;
    /// its definition's own check says what it takes.
    Custom { editor: String },
}

/// A setting, defined once: [`defs`] lists them all.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "SettingDefinition")]
pub struct Definition {
    /// Dotted, the group first: `composer.vim`.
    pub key: &'static str,
    /// The group the panel shows it in.
    pub section: &'static str,
    pub label: &'static str,
    /// A sentence under the label; may be empty.
    pub help: &'static str,
    pub kind: Kind,
    #[ts(type = "unknown")]
    pub default: Value,
    /// Where it can be set.
    pub scopes: &'static [ScopeKind],
    /// What the kind alone cannot check; it may tidy the value.
    #[serde(skip)]
    #[ts(skip)]
    pub check: Option<fn(Value) -> Result<Value, String>>,
    /// Its value is a list of workspace names: a token limited to some
    /// workspaces reads it without the others, and does not write it (the
    /// panel shows it read-only to such a token).
    pub workspaces: bool,
    /// Its value is a list of projects, each `<workspace>/<project>`: it is
    /// read without those out of sight ([`Definition::in_sight`]), a write
    /// keeps them ([`with_unseen`]), and a renamed one keeps its place.
    #[serde(skip)]
    #[ts(skip)]
    pub projects: bool,
}

/// The workspace and the project an entry of a list of projects names.
fn project_in(entry: &Value) -> Option<(&str, &str)> {
    entry
        .as_str()?
        .split_once('/')
        .filter(|(workspace, project)| {
            !workspace.is_empty() && !project.is_empty() && !project.contains('/')
        })
}

impl Definition {
    /// `value` as this setting takes it, tidied (a list without its empty
    /// entries).
    ///
    /// # Errors
    ///
    /// In words for the panel: what the value should have been.
    pub fn take(&self, value: Value) -> Result<Value, String> {
        let key = self.key;
        let value = match (&self.kind, value) {
            (Kind::Switch, value @ Value::Bool(_)) => value,
            (Kind::Switch, _) => return Err(format!("{key} is on or off.")),
            (Kind::Number { min, max, .. }, value) => match value.as_i64() {
                Some(n) if (*min..=*max).contains(&n) => value,
                _ => return Err(format!("{key} is a whole number from {min} to {max}.")),
            },
            (Kind::Choice { options }, value) => {
                if !options.iter().any(|option| option.value == value) {
                    let known: Vec<String> = options
                        .iter()
                        .map(|option| option.value.to_string())
                        .collect();
                    return Err(format!("{key} is one of {}.", known.join(", ")));
                }
                value
            }
            (Kind::Text { max, multiline, .. }, Value::String(text)) => {
                if text.chars().count() > *max {
                    return Err(format!("{key} is at most {max} characters."));
                }
                if !multiline && text.contains('\n') {
                    return Err(format!("{key} is one line."));
                }
                Value::String(text)
            }
            (Kind::Text { .. }, _) => return Err(format!("{key} is a text.")),
            (Kind::List { max_items, max }, Value::Array(items)) => {
                let mut kept = Vec::new();
                for item in items {
                    let Value::String(text) = item else {
                        return Err(format!("{key} is a list of texts."));
                    };
                    let text = text.trim();
                    if text.chars().count() > *max {
                        return Err(format!("An entry of {key} is at most {max} characters."));
                    }
                    if !text.is_empty() {
                        kept.push(Value::String(text.to_owned()));
                    }
                }
                if kept.len() > *max_items {
                    return Err(format!("{key} has at most {max_items} entries."));
                }
                Value::Array(kept)
            }
            (Kind::List { .. }, _) => return Err(format!("{key} is a list of texts.")),
            (Kind::Custom { .. }, value) => value,
        };
        match self.check {
            Some(check) => check(value),
            None => Ok(value),
        }
    }
}

impl Definition {
    /// Leaves the projects `sight` does not see out of a list of projects;
    /// any other value stays as it is.
    pub fn in_sight(&self, value: &mut Value, sight: &Sight) {
        if let (true, Value::Array(entries)) = (self.projects, value) {
            entries.retain(|entry| {
                project_in(entry).is_some_and(|(ws, project)| sight.sees(ws, Some(project)))
            });
        }
    }
}

/// `value` as a viewer writes it, with what it was not shown: a list of
/// projects keeps those out of its sight, after the ones it gives. Any
/// other value stays as it is.
pub fn with_unseen(
    conn: &Connection,
    key: &str,
    scope: &Scope,
    mut value: Value,
    sight: &Sight,
) -> Result<Value> {
    let Some(def) = definition(key).filter(|def| def.projects) else {
        return Ok(value);
    };
    if let (Value::Array(entries), Value::Array(had)) = (&mut value, held(conn, def, scope)?.value)
    {
        entries.extend(had.into_iter().filter(|entry| {
            project_in(entry).is_some_and(|(ws, project)| !sight.sees(ws, Some(project)))
        }));
    }
    Ok(value)
}

/// Goes through every list of projects and writes the ones `change`
/// changed: it gives an entry's new name, or none to take it out.
fn each_project_list(
    conn: &Connection,
    change: impl Fn(&str, &str) -> Option<String>,
) -> Result<()> {
    for def in definitions().filter(|def| def.projects) {
        let rows: Vec<(i64, String)> = conn
            .prepare("SELECT id, value FROM settings WHERE key = ?1")?
            .query_map([def.key], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, text) in rows {
            let Ok(had) = serde_json::from_str::<Vec<Value>>(&text) else {
                continue;
            };
            let now: Vec<Value> = had
                .iter()
                .filter_map(|entry| {
                    let (ws, project) = project_in(entry)?;
                    change(ws, project).map(Value::String)
                })
                .collect();
            if now != had {
                conn.execute(
                    "UPDATE settings SET value = ?2 WHERE id = ?1",
                    params![id, serde_json::to_string(&now)?],
                )?;
            }
        }
    }
    Ok(())
}

/// A renamed project keeps its place in the lists of projects.
pub fn rename_project(conn: &Connection, workspace: &str, from: &str, to: &str) -> Result<()> {
    each_project_list(conn, |ws, project| {
        let name = if (ws, project) == (workspace, from) {
            to
        } else {
            project
        };
        // NOTE: what was under the new name before is gone: its place too
        ((ws, project) != (workspace, to)).then(|| format!("{ws}/{name}"))
    })
}

/// A deleted workspace's projects leave the lists of projects.
pub fn forget_workspace(conn: &Connection, workspace: &str) -> Result<()> {
    each_project_list(conn, |ws, project| {
        (ws != workspace).then(|| format!("{ws}/{project}"))
    })
}

static ALL: LazyLock<Vec<Definition>> = LazyLock::new(defs::all);
static BY_KEY: LazyLock<BTreeMap<&'static str, &'static Definition>> = LazyLock::new(|| {
    let mut by_key = BTreeMap::new();
    for def in ALL.iter() {
        let key = def.key;
        assert!(
            by_key.insert(key, def).is_none(),
            "the setting {key} is defined twice"
        );
    }
    by_key
});

/// Every definition, in the order [`defs`] lists them.
pub fn definitions() -> impl Iterator<Item = &'static Definition> {
    ALL.iter()
}

/// The definition of `key`.
pub fn definition(key: &str) -> Option<&'static Definition> {
    BY_KEY.get(key).copied()
}

/// A setting's value in effect at a scope, for the panel.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "SettingHeld")]
pub struct Held {
    #[ts(type = "unknown")]
    pub value: Value,
    /// Where it is set; none when it is the default.
    pub from: Option<ScopeKind>,
    #[ts(type = "number | null")]
    pub updated_at: Option<i64>,
    /// The device that set it, by its label; none for the default, and for
    /// the hub's own token.
    pub updated_by: Option<String>,
}

/// A value a setting is given at a narrower place than the one asked
/// about: a workspace's own, or a project's.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "SettingLower")]
pub struct Lower {
    pub workspace: String,
    /// None for the workspace's own value.
    pub project: Option<String>,
    #[ts(type = "unknown")]
    pub value: Value,
}

/// Every setting's value in effect at one scope.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Settings {
    pub values: BTreeMap<String, Held>,
    /// By key: where inside this scope the setting is given a value of its
    /// own, a workspace before its projects. Only keys that have any.
    pub lower: BTreeMap<String, Vec<Lower>>,
}

/// Every stored row a definition still takes, at the scope it is set at.
fn rows(conn: &Connection) -> Result<Vec<(Scope, &'static Definition, Value)>> {
    let mut found = Vec::new();
    let mut query = conn.prepare_cached(
        "SELECT w.identifier, p.name, s.key, s.value FROM settings s
            LEFT JOIN projects p ON p.id = s.project_id
            LEFT JOIN workspaces w ON w.id = coalesce(s.workspace_id, p.workspace_id)
            ORDER BY w.identifier, p.name",
    )?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let (workspace, project): (Option<String>, Option<String>) = (row.get(0)?, row.get(1)?);
        let (key, text): (String, String) = (row.get(2)?, row.get(3)?);
        // NOTE: a key from a version that knew more
        let Some(def) = definition(&key) else {
            continue;
        };
        let scope = Scope::of_session(workspace.as_deref(), project.as_deref());
        let value = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|value| def.take(value).ok());
        if let (true, Some(value)) = (def.scopes.contains(&scope.kind), value) {
            found.push((scope, def, value));
        }
    }
    Ok(found)
}

/// What is stored for `key` at exactly `scope`, when its definition still
/// takes it.
fn stored(conn: &Connection, def: &Definition, scope: &Scope) -> Result<Option<Held>> {
    let Some((workspace, project)) = scope.place(conn)? else {
        return Ok(None);
    };
    let row = conn
        .prepare_cached(
            "SELECT s.value, s.updated_at, t.label FROM settings s
                LEFT JOIN actors a ON a.id = s.updated_by_id LEFT JOIN tokens t ON t.id = a.token_id
                WHERE s.key = ?1 AND s.workspace_id IS ?2 AND s.project_id IS ?3",
        )?
        .query_row(params![def.key, workspace, project], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .optional()?;
    let Some((text, updated_at, updated_by)) = row else {
        return Ok(None);
    };
    // NOTE: a value from before an upgrade that the definition no longer takes is not set
    let value = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|value| def.take(value).ok());
    Ok(value.map(|value| Held {
        value,
        from: Some(scope.kind),
        updated_at: Some(updated_at),
        updated_by,
    }))
}

/// The value of `def` in effect at `scope`: the most specific one set,
/// else the default.
pub fn held(conn: &Connection, def: &Definition, scope: &Scope) -> Result<Held> {
    for at in scope.chain() {
        if !def.scopes.contains(&at.kind) {
            continue;
        }
        if let Some(held) = stored(conn, def, &at)? {
            return Ok(held);
        }
    }
    Ok(Held {
        value: def.default.clone(),
        from: None,
        updated_at: None,
        updated_by: None,
    })
}

/// Every setting in effect at `scope`, and where inside it a setting is
/// given a value of its own.
pub fn all(conn: &Connection, scope: &Scope) -> Result<Settings> {
    let mut values = BTreeMap::new();
    for def in definitions() {
        values.insert(def.key.to_owned(), held(conn, def, scope)?);
    }
    let mut lower: BTreeMap<String, Vec<Lower>> = BTreeMap::new();
    for (at, def, value) in rows(conn)? {
        if let (true, (Some(workspace), project)) = (scope.holds(&at), at.names()) {
            lower.entry(def.key.to_owned()).or_default().push(Lower {
                workspace: workspace.to_owned(),
                project: project.map(str::to_owned),
                value,
            });
        }
    }
    for list in lower.values_mut() {
        list.sort_by(|a, b| (&a.workspace, &a.project).cmp(&(&b.workspace, &b.project)));
    }
    Ok(Settings { values, lower })
}

/// The settings in effect, read once: every value that is set, for what
/// the hub's own code asks while it works, without a query per session.
/// The hub's core loads one at its start and whenever a setting changed.
#[derive(Debug, Default)]
pub struct Effective {
    set: HashMap<(ScopeKind, String, &'static str), Value>,
}

impl Effective {
    pub fn load(conn: &Connection) -> Result<Self> {
        let set = rows(conn)?
            .into_iter()
            .map(|(scope, def, value)| ((scope.kind, scope.id, def.key), value))
            .collect();
        Ok(Self { set })
    }

    /// The projects the settings mark private.
    pub fn private(&self) -> crate::visibility::Private {
        crate::visibility::Private::from_pairs(self.projects_with(crate::visibility::SETTING))
    }

    /// The `(workspace, project)` of every project where the switch `key`
    /// is set on: a setting only a project takes, read as a list.
    pub fn projects_with(&self, key: &str) -> Vec<(String, String)> {
        let mut list: Vec<(String, String)> = self
            .set
            .iter()
            .filter(|((kind, _, k), value)| {
                *kind == ScopeKind::Project && *k == key && value.as_bool() == Some(true)
            })
            .filter_map(|((_, id, _), _)| {
                id.split_once('/')
                    .map(|(ws, p)| (ws.to_owned(), p.to_owned()))
            })
            .collect();
        list.sort();
        list
    }

    /// Every workspace and project the switch `key` is given a value of its
    /// own at: `(workspace, project or the whole workspace, value)`.
    pub fn places_of(&self, key: &str) -> Vec<(String, Option<String>, bool)> {
        let mut list: Vec<(String, Option<String>, bool)> = self
            .set
            .iter()
            .filter(|((_, _, k), _)| *k == key)
            .filter_map(|((kind, id, _), value)| {
                let on = value.as_bool()?;
                match kind {
                    ScopeKind::Everywhere => None,
                    ScopeKind::Workspace => Some((id.clone(), None, on)),
                    ScopeKind::Project => id
                        .split_once('/')
                        .map(|(ws, p)| (ws.to_owned(), Some(p.to_owned()), on)),
                }
            })
            .collect();
        list.sort();
        list
    }

    /// The given values and nothing else, for tests of what reads one.
    #[cfg(any(test, feature = "testing"))]
    pub fn of(values: &[(&str, Scope, Value)]) -> Self {
        let set = values
            .iter()
            .map(|(key, scope, value)| {
                let def = definition(key).unwrap_or_else(|| panic!("no setting {key}"));
                ((scope.kind, scope.id.clone(), def.key), value.clone())
            })
            .collect();
        Self { set }
    }
}

/// Takes the value a daemon's file had for `key` over, once: a setting
/// that moved out of the file keeps what the owner had set there. Only
/// the first call for a key looks at the value at all, so a later change
/// in the panel, or a reset there, is never undone by the file.
///
/// Returns whether the value was written.
pub fn seed(conn: &Connection, key: &str, value: Value, now: i64) -> Result<bool> {
    let def = definition(key).unwrap_or_else(|| panic!("no setting {key}"));
    if first::<SeededRecord>(conn, "WHERE key = ?1", [key])?.is_some() {
        return Ok(false);
    }
    let seeded = SeededRecord {
        id: Id::NEW,
        key: key.to_owned(),
        at: now,
    };
    insert(conn, &seeded)?;
    if value == def.default || stored(conn, def, &Scope::everywhere())?.is_some() {
        return Ok(false);
    }
    let Ok(value) = def.take(value) else {
        return Ok(false);
    };
    write(conn, key, (None, None), &value, &Actor::Hub, now)?;
    Ok(true)
}

/// The preferences that were keys of the hub's file (`[notify]`,
/// `[knowledge]`, `[attachments]`) and are shared settings now: what the file says is taken
/// over once (`seed`).
///
/// Returns the keys whose value was taken over.
pub fn seed_from_file(
    conn: &Connection,
    notify: &crate::config::Notify,
    knowledge: &crate::config::Knowledge,
    attachments: &crate::config::HubAttachments,
    now: i64,
) -> Result<Vec<&'static str>> {
    use serde_json::json;
    let from_file: [(&'static str, Value); 12] = [
        ("notify.permissions", json!(notify.permissions)),
        ("notify.questions", json!(notify.questions)),
        ("notify.plans", json!(notify.plans)),
        ("notify.turns", json!(notify.turns)),
        ("notify.delay_secs", json!(notify.delay_secs)),
        (
            "notify.focused_delay_secs",
            json!(notify.focused_delay_secs),
        ),
        ("notify.workspaces", json!(notify.workspaces)),
        (
            "knowledge.stale_unverified_days",
            json!(knowledge.stale_unverified_days),
        ),
        (
            "knowledge.stale_unrecalled_days",
            json!(knowledge.stale_unrecalled_days),
        ),
        ("knowledge.worktrees", json!(knowledge.worktrees)),
        ("knowledge.reflect", json!(knowledge.reflect)),
        ("attachments.keep_days", json!(attachments.retention_days)),
    ];
    let mut taken = Vec::new();
    for (key, value) in from_file {
        if seed(conn, key, value, now)? {
            taken.push(key);
        }
    }
    Ok(taken)
}

/// Why a write is refused, for the API's status.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// No such setting.
    Unknown(String),
    /// Not a value it takes, or not a scope it is set at.
    Invalid(String),
}

fn write(
    conn: &Connection,
    key: &str,
    (workspace_id, project_id): Place,
    value: &Value,
    by: &Actor,
    now: i64,
) -> Result<()> {
    let known: Option<Id<SettingRecord>> = conn
        .prepare_cached(
            "SELECT id FROM settings WHERE key = ?1 AND workspace_id IS ?2 AND project_id IS ?3",
        )?
        .query_row(params![key, workspace_id, project_id], |r| r.get(0))
        .optional()?;
    let by = by.id(conn, now)?;
    if let Some(id) = known {
        conn.execute(
            "UPDATE settings SET value = ?2, updated_at = ?3, updated_by_id = ?4 WHERE id = ?1",
            params![id, value.to_string(), now, by],
        )?;
        return Ok(());
    }
    let setting = SettingRecord {
        id: Id::NEW,
        key: key.to_owned(),
        workspace_id,
        project_id,
        value: value.to_string(),
        created_at: now,
        updated_at: now,
        updated_by_id: Some(by),
        metadata: Metadata::default(),
    };
    insert(conn, &setting)?;
    Ok(())
}

fn writable(key: &str, scope: &Scope) -> Result<&'static Definition, Refused> {
    let def = definition(key).ok_or_else(|| Refused::Unknown(format!("no setting {key}")))?;
    if !def.scopes.contains(&scope.kind) {
        return Err(Refused::Invalid(format!(
            "{key} is not set at a {}",
            scope.kind.name()
        )));
    }
    Ok(def)
}

/// Sets `key` at `scope` and gives what is in effect there then. A name
/// that is no project yet is held for the value ([`projects::reserve`]).
///
/// # Errors
///
/// A database error; inside, why the write is refused.
pub fn set(
    conn: &Connection,
    key: &str,
    scope: &Scope,
    value: Value,
    by: &Actor,
    now: i64,
) -> Result<Result<Held, Refused>> {
    let def = match writable(key, scope) {
        Ok(def) => def,
        Err(refused) => return Ok(Err(refused)),
    };
    let value = match def.take(value) {
        Ok(value) => value,
        Err(why) => return Ok(Err(Refused::Invalid(why))),
    };
    let tx = nested::begin(conn)?;
    let place = match scope.names() {
        (Some(workspace), Some(project)) => {
            (None, Some(projects::reserve(&tx, workspace, project, now)?))
        }
        (Some(workspace), None) => (Some(workspaces::reserve(&tx, workspace, now)?), None),
        (None, _) => (None, None),
    };
    write(&tx, key, place, &value, by, now)?;
    let held = held(&tx, def, scope)?;
    tx.commit()?;
    Ok(Ok(held))
}

/// Takes the value of `key` at `scope` away, so the next one up or the
/// default is in effect, and gives that.
///
/// # Errors
///
/// A database error; inside, why it is refused.
pub fn unset(conn: &Connection, key: &str, scope: &Scope) -> Result<Result<Held, Refused>> {
    let def = match writable(key, scope) {
        Ok(def) => def,
        Err(refused) => return Ok(Err(refused)),
    };
    if let Some((workspace, project)) = scope.place(conn)? {
        conn.execute(
            "DELETE FROM settings WHERE key = ?1 AND workspace_id IS ?2 AND project_id IS ?3",
            params![key, workspace, project],
        )?;
        if let Some(project) = project {
            projects::release(conn, project, now_ms())?;
        }
    }
    Ok(Ok(held(conn, def, scope)?))
}

/// Takes every value of its own away from a project that is removed, but
/// for its private mark: its name and its archived notes stay out of sight,
/// and it comes back private.
pub fn clear_project(conn: &Connection, workspace: &str, project: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM settings WHERE project_id = ?1 AND key <> ?2",
        params![
            projects::id_of(conn, workspace, project)?,
            visibility::SETTING
        ],
    )?;
    Ok(())
}

/// The definitions as the panel is given them, in a file (indented with
/// tabs, as the panel's files are).
#[cfg(any(test, feature = "testing"))]
pub fn definitions_json() -> String {
    let all: Vec<&Definition> = definitions().collect();
    let mut out = Vec::new();
    let tabs = serde_json::ser::PrettyFormatter::with_indent(b"\t");
    let mut json = serde_json::Serializer::with_formatter(&mut out, tabs);
    serde_json::json!({ "definitions": all })
        .serialize(&mut json)
        .expect("definitions are plain data");
    out.push(b'\n');
    String::from_utf8(out).expect("JSON is UTF-8")
}

#[cfg(test)]
mod tests;
