//! What the device behind a request is told: `Seen`, which a handler
//! that hands out sessions, notes, history, units or paths takes, the
//! `Screen` the token check leaves on the request for it, and what a
//! stream has `Told`.

use std::collections::{BTreeSet, HashSet};

use anyhow::Result;
use axum::http::StatusCode;

use super::{ApiError, App, Caller, ended, past_stub};
use crate::{
    model::{Session, Snapshot, Update},
    permissions::{Grant, Permission},
    sync,
    visibility::{Private, Sight, Viewer},
    workspace::{self as ws, Workspaces},
};

/// Whether the device of a request shows private projects; on every
/// `/api` request as an extension, next to [`Auth`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Screen {
    pub shows: bool,
    /// It shows them only until then (ms): a reveal.
    pub until: Option<i64>,
}

/// What the device behind a request does not see: the private projects,
/// unless it shows them, and every workspace its token is not limited to.
/// A handler that hands out sessions, notes, history, units or paths
/// takes one.
pub(crate) struct Seen {
    pub sight: Sight,
    pub private: Private,
    pub shows: bool,
    /// When a reveal ends (ms): what was shown goes out of sight again.
    pub until: Option<i64>,
    /// What the request's token may do: an answer leaves out what belongs
    /// to another code than its route's when the token lacks that code.
    pub(super) grant: Grant,
}

/// What a stream has sent of the sessions, to follow each update with.
#[derive(Default)]
pub(crate) struct Told {
    /// The sessions sent: a removal is told only of one of these.
    pub(super) shown: HashSet<String>,
    /// The sessions left out: their drafts are too.
    pub(super) hidden: HashSet<String>,
}

impl Seen {
    /// Whether a session of `workspace`/`project` is in sight; one in no
    /// workspace is, unless the token is limited to some.
    pub fn session(&self, workspace: Option<&str>, project: Option<&str>) -> bool {
        self.sight.sees_placed(workspace.map(|ws| (ws, project)))
    }

    /// Whether `path` on `host` is in sight, by the workspace and the
    /// project it lies in; one outside every workspace is, unless the
    /// token is limited to some.
    pub fn path(&self, workspaces: &Workspaces, host: &str, path: &str) -> bool {
        let placed = workspaces.locate(host, path);
        self.sight
            .sees_placed(placed.as_ref().map(|(ws, p)| (ws.as_str(), p.as_deref())))
    }

    /// Whether a worktree a machine reported is in sight: by the workspace
    /// and project the machine names, and by where its path lies.
    pub(super) fn worktree(
        &self,
        workspaces: &Workspaces,
        host: &str,
        w: &crate::worktrees::Worktree,
    ) -> bool {
        self.sight.sees(&w.workspace, w.project.as_deref()) && self.path(workspaces, host, &w.path)
    }

    /// Refuses a write to a note of a workspace out of sight as if there
    /// were no such note (404): for a token limited to some workspaces,
    /// a workspace the hub does not have answers the same.
    pub(super) fn note_workspace(&self, workspace: &str) -> Result<(), ApiError> {
        if self.sight.sees_workspace(workspace) {
            Ok(())
        } else {
            Err(ApiError(StatusCode::NOT_FOUND, "no such note".into()))
        }
    }

    /// Whether the token is limited to some workspaces.
    pub fn limited(&self) -> bool {
        self.sight.limited()
    }

    /// The workspaces of `names` in sight, in their order.
    pub fn workspaces(&self, names: Vec<String>) -> Vec<String> {
        names
            .into_iter()
            .filter(|name| self.sight.sees_workspace(name))
            .collect()
    }

    /// Whether the request's token holds `permission`. A route's own code
    /// is checked before its handler; this is for the parts of an answer
    /// that belong to another one (`docs/security.md` §3 lists them).
    pub fn may(&self, permission: Permission) -> bool {
        self.grant.holds(permission)
    }

    pub(super) fn sees(&self, s: &Session) -> bool {
        self.session(s.workspace.as_deref(), s.project.as_deref())
    }

    /// `snap` without the sessions out of sight and their drafts, without
    /// the workspaces out of sight, and without what belongs to a code
    /// the token lacks (the limits, the drafts); with the sessions sent
    /// and left out, for a stream that follows it. A token limited to some
    /// workspaces is left only the drafts of the sessions the snapshot
    /// shows it ([`Seen::drafts`] adds those of its other sessions).
    pub(super) fn snapshot(&self, mut snap: Snapshot) -> (Snapshot, Told) {
        let hidden: HashSet<String> = snap
            .sessions
            .iter()
            .filter(|s| !self.sees(s))
            .map(|s| s.id.clone())
            .collect();
        if !hidden.is_empty() {
            snap.sessions.retain(|s| !hidden.contains(&s.id));
            snap.drafts
                .retain(|d| draft_session(&d.key).is_none_or(|id| !hidden.contains(id)));
        }
        if self.limited() {
            snap.workspaces = self.workspaces(snap.workspaces);
            snap.workspace_names
                .retain(|id, _| self.sight.sees_workspace(id));
            // NOTE: a draft of the start sheet, or of a session not shown, stands in no
            // workspace this token is known to see
            let shown: HashSet<&str> = snap.sessions.iter().map(|s| s.id.as_str()).collect();
            snap.drafts
                .retain(|d| draft_session(&d.key).is_some_and(|id| shown.contains(id)));
        }
        if !self.may(Permission::AnalyticsRead) {
            snap.rate_limits = None;
        }
        if !self.may(Permission::SessionsReply) {
            snap.drafts.clear();
        }
        let shown = snap.sessions.iter().map(|s| s.id.clone()).collect();
        (snap, Told { shown, hidden })
    }

    /// The code an update belongs to when that is not the stream's own
    /// (`sessions:read`): a token without it is not sent the update.
    fn code_of(update: &Update) -> Option<Permission> {
        match update {
            Update::RateLimits { .. } => Some(Permission::AnalyticsRead),
            Update::Notes { .. } => Some(Permission::NotesRead),
            Update::Worktrees { .. } => Some(Permission::WorktreesRead),
            Update::Terminals { .. } => Some(Permission::ShellsRead),
            Update::Settings => Some(Permission::SettingsRead),
            Update::Harness { .. } => Some(Permission::HarnessRead),
            // NOTE: a draft is the composer's: its routes have no other code
            Update::Draft { .. } => Some(Permission::SessionsReply),
            Update::Session { .. }
            | Update::Removed { .. }
            | Update::Hosts { .. }
            | Update::Hub { .. }
            | Update::Workspaces { .. }
            | Update::Launch { .. } => None,
        }
    }

    /// What a stream that has `told` so much sends for `update`: nothing
    /// for what is out of sight or belongs to a code the token lacks, a
    /// removal for a session it showed that just went out of sight. A
    /// draft is the stream's to place first ([`Seen::draft`]) for a token
    /// limited to some workspaces.
    pub(super) fn update(&self, update: Update, told: &mut Told) -> Option<Update> {
        if Self::code_of(&update).is_some_and(|code| !self.may(code)) {
            return None;
        }
        match update {
            Update::Removed { host, id } => {
                told.hidden.remove(&id);
                // NOTE: a removal names its session: told only of one this stream showed
                told.shown
                    .remove(&id)
                    .then_some(Update::Removed { host, id })
            }
            Update::Notes { workspace } if !self.sight.sees_workspace(&workspace) => None,
            Update::Workspaces {
                mut workspaces,
                mut names,
            } => {
                workspaces.retain(|id| self.sight.sees_workspace(id));
                names.retain(|id, _| self.sight.sees_workspace(id));
                Some(Update::Workspaces { workspaces, names })
            }
            // NOTE: an entry for everywhere is the whole hub's: none of a limited token's
            Update::Harness { scope } if !scope.seen_by(&self.sight) => None,
            Update::Session { session } if !self.sees(&session) => {
                told.hidden.insert(session.id.clone());
                // NOTE: a session that turned private, or left the workspace, leaves the screen
                told.shown.remove(&session.id).then(|| Update::Removed {
                    host: session.host.clone(),
                    id: session.id.clone(),
                })
            }
            Update::Session { session } => {
                told.hidden.remove(&session.id);
                told.shown.insert(session.id.clone());
                Some(Update::Session { session })
            }
            Update::Draft { draft }
                if draft_session(&draft.key).is_some_and(|id| told.hidden.contains(id)) =>
            {
                None
            }
            Update::Launch { launch }
                if !self
                    .sight
                    .sees(&launch.workspace, launch.project.as_deref()) =>
            {
                None
            }
            other => Some(other),
        }
    }
}

impl Seen {
    /// Whether a unit of the workspace sync (`<bundle>/<repo>`, the
    /// repository a project) is in sight. For a token limited to some
    /// workspaces, by where the machines keep it
    /// ([`Workspaces::locate_unit`]): one no machine places in a
    /// workspace is out of sight.
    pub(super) fn unit(&self, workspaces: &Workspaces, unit: &str) -> bool {
        if !self.limited() {
            return unit
                .split_once('/')
                .is_none_or(|(ws, repo)| self.sight.sees(ws, repo.split('/').next()));
        }
        workspaces
            .locate_unit(unit)
            .is_some_and(|(ws, project)| self.sight.sees(&ws, project.as_deref()))
    }

    /// Refuses a unit out of sight as if the hub had none of that name.
    pub(super) fn check_unit(&self, workspaces: &Workspaces, unit: &str) -> Result<(), ApiError> {
        if self.unit(workspaces, unit) {
            Ok(())
        } else {
            Err(ApiError(StatusCode::NOT_FOUND, "no such unit".into()))
        }
    }

    /// Whether a glob of the workspace sync's configuration names only
    /// what is in sight: for a token limited to some workspaces, one whose
    /// first component is a name, of a workspace in sight.
    fn glob(&self, workspaces: &Workspaces, pattern: &str) -> bool {
        if !self.limited() {
            return true;
        }
        let named: Vec<&str> = pattern
            .split('/')
            .take_while(|part| !part.contains(['*', '?']))
            .filter(|part| !part.is_empty())
            .collect();
        !named.is_empty() && self.unit(workspaces, &named.join("/"))
    }

    /// The workspace sync's configuration as this token reads it: for one
    /// limited to some workspaces, without the globs, bundles and units
    /// that name anything else, and without the patterns that hold a path.
    pub(super) fn config(
        &self,
        workspaces: &Workspaces,
        mut config: ws::WorkspaceConfig,
    ) -> ws::WorkspaceConfig {
        if self.limited() {
            config.include.retain(|g| self.glob(workspaces, g));
            config.exclude.retain(|g| self.glob(workspaces, g));
            config.always_exclude.retain(|p| !p.contains('/'));
            config.sync_ignored.retain(|i| !i.pattern.contains('/'));
            config.bundles.retain(|b, _| self.unit(workspaces, b));
            config.units.retain(|u, _| self.unit(workspaces, u));
        }
        config
    }

    /// What a machine said went wrong with a sync, for a token limited to
    /// some workspaces: that something did, since its words may name a
    /// file or a unit of another workspace.
    pub(super) fn sync_error(&self, error: Option<String>) -> Option<String> {
        match error {
            Some(_) if self.limited() => Some(
                "an error (its words may name another workspace: read it on a token that sees all)"
                    .into(),
            ),
            other => other,
        }
    }

    /// Whether a label `<workspace>/<project>` is in sight.
    pub(super) fn label(&self, label: &str) -> bool {
        label
            .split_once('/')
            .is_none_or(|(ws, p)| p.is_empty() || self.sight.sees(ws, Some(p)))
    }

    /// Refuses the draft of a session out of sight, and for a token
    /// limited to some workspaces the start sheet's drafts (`start`,
    /// `issue:<slug>`), which stand in none.
    pub(super) async fn draft(&self, app: &App, key: &str) -> Result<(), ApiError> {
        match draft_session(key) {
            Some(id) => self.check(app, id).await,
            None if self.limited() => Err(ApiError(StatusCode::NOT_FOUND, "no such draft".into())),
            None => Ok(()),
        }
    }

    /// The drafts of `all` a token limited to some workspaces sees beyond
    /// those [`Seen::snapshot`] left in `snap`: the ones of its sessions
    /// that have ended. Nothing to add for a token that sees every
    /// workspace, or one without the drafts' code.
    pub(super) async fn drafts(
        &self,
        app: &App,
        snap: &mut Snapshot,
        all: Vec<crate::model::Draft>,
    ) {
        if !self.limited() || !self.may(Permission::SessionsReply) {
            return;
        }
        for draft in all {
            if !snap.drafts.iter().any(|d| d.key == draft.key)
                && self.draft(app, &draft.key).await.is_ok()
            {
                snap.drafts.push(draft);
            }
        }
    }

    /// The ids of the sessions out of sight: stored ones by their place,
    /// and the `live` ones.
    pub(crate) fn hidden_sessions(
        &self,
        conn: &rusqlite::Connection,
        live: &[Session],
    ) -> Result<HashSet<String>> {
        let mut hidden: HashSet<String> = live
            .iter()
            .filter(|s| !self.sees(s))
            .map(|s| s.id.clone())
            .collect();
        if self.sight.is_clear() {
            return Ok(hidden);
        }
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT x.uuid FROM sessions x WHERE NOT {}",
            crate::visibility::SQL_SESSION_SEEN
        ))?;
        for id in stmt.query_map(
            rusqlite::named_params! { ":sight": self.sight.sql() },
            |r| r.get::<_, String>(0),
        )? {
            hidden.insert(id?);
        }
        Ok(hidden)
    }

    /// Refuses a past session out of sight as if there were none: as
    /// [`Seen::check`], and by where the catalog has it too, which is the
    /// newest directory holding a transcript of that id.
    pub(super) async fn past(&self, app: &App, id: &str) -> Result<(), ApiError> {
        self.check(app, id).await?;
        match past_stub(app, id).await? {
            Some(s) if !self.sees(&s) => {
                Err(ApiError(StatusCode::NOT_FOUND, "no such session".into()))
            }
            _ => Ok(()),
        }
    }

    /// `found` for the `key` that asked for it. A token limited to some
    /// workspaces names a session by its whole id, or its short one:
    /// whether less of an id finds a session depends on the sessions out
    /// of its sight, and would tell of them.
    pub(crate) fn named(&self, key: &str, found: Option<Session>) -> Option<Session> {
        found.filter(|s| !self.limited() || s.id == key || s.short_id.as_deref() == Some(key))
    }

    /// Refuses a session out of sight as if there were none. For a token
    /// limited to some workspaces, one the hub does not find is refused
    /// the same way: a limit denies what it cannot place.
    pub(crate) async fn check(&self, app: &App, key: &str) -> Result<(), ApiError> {
        let session = match app.hub.resolve(key).await? {
            Some(s) => Some(s),
            None => match ended(app, key).await? {
                Some(s) => Some(s),
                None => past_stub(app, key).await?,
            },
        };
        match self.named(key, session) {
            Some(s) if self.sees(&s) => Ok(()),
            None if !self.limited() => Ok(()),
            _ => Err(ApiError(StatusCode::NOT_FOUND, "no such session".into())),
        }
    }
}

/// What of Claude Code's state on the hub (the state sync) a token sees:
/// a file by the session it belongs to, or by the project directory it is
/// filed under (`projects/<dir>/…`).
pub(super) struct StateSight {
    /// Sessions out of sight.
    hidden: HashSet<String>,
    /// For a token limited to some workspaces: the stored sessions in its
    /// sight, and the project directories that hold sessions in its sight
    /// and none out of it. Such a token sees nothing it cannot place so.
    placed: Option<(HashSet<String>, HashSet<String>)>,
}

impl StateSight {
    /// Whether the file at `path` (below `~/.claude`), of `session` when
    /// it belongs to one, is in sight.
    pub(super) fn sees(&self, path: &str, session: Option<&str>) -> bool {
        if session.is_some_and(|s| self.hidden.contains(s)) {
            return false;
        }
        let Some((sessions, dirs)) = &self.placed else {
            return true;
        };
        let dir = path
            .strip_prefix("projects/")
            .and_then(|rest| rest.split('/').next());
        session.is_some_and(|s| sessions.contains(s)) || dir.is_some_and(|d| dirs.contains(d))
    }
}

impl Seen {
    /// What this token sees of Claude Code's state on the hub; `live` are
    /// the sessions running now.
    pub(super) fn state(
        &self,
        conn: &rusqlite::Connection,
        live: &[Session],
    ) -> Result<StateSight> {
        let hidden = self.hidden_sessions(conn, live)?;
        if !self.limited() {
            return Ok(StateSight {
                hidden,
                placed: None,
            });
        }
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT x.uuid, x.cwd, {} FROM sessions_named x",
            crate::visibility::SQL_SESSION_SEEN
        ))?;
        let rows = stmt.query_map(
            rusqlite::named_params! { ":sight": self.sight.sql() },
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, bool>(2)?,
                ))
            },
        )?;
        let (mut sessions, mut dirs, mut others) = (HashSet::new(), HashSet::new(), HashSet::new());
        for row in rows {
            let (id, cwd, seen) = row?;
            let dir = sync::hub::dir_name(&cwd);
            if seen && !hidden.contains(&id) {
                sessions.insert(id);
                dirs.insert(dir);
            } else {
                others.insert(dir);
            }
        }
        // NOTE: two directories may share a name there: one out of sight hides both
        dirs.retain(|dir| !others.contains(dir));
        Ok(StateSight {
            hidden,
            placed: Some((sessions, dirs)),
        })
    }
}

/// The session a draft's key names (`session:<id>`, `resume:<id>`).
fn draft_session(key: &str) -> Option<&str> {
    key.strip_prefix("session:")
        .or_else(|| key.strip_prefix("resume:"))
}

impl axum::extract::FromRequestParts<App> for Seen {
    type Rejection = StatusCode;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        app: &App,
    ) -> Result<Self, Self::Rejection> {
        let screen = parts
            .extensions
            .get::<Screen>()
            .copied()
            .unwrap_or_default();
        let private = app.hub.private();
        // NOTE: the token check puts the caller on every request: without one, nothing is
        // held and nothing seen
        let caller = parts.extensions.get::<Caller>();
        let grant = caller.map_or_else(|| Grant::of([]), |caller| caller.grant.clone());
        let viewer = match caller {
            None => Viewer::Screen {
                shows: screen.shows,
                only: Some(BTreeSet::new()),
            },
            Some(caller) => Viewer::token(screen.shows, caller.limit(), &app.workspaces.names()),
        };
        Ok(Self {
            sight: viewer.sight(&private),
            private,
            shows: screen.shows,
            until: screen.until,
            grant,
        })
    }
}
