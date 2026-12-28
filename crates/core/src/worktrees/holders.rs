//! The processes that use a directory: what would live on, in a place that
//! is gone and with its port still taken, when a worktree is removed under
//! it.
//!
//! Read from `/proc`, so of this user's own processes on Linux; elsewhere,
//! and for another user's process (a container's), nothing is found.

use std::{
    collections::{BTreeSet, HashSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// A process found is looked at again for this long: git, which a
/// collector runs in every worktree each half minute, is over by then.
const SETTLE: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 2_000 });
const LOOK_AGAIN: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 200 });
/// How long a process gets to honour SIGTERM.
const TERM_GRACE: Duration = Duration::from_millis(if cfg!(test) { 500 } else { 5_000 });
const SHELLS: &[&str] = &[
    "bash", "sh", "zsh", "fish", "dash", "ash", "ksh", "nu", "elvish", "xonsh",
];
/// Options of a shell that take the next word: it is no script.
const SHELL_FILES: &[&str] = &["--rcfile", "--init-file"];

/// A process that uses a directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub pid: u32,
    /// Its program, with the script it runs: `node vite.js`. Never more of
    /// its command line, which may hold a secret.
    pub name: String,
    /// When it started, in ticks since boot: tells it from a later process
    /// of the same pid.
    start: u64,
    /// What it uses there: its working directory, its program, open files.
    uses: BTreeSet<PathBuf>,
}

impl std::fmt::Display for Holder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (pid {})", self.name, self.pid)
    }
}

/// The processes that work in `dir`, run a program from it or hold a file
/// in it open, and go on doing so for a moment. Left out are this process
/// with the shells it was started from, and a shell that sits at its
/// prompt: it only loses its directory.
pub async fn of(dir: &Path) -> Vec<Holder> {
    let since = Instant::now();
    let mut found = look(dir).await;
    while !found.is_empty() && since.elapsed() < SETTLE {
        tokio::time::sleep(LOOK_AGAIN).await;
        let now = look(dir).await;
        found.retain_mut(|holder| {
            let same = now
                .iter()
                .find(|n| (n.pid, n.start) == (holder.pid, holder.start));
            holder
                .uses
                .retain(|path| same.is_some_and(|n| n.uses.contains(path)));
            !holder.uses.is_empty()
        });
    }
    found
}

/// Asks `holders` of `dir` to end (SIGTERM, never SIGKILL) and waits for
/// it. Returns the processes that use `dir` afterwards: one that did not
/// end, or that was started in the place of one that did.
pub async fn stop(dir: &Path, holders: &[Holder]) -> Vec<Holder> {
    for holder in holders {
        terminate(holder);
    }
    let since = Instant::now();
    while since.elapsed() < TERM_GRACE && !look(dir).await.is_empty() {
        tokio::time::sleep(LOOK_AGAIN).await;
    }
    of(dir).await
}

#[cfg(unix)]
fn terminate(holder: &Holder) {
    let Ok(pid) = libc::pid_t::try_from(holder.pid) else {
        return;
    };
    // NOTE: the pid may be another process's by now
    if stat(holder.pid).is_some_and(|s| s.start == holder.start) {
        // SAFETY: kill(2) takes no pointers
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
}

#[cfg(not(unix))]
fn terminate(_: &Holder) {}

async fn look(dir: &Path) -> Vec<Holder> {
    let dir = dir.to_owned();
    tokio::task::spawn_blocking(move || look_now(&dir))
        .await
        .unwrap_or_default()
}

fn look_now(dir: &Path) -> Vec<Holder> {
    // NOTE: Windows would take `/proc` for a directory of the current drive
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    // NOTE: `/proc` names the place a link leads to
    let (Ok(dir), Ok(procs)) = (dir.canonicalize(), fs::read_dir("/proc")) else {
        return Vec::new();
    };
    let skip = own_shells();
    let mut found: Vec<Holder> = procs
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .filter(|pid| !skip.contains(pid))
        .filter_map(|pid| holder(pid, &dir))
        .collect();
    found.sort_by_key(|h| h.pid);
    found
}

fn holder(pid: u32, dir: &Path) -> Option<Holder> {
    let proc = PathBuf::from(format!("/proc/{pid}"));
    let inside = |link: PathBuf| fs::read_link(link).ok().filter(|to| to.starts_with(dir));
    let cwd = inside(proc.join("cwd"));
    let mut uses: BTreeSet<PathBuf> = inside(proc.join("exe")).into_iter().collect();
    uses.extend(
        fs::read_dir(proc.join("fd"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|fd| inside(fd.path())),
    );
    if uses.is_empty() && cwd.is_none() {
        return None;
    }
    let stat = stat(pid)?;
    let args = args(pid);
    if uses.is_empty() && at_a_prompt(&stat, &args) {
        return None;
    }
    uses.extend(cwd);
    Some(Holder {
        pid,
        name: name(&stat.comm, &args),
        start: stat.start,
        uses,
    })
}

/// This process and the shells above it: they run the removal.
fn own_shells() -> HashSet<u32> {
    let me = std::process::id();
    let mut own = HashSet::from([me]);
    let mut at = stat(me).map(|s| s.ppid);
    while let Some((pid, stat)) = at.filter(|pid| *pid > 1).and_then(|p| Some((p, stat(p)?))) {
        if is_shell(&stat.comm) {
            own.insert(pid);
        }
        at = Some(stat.ppid);
    }
    own
}

struct Stat {
    comm: String,
    ppid: u32,
    /// The controlling terminal; 0 for none.
    tty: i64,
    start: u64,
}

fn stat(pid: u32) -> Option<Stat> {
    parse_stat(&fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

fn parse_stat(raw: &str) -> Option<Stat> {
    // NOTE: comm may contain spaces and parens; the fields go on after the last ')'
    let (open, close) = (raw.find('(')?, raw.rfind(')')?);
    let fields: Vec<&str> = raw.get(close + 2..)?.split(' ').collect();
    let field = |n: usize| fields.get(n - 3).copied();
    Some(Stat {
        comm: raw.get(open + 1..close)?.to_owned(),
        ppid: field(4)?.parse().ok()?,
        tty: field(7)?.parse().ok()?,
        start: field(22)?.parse().ok()?,
    })
}

fn args(pid: u32) -> Vec<String> {
    fs::read(format!("/proc/{pid}/cmdline"))
        .unwrap_or_default()
        .split(|b| *b == 0)
        .filter(|arg| !arg.is_empty())
        .map(|arg| String::from_utf8_lossy(arg).into_owned())
        .collect()
}

fn is_shell(comm: &str) -> bool {
    SHELLS.contains(&comm.trim_start_matches('-'))
}

/// Whether this is a shell in a terminal that was given nothing to run.
/// What was started from it is a process of its own.
fn at_a_prompt(stat: &Stat, args: &[String]) -> bool {
    if !is_shell(&stat.comm) || stat.tty == 0 {
        return false;
    }
    let mut args = args.iter().skip(1);
    while let Some(arg) = args.next() {
        if SHELL_FILES.contains(&arg.as_str()) {
            args.next();
        } else if !arg.starts_with('-') || (!arg.starts_with("--") && arg.contains('c')) {
            return false;
        }
    }
    true
}

/// The program, and the file it runs when its first argument is one.
fn name(comm: &str, args: &[String]) -> String {
    let script = args
        .get(1)
        .filter(|arg| !arg.starts_with('-') && !arg.contains('='))
        .map(Path::new)
        .filter(|path| path.extension().is_some() || path.components().count() > 1)
        .and_then(|path| path.file_name());
    match script {
        Some(script) => format!("{comm} {}", script.to_string_lossy()),
        None => comm.to_owned(),
    }
}

#[cfg(test)]
mod tests;
