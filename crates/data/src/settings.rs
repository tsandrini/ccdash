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
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::TS;

pub mod defs;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS settings (
    scope TEXT NOT NULL,
    scope_id TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    updated_by INTEGER,
    PRIMARY KEY (scope, scope_id, key)
) WITHOUT ROWID;
";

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

    fn named(name: &str) -> Option<Self> {
        [Self::Everywhere, Self::Workspace, Self::Project]
            .into_iter()
            .find(|kind| kind.name() == name)
    }
}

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
    /// The device that set it, by its label; none for the default, for the
    /// hub's own token and for a device that is gone.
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
    let mut query =
        conn.prepare_cached("SELECT scope, scope_id, key, value FROM settings ORDER BY scope_id")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let (scope, id, key, text): (String, String, String, String) =
            (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
        // NOTE: other rows are markers (`seeded`) or from a version that knew more
        let (Some(kind), Some(def)) = (ScopeKind::named(&scope), definition(&key)) else {
            continue;
        };
        let value = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|value| def.take(value).ok());
        if let (true, Some(value)) = (def.scopes.contains(&kind), value) {
            found.push((Scope { kind, id }, def, value));
        }
    }
    Ok(found)
}

/// What is stored for `key` at exactly `scope`, when its definition still
/// takes it.
fn stored(conn: &Connection, def: &Definition, scope: &Scope) -> Result<Option<Held>> {
    let row = conn
        .prepare_cached(
            "SELECT s.value, s.updated_at, t.label FROM settings s
                LEFT JOIN ui_tokens t ON t.id = s.updated_by
                WHERE s.scope = ?1 AND s.scope_id = ?2 AND s.key = ?3",
        )?
        .query_row(params![scope.kind.name(), scope.id, def.key], |row| {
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

    /// The value of `key` in effect at `scope`: the most specific one set
    /// that reads as a `T`, else the default.
    ///
    /// # Panics
    ///
    /// When `key` is no setting or its default is no `T`: mistakes in the
    /// code, which the tests of the readers catch.
    pub fn get<T: DeserializeOwned>(&self, key: &str, scope: &Scope) -> T {
        let def = definition(key).unwrap_or_else(|| panic!("no setting {key}"));
        scope
            .chain()
            .into_iter()
            .filter(|at| def.scopes.contains(&at.kind))
            .find_map(|at| self.set.get(&(at.kind, at.id, def.key)))
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_else(|| {
                serde_json::from_value(def.default.clone())
                    .unwrap_or_else(|e| panic!("the default of {key} is not what is read: {e}"))
            })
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
    let first = conn.execute(
        "INSERT OR IGNORE INTO settings (scope, scope_id, key, value, updated_at)
            VALUES ('seeded', '', ?1, 'true', ?2)",
        params![key, now],
    )? == 1;
    let everywhere = Scope::everywhere();
    if !first || value == def.default || stored(conn, def, &everywhere)?.is_some() {
        return Ok(false);
    }
    let Ok(value) = def.take(value) else {
        return Ok(false);
    };
    conn.execute(
        "INSERT INTO settings (scope, scope_id, key, value, updated_at) VALUES ('everywhere', '', ?1, ?2, ?3)",
        params![key, value.to_string(), now],
    )?;
    Ok(true)
}

/// The preferences that were keys of the hub's file (`[notify]`,
/// `[knowledge]`) and are shared settings now: what the file says is taken
/// over once (`seed`).
///
/// Returns the keys whose value was taken over.
pub fn seed_from_file(
    conn: &Connection,
    notify: &crate::config::Notify,
    knowledge: &crate::config::Knowledge,
    now: i64,
) -> Result<Vec<&'static str>> {
    use serde_json::json;
    let from_file: [(&'static str, Value); 11] = [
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

/// Sets `key` at `scope` and gives what is in effect there then.
///
/// # Errors
///
/// A database error; inside, why the write is refused.
pub fn set(
    conn: &Connection,
    key: &str,
    scope: &Scope,
    value: Value,
    by: Option<i64>,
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
    conn.execute(
        "INSERT INTO settings (scope, scope_id, key, value, updated_at, updated_by)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT (scope, scope_id, key) DO UPDATE SET
                value = excluded.value, updated_at = excluded.updated_at,
                updated_by = excluded.updated_by",
        params![scope.kind.name(), scope.id, key, value.to_string(), now, by],
    )?;
    Ok(Ok(held(conn, def, scope)?))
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
    conn.execute(
        "DELETE FROM settings WHERE scope = ?1 AND scope_id = ?2 AND key = ?3",
        params![scope.kind.name(), scope.id, key],
    )?;
    Ok(Ok(held(conn, def, scope)?))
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
mod tests {
    use serde_json::json;

    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute_batch(crate::tokens::SCHEMA).unwrap();
        conn
    }

    fn def(kind: Kind, default: Value, scopes: &'static [ScopeKind]) -> Definition {
        Definition {
            key: "test.key",
            section: "test",
            label: "A test",
            help: "",
            kind,
            default,
            scopes,
            check: None,
            workspaces: false,
        }
    }

    const ALL_SCOPES: &[ScopeKind] = &[
        ScopeKind::Everywhere,
        ScopeKind::Workspace,
        ScopeKind::Project,
    ];

    #[test]
    fn every_definition_is_sound() {
        let mut keys = Vec::new();
        for def in definitions() {
            let key = def.key;
            let section = key.split_once('.').map(|(group, _)| group);
            assert_eq!(section, Some(def.section), "{key}: named for its section");
            assert!(!def.label.is_empty() && !def.scopes.is_empty(), "{key}");
            assert!(!def.label.ends_with('.'), "{key}: a label is no sentence");
            assert_eq!(
                def.take(def.default.clone()).as_ref(),
                Ok(&def.default),
                "{key}: its default is a value it takes, as it is"
            );
            if matches!(def.kind, Kind::Custom { .. }) {
                assert!(def.check.is_some(), "{key}: a custom value has a check");
            }
            keys.push(key);
        }
        assert!(definition("composer.vim").is_some() && definition("no.such").is_none());
        assert_eq!(keys[0], "composer.vim", "in the order they are written");
        let json = definitions_json();
        assert!(json.ends_with("}\n") && json.find("composer.vim") < json.find("attachments.edge"));
    }

    #[test]
    fn a_value_is_checked_by_its_kind() {
        let switch = def(Kind::Switch, json!(true), ALL_SCOPES);
        assert_eq!(switch.take(json!(false)), Ok(json!(false)));
        assert!(switch.take(json!("on")).unwrap_err().contains("on or off"));

        let options = vec![
            Choice {
                value: json!("auto"),
                label: "Auto".into(),
            },
            Choice {
                value: json!(2576),
                label: "Large".into(),
            },
        ];
        let choice = def(Kind::Choice { options }, json!("auto"), ALL_SCOPES);
        assert_eq!(choice.take(json!(2576)), Ok(json!(2576)));
        let refused = choice.take(json!("on")).unwrap_err();
        assert_eq!(refused, "test.key is one of \"auto\", 2576.");

        let line = Kind::Text {
            max: 5,
            multiline: false,
            code: false,
        };
        let text = def(line, json!(""), ALL_SCOPES);
        assert_eq!(text.take(json!("žluť!")), Ok(json!("žluť!")));
        assert!(
            text.take(json!("too long"))
                .unwrap_err()
                .contains("at most 5")
        );
        assert!(text.take(json!("a\nb")).unwrap_err().contains("one line"));
        assert!(text.take(json!(1)).is_err());

        let short = Kind::List {
            max_items: 2,
            max: 4,
        };
        let list = def(short, json!([]), ALL_SCOPES);
        assert_eq!(
            list.take(json!([" yes ", "", "no"])),
            Ok(json!(["yes", "no"]))
        );
        let many = list.take(json!(["a", "b", "c"])).unwrap_err();
        assert!(many.contains("at most 2"), "{many}");
        assert!(list.take(json!(["longer"])).is_err());
        assert!(list.take(json!([1])).is_err() && list.take(json!("a")).is_err());

        let editor = Kind::Custom { editor: "x".into() };
        let mut custom = def(editor, json!(null), ALL_SCOPES);
        custom.check = Some(|value| {
            if value.is_null() {
                Ok(value)
            } else {
                Err("not that".into())
            }
        });
        assert_eq!(custom.take(json!(1)), Err("not that".into()));
    }

    #[test]
    fn the_most_specific_value_set_is_in_effect() {
        let conn = db();
        let setting = def(Kind::Switch, json!(true), ALL_SCOPES);
        let (everywhere, ws, project) = (
            Scope::everywhere(),
            Scope::workspace("w"),
            Scope::project("w", "app"),
        );
        let put = |scope: &Scope, value: bool| {
            conn.execute(
                "INSERT OR REPLACE INTO settings VALUES (?1, ?2, 'test.key', ?3, 7, NULL)",
                params![scope.kind.name(), scope.id, value.to_string()],
            )
            .unwrap();
        };
        let at = |scope: &Scope| {
            let held = held(&conn, &setting, scope).unwrap();
            (held.value, held.from)
        };
        assert_eq!(at(&project), (json!(true), None), "the default");
        put(&everywhere, false);
        assert_eq!(at(&project), (json!(false), Some(ScopeKind::Everywhere)));
        put(&ws, true);
        assert_eq!(at(&project), (json!(true), Some(ScopeKind::Workspace)));
        let other = Scope::project("other", "app");
        assert_eq!(at(&other).1, Some(ScopeKind::Everywhere));
        put(&project, false);
        assert_eq!(at(&project), (json!(false), Some(ScopeKind::Project)));
        assert_eq!(at(&ws), (json!(true), Some(ScopeKind::Workspace)));
        assert_eq!(at(&everywhere), (json!(false), Some(ScopeKind::Everywhere)));

        // a setting that is not set at a project does not look there
        let wide = def(Kind::Switch, json!(true), &[ScopeKind::Everywhere]);
        let from = held(&conn, &wide, &project).unwrap().from;
        assert_eq!(from, Some(ScopeKind::Everywhere));
        // what the definition no longer takes is not set
        conn.execute(
            "UPDATE settings SET value = '\"soon\"' WHERE scope = 'project'",
            [],
        )
        .unwrap();
        assert_eq!(at(&project).1, Some(ScopeKind::Workspace));

        assert_eq!(Scope::of(None, None), Ok(everywhere));
        assert_eq!(Scope::of(Some("w"), Some("app")), Ok(project));
        assert!(Scope::of(None, Some("app")).is_err() && Scope::of(Some(""), None).is_err());
        assert!(
            Scope::of(Some("w/x"), None).is_err() && Scope::of(Some("w"), Some("a/b")).is_err()
        );
    }

    #[test]
    fn what_a_workspace_and_a_project_set_is_listed_and_read_by_the_hub() {
        let conn = db();
        let key = "knowledge.worktrees";
        let (everywhere, w, app, other) = (
            Scope::everywhere(),
            Scope::workspace("w"),
            Scope::project("w", "app"),
            Scope::project("v", "app"),
        );
        // a setting about the panel itself is set everywhere only
        let refused = set(&conn, "composer.wrap", &w, json!(false), None, 1).unwrap();
        assert!(matches!(refused, Err(Refused::Invalid(_))));

        set(&conn, key, &app, json!(true), None, 1)
            .unwrap()
            .unwrap();
        set(&conn, key, &other, json!(true), None, 2)
            .unwrap()
            .unwrap();
        set(&conn, key, &w, json!(false), None, 3).unwrap().unwrap();
        let lower = |scope: &Scope| -> Vec<(String, Option<String>, Value)> {
            let all = all(&conn, scope).unwrap();
            assert!(all.lower.keys().all(|k| k == key));
            all.lower
                .get(key)
                .map(|list| {
                    list.iter()
                        .map(|l| (l.workspace.clone(), l.project.clone(), l.value.clone()))
                        .collect()
                })
                .unwrap_or_default()
        };
        // everywhere sees all of them, a workspace before its projects
        assert_eq!(
            lower(&everywhere),
            [
                ("v".to_owned(), Some("app".to_owned()), json!(true)),
                ("w".to_owned(), None, json!(false)),
                ("w".to_owned(), Some("app".to_owned()), json!(true)),
            ]
        );
        assert_eq!(
            lower(&w),
            [("w".to_owned(), Some("app".to_owned()), json!(true))]
        );
        assert!(lower(&app).is_empty());

        // the hub reads the same: a project's own, else its workspace's, else everywhere
        let read = Effective::load(&conn).unwrap();
        let at = |workspace: Option<&str>, project: Option<&str>| -> bool {
            read.get(key, &Scope::of_session(workspace, project))
        };
        assert!(at(Some("w"), Some("app")));
        assert!(!at(Some("w"), Some("lib")), "the workspace's own");
        assert!(!at(Some("w"), None));
        assert!(at(Some("v"), Some("app")));
        assert!(!at(Some("v"), None) && !at(None, None), "the default");
        // a project named without a workspace is no scope of its own
        assert!(!at(None, Some("app")));
        // what the definition no longer takes is not read; nor a marker
        conn.execute(
            "UPDATE settings SET value = '7' WHERE scope_id = 'w/app'",
            [],
        )
        .unwrap();
        seed(&conn, key, json!(true), 4).unwrap();
        assert!(!Effective::load(&conn).unwrap().get::<bool>(key, &app));
    }

    #[test]
    fn a_number_stays_within_its_bounds() {
        let kind = Kind::Number {
            min: 0,
            max: 3600,
            unit: "seconds".into(),
        };
        let number = def(kind, json!(15), ALL_SCOPES);
        assert_eq!(number.take(json!(3600)), Ok(json!(3600)));
        for bad in [json!(-1), json!(3601), json!(2.5), json!("3")] {
            assert!(number.take(bad).is_err());
        }
    }

    #[test]
    fn a_file_s_value_is_taken_over_once_and_the_hub_reads_what_is_in_effect() {
        /// What the hub reads for `key`, everywhere.
        fn get<T: DeserializeOwned>(conn: &Connection, key: &str) -> T {
            Effective::load(conn)
                .unwrap()
                .get(key, &Scope::everywhere())
        }
        let conn = db();
        let key = "notify.delay_secs";
        assert_eq!(get::<u64>(&conn, key), 15, "the default");
        // the file had the default: nothing to take, and the key counts as looked at
        assert!(!seed(&conn, key, json!(15), 1).unwrap());
        assert!(
            !seed(&conn, key, json!(40), 2).unwrap(),
            "only the first look counts"
        );
        assert_eq!(get::<u64>(&conn, key), 15);

        // the file had a value of its own: taken, once
        let turns = "notify.turns";
        assert!(seed(&conn, turns, json!(false), 3).unwrap());
        assert!(!get::<bool>(&conn, turns));
        // changed in the panel, then put back to the default there: the file never returns
        let everywhere = Scope::everywhere();
        set(&conn, turns, &everywhere, json!(true), None, 4)
            .unwrap()
            .unwrap();
        unset(&conn, turns, &everywhere).unwrap().unwrap();
        assert!(!seed(&conn, turns, json!(false), 5).unwrap());
        assert!(get::<bool>(&conn, turns));
        // what was set in the panel before the first look stays
        let plans = "notify.plans";
        set(&conn, plans, &everywhere, json!(true), None, 6)
            .unwrap()
            .unwrap();
        assert!(!seed(&conn, plans, json!(false), 7).unwrap());
        assert!(get::<bool>(&conn, plans));
        // a value the setting does not take is left
        assert!(!seed(&conn, "notify.focused_delay_secs", json!(99_999), 8).unwrap());

        // the whole of the file at once
        let conn = db();
        let notify = crate::config::Notify {
            turns: false,
            workspaces: vec!["work".into()],
            ..Default::default()
        };
        let knowledge = crate::config::Knowledge {
            worktrees: true,
            ..Default::default()
        };
        let taken = seed_from_file(&conn, &notify, &knowledge, 9).unwrap();
        assert_eq!(
            taken,
            ["notify.turns", "notify.workspaces", "knowledge.worktrees"]
        );
        assert!(
            seed_from_file(&conn, &notify, &knowledge, 10)
                .unwrap()
                .is_empty()
        );
        assert_eq!(get::<Vec<String>>(&conn, "notify.workspaces"), ["work"]);
        // the markers are no settings: they show nowhere
        assert_eq!(
            all(&conn, &everywhere).unwrap().values.len(),
            definitions().count()
        );
    }

    #[test]
    fn a_setting_is_set_read_and_taken_away() {
        let conn = db();
        conn.execute(
            "INSERT INTO ui_tokens (id, token_hash, label, created_at) VALUES (3, 'h', 'Phone', 1)",
            [],
        )
        .unwrap();
        let everywhere = Scope::everywhere();
        let key = "composer.quick_replies";
        let now = || held(&conn, definition(key).unwrap(), &everywhere).unwrap();
        let before = now().value;
        assert_eq!(before[0], json!("Continue"));

        let put = set(&conn, key, &everywhere, json!(["Go on", " "]), Some(3), 50);
        let put = put.unwrap().unwrap();
        assert_eq!(put.value, json!(["Go on"]), "tidied");
        assert_eq!(
            (put.from, put.updated_at, put.updated_by.as_deref()),
            (Some(ScopeKind::Everywhere), Some(50), Some("Phone"))
        );
        assert_eq!(now(), put);
        let listed = all(&conn, &everywhere).unwrap();
        assert_eq!(listed.values[key].value, json!(["Go on"]));
        assert_eq!(listed.values.len(), definitions().count());

        let refuse = |key: &str, scope: &Scope, value: Value| {
            set(&conn, key, scope, value, None, 60)
                .unwrap()
                .unwrap_err()
        };
        let unknown = refuse("no.such", &everywhere, json!(1));
        assert!(matches!(unknown, Refused::Unknown(_)));
        let invalid = refuse(key, &everywhere, json!("text"));
        assert!(matches!(invalid, Refused::Invalid(_)));
        assert_eq!(
            refuse(key, &Scope::workspace("w"), json!([])),
            Refused::Invalid(format!("{key} is not set at a workspace"))
        );
        assert_eq!(
            now().value,
            json!(["Go on"]),
            "a refused write changes nothing"
        );

        let back = unset(&conn, key, &everywhere).unwrap().unwrap();
        assert_eq!((back.from, back.value), (None, before));
        let none = unset(&conn, "no.such", &everywhere).unwrap();
        assert!(matches!(none, Err(Refused::Unknown(_))));
    }
}
