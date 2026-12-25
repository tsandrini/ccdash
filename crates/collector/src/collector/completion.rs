//! Reads one directory of this machine for a path being typed in the panel
//! (`ToCollector::PathAsk`): its names and which are directories, never a
//! file's contents. Who may ask, and for which directory, the hub decides.

use std::{
    fs, io,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use tokio::sync::{Semaphore, mpsc};

use crate::{
    completion::{Listed, Pick},
    protocol::ToHub,
    workspace::{Workspaces, after_key, join, path_key, slashed, trimmed, within},
};

/// How many directories are read at once: a dead network mount holds its
/// reader for as long as it likes.
const AT_ONCE: usize = 16;
/// How long a directory is read before what was found has to do.
const READ_FOR: Duration = Duration::from_secs(2);

/// The readers of this machine's directories.
#[derive(Clone)]
pub struct Reader(Arc<Semaphore>);

impl Default for Reader {
    fn default() -> Self {
        Self(Arc::new(Semaphore::new(AT_ONCE)))
    }
}

impl Reader {
    /// Answers ask `id` over `hub`, off the caller's thread.
    pub fn answer(
        &self,
        hub: mpsc::UnboundedSender<ToHub>,
        workspaces: &Workspaces,
        id: String,
        dir: String,
        name: String,
    ) {
        let answer = move |found: Result<Option<Listed>, String>| {
            let (listed, error) = match found {
                Ok(listed) => (listed, None),
                Err(why) => (None, Some(why)),
            };
            let _ = hub.send(ToHub::PathAnswer { id, listed, error });
        };
        let Ok(turn) = self.0.clone().try_acquire_owned() else {
            answer(Err("this machine is still reading other directories".into()));
            return;
        };
        let roots: Vec<String> = workspaces.entries().into_iter().map(|w| w.dir).collect();
        tokio::task::spawn_blocking(move || {
            let _turn = turn;
            answer(list(&dir, &name, &roots, READ_FOR));
        });
    }
}

/// The names in `dir` for the typed `name`; none when there is no such
/// directory. `roots` are the workspaces' directories.
fn list(
    dir: &str,
    name: &str,
    roots: &[String],
    read_for: Duration,
) -> Result<Option<Listed>, String> {
    let none = |e: &io::Error| {
        matches!(
            e.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        )
    };
    let refused = |e: io::Error| match e.kind() {
        io::ErrorKind::PermissionDenied => format!("{dir} may not be read on this machine"),
        _ => format!("{dir} was not read: {e}"),
    };
    let real = match fs::canonicalize(dir) {
        Ok(real) => real,
        Err(e) if none(&e) => return Ok(None),
        Err(e) => return Err(refused(e)),
    };
    let entries = match fs::read_dir(&real) {
        Ok(entries) => entries,
        Err(e) if none(&e) => return Ok(None),
        Err(e) => return Err(refused(e)),
    };
    let until = Instant::now() + read_for;
    let mut pick = Pick::new(name);
    let mut cut = false;
    for (n, entry) in entries.flatten().enumerate() {
        if n % 256 == 255 && Instant::now() > until {
            cut = true;
            break;
        }
        // NOTE: a name that is no text cannot be typed
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !pick.wants(&name) {
            continue;
        }
        let dir = entry.file_type().is_ok_and(|kind| {
            kind.is_dir()
                || (kind.is_symlink() && fs::metadata(entry.path()).is_ok_and(|m| m.is_dir()))
        });
        pick.add(name, dir);
    }
    let (entries, more) = pick.done();
    Ok(Some(Listed {
        real: in_terms_of(&text(&real), roots),
        entries,
        more: more || cut,
    }))
}

/// A resolved path as text, `/` separated, without the prefix Windows
/// resolves with (`\\?\`).
fn text(path: &Path) -> String {
    let path = path.to_string_lossy();
    slashed(path.strip_prefix(r"\\?\").unwrap_or(&path)).into_owned()
}

/// The resolved `real` below the one of `roots` that holds it, by that
/// root's own name: a workspace may be reached through a link, and the hub
/// knows the link.
fn in_terms_of(real: &str, roots: &[String]) -> String {
    roots
        .iter()
        .filter_map(|root| {
            let at = text(&fs::canonicalize(root).ok()?);
            let key = path_key(trimmed(&at)).into_owned();
            if !within(&path_key(real), &key) {
                return None;
            }
            let rest = after_key(real, key.len())?.trim_matches('/');
            let named = match rest {
                "" => root.clone(),
                rest => join(root, rest),
            };
            Some((key.len(), named))
        })
        .max_by_key(|(len, _)| *len)
        .map_or_else(|| real.to_owned(), |(_, named)| named)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fsx::Scratch;

    fn names(listed: &Listed) -> Vec<(&str, bool)> {
        listed
            .entries
            .iter()
            .map(|e| (e.name.as_str(), e.dir))
            .collect()
    }

    fn read(dir: &Path, name: &str, roots: &[&Path]) -> Result<Option<Listed>, String> {
        let roots: Vec<String> = roots.iter().map(|r| text(r)).collect();
        list(&text(dir), name, &roots, READ_FOR)
    }

    #[test]
    fn a_directory_is_read_and_what_is_none_is_none() {
        let dir = Scratch::new("ccdash-completion-read");
        fs::create_dir_all(dir.join("src/api")).unwrap();
        fs::write(dir.join("README.md"), "secret").unwrap();
        let listed = read(&dir, "", &[]).unwrap().unwrap();
        assert_eq!(names(&listed), [("src", true), ("README.md", false)]);
        assert!(!listed.more);
        let listed = read(&dir, "READ", &[]).unwrap().unwrap();
        assert_eq!(names(&listed), [("README.md", false)]);
        assert_eq!(read(&dir.join("gone"), "", &[]), Ok(None));
        assert_eq!(read(&dir.join("README.md"), "", &[]), Ok(None), "a file");
        assert!(read(&dir.join("a\0b"), "", &[]).is_err());
    }

    #[test]
    fn a_directory_that_takes_too_long_answers_with_what_it_has() {
        let dir = Scratch::new("ccdash-completion-slow");
        for n in 0..600 {
            fs::write(dir.join(format!("f{n}")), "").unwrap();
        }
        let listed = list(&text(&dir), "f59", &[], Duration::ZERO)
            .unwrap()
            .unwrap();
        assert!(listed.more);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_followed_and_named_as_the_hub_knows_it() {
        use std::os::unix::fs::symlink;
        let dir = Scratch::new("ccdash-completion-link");
        for made in ["disk/acme/shop/src", "disk/other/secret"] {
            fs::create_dir_all(dir.join(made)).unwrap();
        }
        symlink(dir.join("disk/acme"), dir.join("acme")).unwrap();
        symlink(dir.join("disk/other"), dir.join("disk/acme/aside")).unwrap();
        symlink(dir.join("nowhere"), dir.join("disk/acme/broken")).unwrap();
        let root = dir.join("acme");
        let listed = read(&root, "", &[&root]).unwrap().unwrap();
        assert_eq!(listed.real, text(&root), "the workspace is itself a link");
        assert_eq!(
            names(&listed),
            [("aside", true), ("shop", true), ("broken", false)]
        );
        let below = read(&root.join("shop"), "", &[&root]).unwrap().unwrap();
        assert_eq!(below.real, text(&root.join("shop")));
        // out of the workspace through a link: said, so that the hub can refuse it
        let out = read(&root.join("aside"), "", &[&root]).unwrap().unwrap();
        let there = fs::canonicalize(dir.join("disk/other")).unwrap();
        assert_eq!(out.real, text(&there));
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_that_may_not_be_read_says_so() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Scratch::new("ccdash-completion-denied");
        let shut = dir.join("shut");
        fs::create_dir(&shut).unwrap();
        fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).unwrap();
        // NOTE: root reads it all the same
        if fs::read_dir(&shut).is_err() {
            let why = read(&shut, "", &[]).unwrap_err();
            assert!(why.contains("may not be read"), "{why}");
        }
        fs::set_permissions(&shut, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[tokio::test]
    async fn an_ask_is_answered_by_its_id_and_a_busy_machine_says_so() {
        let dir = Scratch::new("ccdash-completion-ask");
        fs::create_dir(dir.join("src")).unwrap();
        let reader = Reader::default();
        let (hub, mut rx) = mpsc::unbounded_channel();
        let ask = |id: &str| {
            let none = Workspaces::from_entries(&[]);
            reader.answer(hub.clone(), &none, id.into(), text(&dir), "s".into());
        };
        ask("path-1");
        match rx.recv().await.unwrap() {
            ToHub::PathAnswer { id, listed, error } => {
                assert_eq!((id.as_str(), error), ("path-1", None));
                assert_eq!(names(&listed.unwrap()), [("src", true)]);
            }
            other => panic!("{other:?}"),
        }
        let _all = reader.0.acquire_many(AT_ONCE as u32).await.unwrap();
        ask("path-2");
        match rx.recv().await.unwrap() {
            ToHub::PathAnswer { id, listed, error } => {
                assert_eq!((id.as_str(), listed), ("path-2", None));
                assert!(error.unwrap().contains("still reading"));
            }
            other => panic!("{other:?}"),
        }
    }
}
