//! `/paths`: the names in one directory of a machine, for a path being
//! typed in a prompt. What was typed is read as the session would read it:
//! from its working directory, the user's home (`~/`) or the root. The
//! machine is asked only for a directory in the caller's sight, and one out
//! of it is answered as one that is not there.

use std::time::Duration;

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};

use super::{ApiError, App, Seen, ended, past_stub};
use crate::{
    TS,
    completion::{MAX_TYPED, PathEntry},
    workspace::{join, slashed, trimmed, windows_path, windows_root},
};

/// How long a machine may take to read a directory: the writer has typed
/// on by then.
const PATH_WAIT: Duration = Duration::from_secs(5);

/// Where a path is typed and what of it is there so far.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PathsQuery {
    /// The session the prompt is for: paths start in its directory.
    session: Option<String>,
    /// The machine; a session's own when absent.
    host: Option<String>,
    /// Without a session: the workspace a new one starts in.
    workspace: Option<String>,
    /// The typed path up to its last `/`.
    #[serde(default)]
    dir: String,
    /// What follows it: the names that hold it are listed.
    #[serde(default)]
    name: String,
}

/// The names in a directory that hold what was typed of one: first those
/// that start with it, the directories before the files, hidden names last.
#[derive(Debug, Default, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct PathListing {
    /// Whether there is such a directory.
    found: bool,
    entries: Vec<PathEntry>,
    /// More names hold it than are listed.
    more: bool,
}

/// What is in the directory a typed path names so far. 409 with the reason
/// when the machine is offline, too old to be asked or may not read it.
pub(super) async fn paths(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<PathsQuery>,
) -> Result<Json<PathListing>, ApiError> {
    if query.dir.len() > MAX_TYPED || query.name.len() > MAX_TYPED {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            format!("a path is at most {MAX_TYPED} bytes"),
        ));
    }
    let (host, base) = start(&app, &seen, &query).await?;
    let home = app.workspaces.home_on(&host);
    let nothing = || Ok(Json(PathListing::default()));
    let Some(dir) = resolve(&base, home.as_deref(), &query.dir) else {
        return nothing();
    };
    if !seen.path(&app.workspaces, &host, &dir) {
        return nothing();
    }
    let asked = app.hub.path_ask(&host, &dir, &query.name);
    let listed = tokio::time::timeout(PATH_WAIT, asked)
        .await
        .map_err(|_| {
            ApiError(
                StatusCode::GATEWAY_TIMEOUT,
                format!("{host} did not answer in time"),
            )
        })??
        .map_err(|why| ApiError(StatusCode::CONFLICT, why))?;
    // NOTE: a link may lead out of the caller's sight: the directory behind it counts too
    let Some(listed) = listed.filter(|l| seen.path(&app.workspaces, &host, &l.real)) else {
        return nothing();
    };
    let mut entries = listed.entries;
    entries.retain(|e| {
        [&dir, &listed.real]
            .iter()
            .all(|at| seen.path(&app.workspaces, &host, &join(at, &e.name)))
    });
    Ok(Json(PathListing {
        found: true,
        entries,
        more: listed.more,
    }))
}

/// The machine and the directory a relative path starts from: a session's
/// working directory, as the machine asked for has it, or a workspace's.
async fn start(app: &App, seen: &Seen, query: &PathsQuery) -> Result<(String, String), ApiError> {
    let given = |v: &Option<String>| v.clone().filter(|v| !v.is_empty());
    if let Some(key) = given(&query.session) {
        seen.check(app, &key).await?;
        let session = match app.hub.resolve(&key).await? {
            Some(s) => Some(s),
            None => match ended(app, &key).await? {
                Some(s) => Some(s),
                None => past_stub(app, &key).await?,
            },
        };
        let session =
            session.ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such session".into()))?;
        let host = given(&query.host).unwrap_or_else(|| session.host.clone());
        let cwd = if host == session.host {
            session.cwd
        } else {
            app.workspaces
                .on((&session.host, &session.cwd), session.started_at, &host)
                .unwrap_or(session.cwd)
        };
        return Ok((host, cwd));
    }
    let (Some(host), Some(workspace)) = (given(&query.host), given(&query.workspace)) else {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "name a session, or a host and a workspace".into(),
        ));
    };
    let dir = seen
        .sight
        .sees_workspace(&workspace)
        .then(|| app.workspaces.dir_on(&host, &workspace))
        .flatten()
        .ok_or_else(|| {
            ApiError(
                StatusCode::NOT_FOUND,
                format!("{host} has no directory of the workspace {workspace:?}"),
            )
        })?;
    Ok((host, dir))
}

/// The absolute directory a typed one names, `/` separated and without `.`
/// and `..`: from `base`, from `home` after `~/`, or from the root of the
/// machine `base` is on. None for a home nobody said, for a Windows path on
/// another system, and for a share of another machine.
///
/// # Examples
///
/// ```ignore
/// assert_eq!(resolve("/w/acme", None, "../b/").as_deref(), Some("/w/b"));
/// assert_eq!(resolve("/w", Some("/home/me"), "~/x/").as_deref(), Some("/home/me/x"));
/// ```
fn resolve(base: &str, home: Option<&str>, typed: &str) -> Option<String> {
    let (base, typed) = (slashed(base), slashed(typed));
    let windows = windows_path(&base);
    // NOTE: `//server/share` has a Windows machine sign in to that server
    if typed.contains('\0') || (windows && typed.starts_with("//")) {
        return None;
    }
    let path = if typed == "~" || typed.starts_with("~/") {
        join(home?, typed[1..].trim_start_matches('/'))
    } else if let Some(below) = typed.strip_prefix('/') {
        let root = if windows {
            &base[..windows_root(&base)?]
        } else {
            "/"
        };
        join(root, below)
    } else if windows_path(&typed) {
        windows.then(|| typed.into_owned())?
    } else {
        join(&base, &typed)
    };
    let root = if windows { windows_root(&path)? } else { 1 };
    let (root, rest) = path.split_at_checked(root)?;
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    Some(trimmed(&format!("{root}{}", parts.join("/"))).to_owned())
}

#[cfg(test)]
mod tests {
    use super::resolve;

    #[test]
    fn a_typed_path_is_read_from_where_the_session_works() {
        let at = |typed: &str| resolve("/home/me/work/acme", Some("/home/me"), typed);
        for (typed, dir) in [
            ("", "/home/me/work/acme"),
            ("./", "/home/me/work/acme"),
            ("shop/src/", "/home/me/work/acme/shop/src"),
            ("../other/", "/home/me/work/other"),
            ("shop//./src/../docs/", "/home/me/work/acme/shop/docs"),
            ("/etc/nixos/", "/etc/nixos"),
            ("/", "/"),
            ("//etc/", "/etc"),
            ("/../../", "/"),
            ("../../../../../../", "/"),
            ("~/", "/home/me"),
            ("~/notes/", "/home/me/notes"),
            ("~/../you/", "/home/you"),
            // another user's home is nothing the hub knows: a directory of that name
            ("~you/", "/home/me/work/acme/~you"),
        ] {
            assert_eq!(at(typed).as_deref(), Some(dir), "{typed:?}");
        }
        assert_eq!(at("C:/Users/"), None);
        assert_eq!(at("a\0b/"), None);
        assert_eq!(resolve("/w", None, "~/"), None);
    }

    #[test]
    fn a_windows_machine_s_paths_keep_their_drive() {
        let at = |typed: &str| resolve(r"C:\Users\me\work", Some("C:/Users/me"), typed);
        for (typed, dir) in [
            ("shop/", "C:/Users/me/work/shop"),
            ("../../../../../", "C:/"),
            ("/tools/", "C:/tools"),
            ("D:/data/", "D:/data"),
            ("~/notes/", "C:/Users/me/notes"),
        ] {
            assert_eq!(at(typed).as_deref(), Some(dir), "{typed:?}");
        }
        assert_eq!(at("//server/share/"), None);
        assert_eq!(at(r"\\server\share\"), None);
    }
}
