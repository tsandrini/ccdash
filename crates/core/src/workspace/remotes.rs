//! Remotes and branch upstreams: the part of a repository's `.git/config`
//! that travels in its snapshots, so a unit created from the hub fetches
//! and pushes like the copy it came from. Only [`REMOTE_KEYS`] and
//! [`BRANCH_KEYS`] travel, never `uploadpack`, `receivepack`, `proxy`,
//! `insteadOf` or anything else that runs a command or redirects traffic;
//! a remote whose URL carries a secret stays home. An apply only adds:
//! a remote, or a branch's upstream, that a unit has in any form stays as
//! it is. See `docs/workspace.md` §3.

use anyhow::{Result, bail};

use super::git::{Git, Opts, Repo};

/// `remote.<name>.<key>` that travels.
const REMOTE_KEYS: [&str; 4] = ["url", "pushurl", "fetch", "push"];
/// `branch.<name>.<key>` that travels: the upstream.
const BRANCH_KEYS: [&str; 3] = ["remote", "merge", "pushremote"];

/// One travelling setting: the key as git prints it (section and variable
/// lowercase, `remote.origin.url`) and its value.
pub type Setting = (String, String);

/// The travelling settings of `repo`, in the file's order.
///
/// # Errors
///
/// `git config` fails for another reason than "no such key".
pub fn read(git: &Git, repo: &Repo) -> Result<Vec<Setting>> {
    let out = git.run(
        Some(repo),
        &[
            "config",
            "--local",
            "-z",
            "--get-regexp",
            r"^(remote|branch)\.",
        ],
        &Opts::default(),
    )?;
    if !out.ok {
        // NOTE: exit 1 is "nothing matched"
        if out.code == Some(1) {
            return Ok(Vec::new());
        }
        bail!("git config failed: {}", out.stderr.trim());
    }
    let all = out
        .records()
        .into_iter()
        .filter_map(|r| {
            let (key, value) = r.split_once('\n')?;
            Some((key.to_owned(), value.to_owned()))
        })
        .collect::<Vec<_>>();
    Ok(travelling(&all))
}

/// The settings of `theirs` this host lacks: every group (a remote, a
/// branch's upstream) of which `ours` has no travelling key at all.
pub fn missing(ours: &[Setting], theirs: &[Setting]) -> Vec<Setting> {
    travelling(theirs)
        .into_iter()
        .filter(|(key, _)| {
            group(key).is_some_and(|(g, _)| {
                !ours
                    .iter()
                    .any(|(k, _)| group(k).is_some_and(|(o, _)| o == g))
            })
        })
        .collect()
}

/// Adds what `repo` lacks of `theirs` (see [`missing`]); never changes or
/// removes a setting. Returns the groups added (`remote.origin`,
/// `branch.main`).
///
/// # Errors
///
/// `git config` fails (another git holds `config.lock`).
pub fn add_missing(git: &Git, repo: &Repo, theirs: &[Setting]) -> Result<Vec<String>> {
    let add = missing(&read(git, repo)?, theirs);
    let mut groups: Vec<String> = Vec::new();
    for (key, value) in &add {
        git.ok(
            Some(repo),
            &["config", "--local", "--add", "--", key, value],
            &Opts::default(),
        )?;
        if let Some((g, _)) = group(key)
            && groups.last().is_none_or(|last| last != g)
        {
            groups.push(g.to_owned());
        }
    }
    Ok(groups)
}

/// The settings that may travel: known keys and one-line values; a
/// remote carrying a secret stays home, and so does every upstream
/// naming it.
fn travelling(settings: &[Setting]) -> Vec<Setting> {
    let mut home: Vec<&str> = Vec::new();
    for (key, value) in settings {
        if let Some((g, "url" | "pushurl")) = group(key)
            && g.starts_with("remote.")
            && carries_secret(value)
        {
            home.push(g);
        }
    }
    let secret: Vec<&str> = home.iter().map(|g| &g["remote.".len()..]).collect();
    for (key, value) in settings {
        if let Some((g, "remote" | "pushremote")) = group(key)
            && g.starts_with("branch.")
            && secret.contains(&value.as_str())
        {
            home.push(g);
        }
    }
    settings
        .iter()
        .filter(|(key, value)| {
            group(key).is_some_and(|(g, _)| !home.contains(&g)) && !value.contains('\n')
        })
        .cloned()
        .collect()
}

/// `(group, variable)` of a travelling key: `("remote.origin", "url")`,
/// `("branch.feat/x.y", "merge")`; None for any other key.
fn group(key: &str) -> Option<(&str, &str)> {
    let (section, rest) = key.split_once('.')?;
    let (name, var) = rest.rsplit_once('.')?;
    let travels = match section {
        "remote" => REMOTE_KEYS.contains(&var),
        "branch" => BRANCH_KEYS.contains(&var),
        _ => false,
    };
    (travels && !name.is_empty() && !key.contains(' '))
        .then(|| (&key[..section.len() + 1 + name.len()], var))
}

/// Whether a URL carries a password or a token (`https://user:secret@…`,
/// `https://token@…`); `ssh://git@host/…` and `git@host:…` do not.
fn carries_secret(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    let Some((userinfo, _)) = authority.rsplit_once('@') else {
        return false;
    };
    userinfo.contains(':') || matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")
}

#[cfg(test)]
mod tests;
