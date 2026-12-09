//! Private projects: who may see what.
//!
//! A project marked private (the `private.project` setting, at a project)
//! is kept from everyone who is not in it: other projects' sessions never
//! read its notes, hear of its sessions or reach them with a message, and
//! a device or a machine's desktop leaves it out unless it shows private
//! projects. A private project's own sessions still read the rest of the
//! workspace, but whatever they write stays in the project.
//!
//! Everything that hands out notes, sessions or history takes a [`Sight`]:
//! the private projects the one asking does not see. A sight comes only
//! from a [`Viewer`], so a path that reads for someone has to say who.
//! Something outside a viewer's sight looks exactly like something that
//! does not exist.
//!
//! This keeps ccdash's own channels closed. It is no wall: every session
//! runs as the same user and can read the files themselves.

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
    /// shows private projects (its setting, or a reveal that is on).
    Screen { shows: bool },
}

impl Viewer {
    pub fn session(workspace: &str, project: Option<&str>) -> Self {
        Self::Session {
            workspace: workspace.to_owned(),
            project: project.map(str::to_owned),
        }
    }

    /// What this viewer does not see of `private`.
    pub fn sight(&self, private: &Private) -> Sight {
        let (hidden, confined) = match self {
            Self::Screen { shows: true } => (BTreeSet::new(), None),
            Self::Screen { shows: false } => (Self::pairs(private.all()), None),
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
        Sight { hidden, confined }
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
}

impl Sight {
    /// Everything: for the hub's own reads, which hand nothing out (and
    /// for tests).
    pub fn everything() -> Self {
        Self::default()
    }

    /// Whether something of `project` in `workspace` is in sight.
    pub fn sees(&self, workspace: &str, project: Option<&str>) -> bool {
        project.is_none_or(|p| !self.hidden.contains(&(workspace.to_owned(), p.to_owned())))
    }

    /// Whether nothing is out of sight: a filter can be skipped.
    pub fn is_clear(&self) -> bool {
        self.hidden.is_empty()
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

    /// The hidden projects as a JSON list of `workspace/project`, for
    /// [`SQL_NOTE_SEEN`] and its kin.
    pub fn hidden_json(&self) -> String {
        serde_json::to_string(
            &self
                .hidden
                .iter()
                .map(|(ws, p)| format!("{ws}/{p}"))
                .collect::<Vec<_>>(),
        )
        .unwrap_or_else(|_| "[]".into())
    }
}

/// A note (`notes`) in sight, given the hidden list as `:hidden`.
pub const SQL_NOTE_SEEN: &str = "(notes.project IS NULL OR notes.workspace || '/' || notes.project \
    NOT IN (SELECT value FROM json_each(:hidden)))";

/// A session (`sessions` aliased `x`, with its `workspace` and `place`)
/// in sight, given the hidden list as `:hidden`.
pub const SQL_SESSION_SEEN: &str = "(x.place IS NULL OR x.workspace IS NULL \
    OR x.workspace || '/' || x.place NOT IN (SELECT value FROM json_each(:hidden)))";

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
        assert!(Viewer::Screen { shows: true }.sight(&p).is_clear());
        let hidden = Viewer::Screen { shows: false }.sight(&p);
        assert!(!hidden.sees("w", Some("secret")));
        assert!(!hidden.sees("other", Some("diary")));
        assert!(hidden.sees("w", Some("blog")));
        assert_eq!(hidden.hidden_json(), r#"["other/diary","w/secret"]"#);
    }

    #[test]
    fn nothing_private_is_clear() {
        let none = Private::default();
        assert!(none.is_empty());
        assert!(Viewer::Screen { shows: false }.sight(&none).is_clear());
        assert!(!none.holds("w", Some("x")));
        assert!(!private().holds("w", None));
    }

    #[test]
    fn the_sql_filter_matches_sees() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE notes (workspace TEXT, project TEXT, slug TEXT);
            INSERT INTO notes VALUES ('w', 'secret', 'a'), ('w', NULL, 'b'), ('w', 'blog', 'c'),
                ('x', 'secret', 'd');",
        )
        .unwrap();
        let sight = Viewer::session("w", Some("blog")).sight(&private());
        let mut stmt = conn
            .prepare(&format!(
                "SELECT slug FROM notes WHERE {SQL_NOTE_SEEN} ORDER BY slug"
            ))
            .unwrap();
        let seen: Vec<String> = stmt
            .query_map(
                rusqlite::named_params! { ":hidden": sight.hidden_json() },
                |r| r.get(0),
            )
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(seen, ["b", "c", "d"]);
    }
}
