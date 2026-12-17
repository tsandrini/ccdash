//! What the plugin's worktree tools and `ccdash worktree` answer: the
//! door's work put into words a session or a person can act on.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use super::{Scanner, Worktree, door};
use crate::protocol::WorkspaceDir;

/// The repository a caller means: the directory `project` under `cwd`
/// (or the path it gives), else `cwd` itself.
pub fn repository(cwd: &Path, project: Option<&str>) -> PathBuf {
    match project
        .map(str::trim)
        .filter(|p| !p.is_empty() && *p != ".")
    {
        Some(project) => cwd.join(project),
        None => cwd.to_owned(),
    }
}

/// Why `project` cannot be taken from a session, if it cannot: a tool
/// names a directory of the workspace, never a path out of it.
pub fn project_problem(project: &str) -> Option<String> {
    (project.contains(['/', '\\']) || project == ".." || project.starts_with('.')).then(|| {
        format!("`{project}` is not a project: give the name of a repository's directory here")
    })
}

/// Makes the worktree of `task` in the repository and says where it is
/// and what was done to it.
///
/// # Errors
///
/// As [`door::create`].
pub async fn new(
    cwd: &Path,
    project: Option<&str>,
    task: &str,
    base: Option<&str>,
    session: Option<&str>,
) -> Result<String> {
    let repo = repository(cwd, project);
    if project.is_none() && !repo.join(".git").exists() {
        bail!(
            "{} is not a git repository: name the project, a repository's directory here",
            repo.display()
        );
    }
    let made = door::create(&repo, task, base, session).await?;
    let mut text = format!(
        "The worktree `{task}` of {} is at {} on the branch `{}`{}.",
        name_of(&repo),
        made.path.display(),
        made.branch,
        if made.existed {
            " (it was there already)"
        } else {
            ""
        },
    );
    for line in &made.setup {
        text.push('\n');
        text.push_str(line);
    }
    if !made.existed {
        text.push_str(
            "\nChange the repository there, not in its base checkout: edit, build and test \
                under that path.",
        );
    }
    Ok(text)
}

/// Removes the worktree of `task` from the repository and says what was
/// done.
///
/// # Errors
///
/// As [`door::remove`].
pub async fn remove(
    cwd: &Path,
    project: Option<&str>,
    task: &str,
    discard: bool,
) -> Result<String> {
    if let Some(problem) = door::task_problem(task) {
        bail!("{problem} (got `{task}`)");
    }
    let repo = repository(cwd, project);
    let done = door::remove(&repo, task, discard).await?;
    Ok(format!("{}: {done}.", name_of(&repo)))
}

/// The worktrees of the repositories at and directly under `cwd`, one
/// line each; `me` marks those this session had made.
pub async fn list(cwd: &Path, me: Option<&str>) -> String {
    let found = scan(cwd).await;
    if found.is_empty() {
        return "No worktree in the repositories here.".to_owned();
    }
    found
        .iter()
        .map(|w| line(w, me))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The worktrees of the repositories at and directly under `cwd`.
pub async fn scan(cwd: &Path) -> Vec<Worktree> {
    let here = WorkspaceDir {
        name: name_of(cwd),
        dir: cwd.to_string_lossy().into_owned(),
    };
    Scanner::default().scan(&[here]).await
}

fn name_of(dir: &Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| dir.to_string_lossy().into_owned())
}

fn line(w: &Worktree, me: Option<&str>) -> String {
    let mut parts = vec![format!(
        "{} `{}`",
        w.project.as_deref().unwrap_or(&w.workspace),
        w.name
    )];
    if w.missing {
        parts.push("its directory is gone".into());
        return parts.join(" · ");
    }
    parts.push(match &w.branch {
        Some(branch) => format!("branch {branch}"),
        None => format!("detached at {}", w.head),
    });
    if w.changed > 0 {
        parts.push(format!("{} changed", w.changed));
    }
    if w.untracked > 0 {
        parts.push(format!("{} new", w.untracked));
    }
    if let Some(ahead) = w.ahead.filter(|n| *n > 0) {
        parts.push(format!("{ahead} commit(s) to land"));
    }
    if let Some(behind) = w.behind.filter(|n| *n > 0) {
        parts.push(format!(
            "{behind} behind {}",
            w.base.as_deref().unwrap_or("the base checkout")
        ));
    }
    if w.changed == 0 && w.untracked == 0 && w.ahead == Some(0) {
        parts.push("nothing of its own".into());
    }
    match (&w.made_by, me) {
        (Some(by), Some(me)) if by == me => parts.push("made by this session".into()),
        (Some(by), _) => parts.push(format!(
            "made by session {}",
            by.chars().take(8).collect::<String>()
        )),
        (None, _) => {}
    }
    parts.push(w.path.clone());
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_is_a_directory_name_and_a_line_says_what_matters() {
        assert_eq!(
            repository(Path::new("/w"), Some("app")),
            Path::new("/w/app")
        );
        assert_eq!(repository(Path::new("/w/app"), None), Path::new("/w/app"));
        assert_eq!(
            repository(Path::new("/w/app"), Some(".")),
            Path::new("/w/app")
        );
        assert!(project_problem("app").is_none());
        for bad in ["../x", "a/b", r"a\b", "..", ".claude"] {
            assert!(project_problem(bad).is_some(), "{bad}");
        }
        let w = Worktree {
            workspace: "w".into(),
            project: Some("app".into()),
            name: "fix".into(),
            path: "/w/app/.claude/worktrees/fix".into(),
            branch: Some("fix".into()),
            head: "0123abcd".into(),
            base: Some("main".into()),
            ahead: Some(0),
            behind: Some(2),
            changed: 3,
            untracked: 0,
            size: None,
            changed_at: 0,
            missing: false,
            locked: false,
            made_by: Some("s1-and-more".into()),
            made_at: Some(1),
            tried: false,
        };
        assert_eq!(
            line(&w, Some("s1-and-more")),
            "app `fix` · branch fix · 3 changed · 2 behind main · made by this session · /w/app/.claude/worktrees/fix"
        );
        assert!(line(&w, None).contains("made by session s1-and-m"));
    }
}
