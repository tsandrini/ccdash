//! Who may see what: private projects, and the workspaces a token is
//! limited to.
//!
//! A project marked private (the `private.project` setting, at a project)
//! is kept from everyone who is not in it: other projects' sessions never
//! read its notes, hear of its sessions or reach them with a message, and
//! a device or a machine's desktop leaves it out unless it shows private
//! projects. A private project's own sessions still read the rest of the
//! workspace, but whatever they write stays in the project.
//!
//! A token of the panel may be limited to some workspaces
//! (`tokens::Token::workspaces`): nothing of another workspace is in its
//! sight, whatever the project, and neither is what stands in no
//! workspace at all (a session started outside every one of them).
//!
//! Everything that hands out notes, sessions or history takes a [`Sight`]:
//! the private projects the one asking does not see, and the workspaces it
//! is held to. A sight comes only from a [`Viewer`], so a path that reads
//! for someone has to say who. Something outside a viewer's sight looks
//! exactly like something that does not exist.
//!
//! This keeps ccdash's own channels closed. It is no wall: every session
//! runs as the same user and can read the files themselves, and a token
//! that may make code run reaches past its workspaces (`docs/security.md`).

use std::collections::{BTreeMap, BTreeSet};

use crate::settings::Effective;

/// The setting that makes a project private.
pub const SETTING: &str = "private.project";
/// The machines whose desktop leaves private projects out.
pub const DESKTOPS: &str = "private.desktops";

/// The private projects of every workspace, as the settings say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Private {
    projects: BTreeMap<String, BTreeSet<String>>,
}

impl Private {
    /// The projects the settings mark private.
    pub fn of(settings: &Effective) -> Self {
        Self::from_pairs(settings.projects_with(SETTING))
    }

    /// Exactly these `(workspace, project)`.
    pub fn from_pairs(list: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut projects: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (workspace, project) in list {
            projects.entry(workspace).or_default().insert(project);
        }
        Self { projects }
    }

    /// Exactly these, for tests.
    #[cfg(test)]
    pub fn listed(list: &[(&str, &str)]) -> Self {
        Self::from_pairs(
            list.iter()
                .map(|(ws, p)| ((*ws).to_owned(), (*p).to_owned())),
        )
    }

    /// Every private project as `(workspace, project)`.
    pub fn pairs(&self) -> Vec<(String, String)> {
        self.all()
            .map(|(ws, p)| (ws.to_owned(), p.to_owned()))
            .collect()
    }

    /// Whether `project` of `workspace` is private; a note or session of
    /// no project never is.
    pub fn holds(&self, workspace: &str, project: Option<&str>) -> bool {
        project.is_some_and(|p| self.projects.get(workspace).is_some_and(|s| s.contains(p)))
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.projects.values().all(BTreeSet::is_empty)
    }

    fn all(&self) -> impl Iterator<Item = (&str, &str)> {
        self.projects
            .iter()
            .flat_map(|(ws, set)| set.iter().map(move |p| (ws.as_str(), p.as_str())))
    }
}

/// Who is asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Viewer {
    /// A Claude session, placed in its workspace and project.
    Session {
        workspace: String,
        project: Option<String>,
    },
    /// A device of the panel, or a machine's desktop: `shows` when it
    /// shows private projects (its setting, or a reveal that is on), `only`
    /// the workspaces its token is limited to (none: all of them).
    Screen {
        shows: bool,
        only: Option<BTreeSet<String>>,
    },
}

impl Viewer {
    pub fn session(workspace: &str, project: Option<&str>) -> Self {
        Self::Session {
            workspace: workspace.to_owned(),
            project: project.map(str::to_owned),
        }
    }

    /// A screen that sees every workspace.
    #[cfg(test)]
    pub fn screen(shows: bool) -> Self {
        Self::Screen { shows, only: None }
    }

    /// The screen of a token: `shows` when its device shows private
    /// projects, `limit` the workspaces the token is limited to as it
    /// names them (none: all of them), `known` the workspaces the hub has.
    /// A name the hub does not know shows nothing. The one place a
    /// token's limit becomes what it sees: a request, a notification and
    /// a notification's button go by the same sight.
    pub fn token(shows: bool, limit: Option<&[String]>, known: &[String]) -> Self {
        Self::Screen {
            shows,
            only: limit.map(|names| {
                names
                    .iter()
                    .filter(|name| known.contains(name))
                    .cloned()
                    .collect()
            }),
        }
    }

    /// What this viewer does not see of `private`, and of the workspaces.
    pub fn sight(&self, private: &Private) -> Sight {
        let only = match self {
            Self::Screen { only, .. } => only.clone(),
            // NOTE: a session reads its own workspace only, by what it asks for
            Self::Session { .. } => None,
        };
        let (hidden, confined) = match self {
            Self::Screen { shows: true, .. } => (BTreeSet::new(), None),
            Self::Screen { shows: false, .. } => (Self::pairs(private.all()), None),
            Self::Session { workspace, project } => {
                let own = |ws: &str, p: &str| ws == workspace && Some(p) == project.as_deref();
                let hidden = Self::pairs(private.all().filter(|(ws, p)| !own(ws, p)));
                let confined = project
                    .as_ref()
                    .filter(|p| private.holds(workspace, Some(p)))
                    .map(|p| (workspace.clone(), p.clone()));
                (hidden, confined)
            }
        };
        Sight {
            hidden,
            confined,
            only,
        }
    }

    fn pairs<'a>(it: impl Iterator<Item = (&'a str, &'a str)>) -> BTreeSet<(String, String)> {
        it.map(|(ws, p)| (ws.to_owned(), p.to_owned())).collect()
    }
}

/// What one viewer may not see, and where its writes must stay.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sight {
    /// `(workspace, project)` of the private projects out of sight.
    hidden: BTreeSet<(String, String)>,
    /// A session of a private project: its workspace and project, which
    /// everything it writes has to stay in.
    confined: Option<(String, String)>,
    /// The workspaces in sight; none: all of them, and what is in no
    /// workspace too.
    only: Option<BTreeSet<String>>,
}

impl Sight {
    /// Everything: for the hub's own reads, which hand nothing out (and
    /// for tests).
    pub fn everything() -> Self {
        Self::default()
    }

    /// Whether something of `project` in `workspace` is in sight.
    pub fn sees(&self, workspace: &str, project: Option<&str>) -> bool {
        self.sees_workspace(workspace)
            && project.is_none_or(|p| !self.hidden.contains(&(workspace.to_owned(), p.to_owned())))
    }

    /// Whether `workspace` is one this viewer is not limited away from.
    pub fn sees_workspace(&self, workspace: &str) -> bool {
        self.only
            .as_ref()
            .is_none_or(|only| only.contains(workspace))
    }

    /// As [`Sight::sees`] for something that may stand in no workspace (a
    /// session started outside all of them, a shell anywhere): that is in
    /// sight only of a viewer that sees every workspace.
    pub fn sees_placed(&self, placed: Option<(&str, Option<&str>)>) -> bool {
        match placed {
            Some((workspace, project)) => self.sees(workspace, project),
            None => self.only.is_none(),
        }
    }

    /// Whether the viewer is held to some workspaces.
    pub fn limited(&self) -> bool {
        self.only.is_some()
    }

    /// Whether nothing is out of sight: a filter can be skipped.
    pub fn is_clear(&self) -> bool {
        self.hidden.is_empty() && self.only.is_none()
    }

    /// The project everything written must stay in, when the viewer is a
    /// session of a private project.
    pub fn confined(&self) -> Option<&str> {
        self.confined.as_ref().map(|(_, p)| p.as_str())
    }

    /// Whether a note of `project` may be written (created, changed or
    /// moved there) by this viewer in `workspace`.
    pub fn may_write(&self, workspace: &str, project: Option<&str>) -> bool {
        match &self.confined {
            Some((ws, p)) => ws == workspace && project == Some(p.as_str()),
            None => self.sees(workspace, project),
        }
    }

    /// The sight as the JSON [`SQL_NOTE_SEEN`] and its kin take as
    /// `:sight`: `hidden`, the private projects out of sight as
    /// `workspace/project`, and `only`, the workspaces in sight (null: all).
    pub fn sql(&self) -> String {
        serde_json::json!({
            "hidden": self
                .hidden
                .iter()
                .map(|(ws, p)| format!("{ws}/{p}"))
                .collect::<Vec<_>>(),
            "only": self.only,
        })
        .to_string()
    }
}

/// A note (`notes`) in sight, given [`Sight::sql`] as `:sight`.
pub const SQL_NOTE_SEEN: &str = "((:sight ->> '$.only' IS NULL \
    OR notes.workspace IN (SELECT value FROM json_each(:sight, '$.only'))) \
    AND (notes.project IS NULL OR notes.workspace || '/' || notes.project \
    NOT IN (SELECT value FROM json_each(:sight, '$.hidden'))))";

/// A session (`sessions` aliased `x`, with its `workspace` and `place`)
/// in sight, given [`Sight::sql`] as `:sight`. A session in no workspace
/// (`''`), or not placed yet, is out of a limited viewer's sight.
pub const SQL_SESSION_SEEN: &str = "((:sight ->> '$.only' IS NULL \
    OR (x.workspace IS NOT NULL \
    AND x.workspace IN (SELECT value FROM json_each(:sight, '$.only')))) \
    AND (x.place IS NULL OR x.workspace IS NULL \
    OR x.workspace || '/' || x.place NOT IN (SELECT value FROM json_each(:sight, '$.hidden'))))";

#[cfg(test)]
mod tests {
    use super::*;

    fn private() -> Private {
        Private::listed(&[("w", "secret"), ("other", "diary")])
    }

    #[test]
    fn a_private_project_is_seen_only_from_inside() {
        let p = private();
        let inside = Viewer::session("w", Some("secret")).sight(&p);
        let beside = Viewer::session("w", Some("blog")).sight(&p);
        let root = Viewer::session("w", None).sight(&p);
        assert!(inside.sees("w", Some("secret")));
        assert!(inside.sees("w", None), "the workspace stays in sight");
        assert!(inside.sees("w", Some("blog")));
        assert!(!inside.sees("other", Some("diary")));
        assert!(!beside.sees("w", Some("secret")));
        assert!(!root.sees("w", Some("secret")));
        assert!(beside.sees("w", Some("blog")));
        // NOTE: the same name in another workspace is another project
        assert!(
            Viewer::session("x", Some("secret"))
                .sight(&p)
                .sees("x", Some("secret"))
        );
    }

    #[test]
    fn writes_from_inside_stay_inside() {
        let p = private();
        let inside = Viewer::session("w", Some("secret")).sight(&p);
        assert_eq!(inside.confined(), Some("secret"));
        assert!(inside.may_write("w", Some("secret")));
        assert!(!inside.may_write("w", None));
        assert!(!inside.may_write("w", Some("blog")));
        let beside = Viewer::session("w", Some("blog")).sight(&p);
        assert_eq!(beside.confined(), None);
        assert!(beside.may_write("w", None));
        assert!(!beside.may_write("w", Some("secret")));
    }

    #[test]
    fn screens_see_all_or_none() {
        let p = private();
        assert!(Viewer::screen(true).sight(&p).is_clear());
        let hidden = Viewer::screen(false).sight(&p);
        assert!(!hidden.sees("w", Some("secret")));
        assert!(!hidden.sees("other", Some("diary")));
        assert!(hidden.sees("w", Some("blog")));
        assert_eq!(
            hidden.sql(),
            r#"{"hidden":["other/diary","w/secret"],"only":null}"#
        );
    }

    fn limited(shows: bool, only: &[&str]) -> Sight {
        Viewer::Screen {
            shows,
            only: Some(only.iter().map(|w| (*w).to_owned()).collect()),
        }
        .sight(&private())
    }

    #[test]
    fn a_limit_shows_its_workspaces_and_nothing_else() {
        let sight = limited(true, &["w"]);
        assert!(!sight.is_clear() && sight.limited());
        assert!(sight.sees("w", None) && sight.sees("w", Some("secret")));
        assert!(!sight.sees("other", None), "whatever the project");
        assert!(!sight.sees("other", Some("blog")));
        assert!(!sight.may_write("other", None));
        assert!(sight.sees_placed(Some(("w", Some("blog")))));
        assert!(!sight.sees_placed(Some(("other", None))));
        assert!(!sight.sees_placed(None), "what is in no workspace is out");
        assert!(Viewer::screen(true).sight(&private()).sees_placed(None));
        // NOTE: private projects stay hidden inside the limit
        let both = limited(false, &["w"]);
        assert!(!both.sees("w", Some("secret")) && both.sees("w", Some("blog")));
        // NOTE: a limit to nothing shows nothing
        let none = limited(true, &[]);
        assert!(!none.sees("w", None) && !none.sees_placed(None));
        // NOTE: a session is never limited
        assert!(!Viewer::session("w", None).sight(&private()).limited());
    }

    #[test]
    fn a_token_s_screen_drops_the_names_the_hub_does_not_know() {
        let known = ["w".to_owned(), "other".to_owned()];
        let names =
            |list: &[&str]| -> Vec<String> { list.iter().map(|n| (*n).to_owned()).collect() };
        let all = Viewer::token(true, None, &known).sight(&private());
        assert!(all.is_clear() && all.sees_placed(None));
        let held = Viewer::token(true, Some(&names(&["w", "gone"])), &known).sight(&private());
        assert!(held.sees("w", None) && !held.sees("other", None) && !held.sees("gone", None));
        // NOTE: a limit to a workspace that is no more is a limit to nothing, not to all
        let stale = Viewer::token(true, Some(&names(&["gone"])), &known).sight(&private());
        assert!(stale.limited() && !stale.sees("w", None) && !stale.sees_placed(None));
        let hidden = Viewer::token(false, Some(&names(&["w"])), &known).sight(&private());
        assert!(!hidden.sees("w", Some("secret")) && hidden.sees("w", Some("blog")));
    }

    #[test]
    fn nothing_private_is_clear() {
        let none = Private::default();
        assert!(none.is_empty());
        assert!(Viewer::screen(false).sight(&none).is_clear());
        assert!(!none.holds("w", Some("x")));
        assert!(!private().holds("w", None));
    }

    #[test]
    fn the_sql_filters_match_sees() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE notes (workspace TEXT, project TEXT, slug TEXT);
            INSERT INTO notes VALUES ('w', 'secret', 'a'), ('w', NULL, 'b'), ('w', 'blog', 'c'),
                ('x', 'secret', 'd'), ('other', NULL, 'e');
            CREATE TABLE sessions (id TEXT, workspace TEXT, place TEXT);
            INSERT INTO sessions VALUES ('a', 'w', 'secret'), ('b', 'w', NULL), ('c', 'w', 'blog'),
                ('d', 'x', 'secret'), ('e', 'other', NULL), ('f', '', NULL), ('g', NULL, NULL);",
        )
        .unwrap();
        let read = |sql: String, sight: &Sight| -> Vec<String> {
            conn.prepare(&sql)
                .unwrap()
                .query_map(rusqlite::named_params! { ":sight": sight.sql() }, |r| {
                    r.get(0)
                })
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        let notes = |s: &Sight| {
            read(
                format!("SELECT slug FROM notes WHERE {SQL_NOTE_SEEN} ORDER BY slug"),
                s,
            )
        };
        let sessions = |s: &Sight| {
            read(
                format!("SELECT id FROM sessions x WHERE {SQL_SESSION_SEEN} ORDER BY id"),
                s,
            )
        };
        let beside = Viewer::session("w", Some("blog")).sight(&private());
        assert_eq!(notes(&beside), ["b", "c", "d", "e"]);
        assert_eq!(sessions(&beside), ["b", "c", "d", "e", "f", "g"]);
        let held = limited(false, &["w", "x"]);
        assert_eq!(notes(&held), ["b", "c", "d"]);
        assert_eq!(sessions(&held), ["b", "c", "d"], "none of no workspace");
        let shown = limited(true, &["w"]);
        assert_eq!(notes(&shown), ["a", "b", "c"]);
        assert_eq!(sessions(&shown), ["a", "b", "c"]);
        let none = limited(true, &[]);
        assert!(notes(&none).is_empty() && sessions(&none).is_empty());
    }
}
