//! The hub's side of the workspace sync: one bare repository per unit
//! under `sync.dir/workspace/`, served over git smart HTTP (`/git/…`,
//! `git http-backend` as CGI behind the collector tokens), a pre-receive
//! guard that makes merge pushes compare-and-swap on the other hosts'
//! tips, and the nightly `git gc`. What is kept of it all in the database
//! is the data layer's (`workspace::setup` and the modules beside it).

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    io::{BufRead, Write as _},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use axum::{
    Extension, Router,
    body::{Body, Bytes},
    extract::{Path as AxPath, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::any,
};
use futures_util::StreamExt;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    sync::mpsc,
};
use tokio_stream::wrappers::ReceiverStream;
use tracing::{debug, info, warn};

use super::{
    HistoryEntry, RepoSize, SYNC_REFS, TIPS_REFS, UnitStatus, setup::Travels, units::worktree_of,
    valid_host, valid_unit,
};
use crate::{
    fsx,
    hub::{collect::Tokens, core::Cmd},
    list::{List, Order, Page, Spec},
};

/// What `GET /workspace/history/{unit}` can be asked.
pub static HISTORY: Spec = Spec {
    orders: &[Order::desc("at", "")],
    best: None,
    id: "",
    search: false,
    turns: false,
};

/// A conflict blob the panel may fetch, at most.
const MAX_BLOB: usize = 8 << 20;
/// How long the repositories' sizes are reused.
const SIZES_TTL: Duration = Duration::from_secs(300);

// ---------------------------------------------------------------------------
// repositories

/// The bare repositories.
#[derive(Debug, Clone)]
pub struct Repos {
    pub root: PathBuf,
    pub travels: Travels,
    hooks: PathBuf,
    /// Two hosts seeding one unit at the same instant both ran `git init`;
    /// one failed with "cannot mkdir". Creation is serialised.
    creating: Arc<std::sync::Mutex<()>>,
    /// Every repository's size, measured at most every `SIZES_TTL` (the
    /// panel polls every few seconds; 4.5 GB of packs is not walked for
    /// each poll).
    sizes: Arc<Mutex<Option<Sizes>>>,
}

/// The repositories' sizes and when they were measured.
type Sizes = (Instant, Vec<RepoSize>);

impl Repos {
    /// Creates the directory and the shared hooks directory with the
    /// pre-receive guard pointing at this executable; `travels` says what
    /// becomes a unit.
    ///
    /// # Errors
    ///
    /// They cannot be written.
    pub fn open(root: &Path, travels: Travels) -> Result<Self> {
        fs::create_dir_all(root).with_context(|| format!("creating {}", root.display()))?;
        fsx::set_mode(root, 0o700)?;
        let hooks = root.join(".hooks");
        fs::create_dir_all(&hooks)?;
        let exe = std::env::current_exe().context("locating the ccdash executable")?;
        let script = format!(
            "#!/bin/sh\n# ccdash: a merge snapshot must build on the other hosts' current tips\nexec {} pre-receive \"$@\"\n",
            shell_quote(&exe.to_string_lossy())
        );
        let hook = hooks.join("pre-receive");
        if fs::read_to_string(&hook).ok().as_deref() != Some(script.as_str()) {
            fs::write(&hook, script)?;
        }
        fsx::set_mode(&hook, 0o755)?;
        Ok(Self {
            root: root.to_owned(),
            travels,
            hooks,
            creating: Arc::new(std::sync::Mutex::new(())),
            sizes: Arc::new(Mutex::new(None)),
        })
    }

    pub fn path(&self, unit: &str) -> PathBuf {
        self.root.join(format!("{unit}.git"))
    }

    pub fn exists(&self, unit: &str) -> bool {
        self.path(unit).join("HEAD").is_file()
    }

    /// Creates the unit's repository when it is missing: bare, pushable
    /// over HTTP, shallow pushes allowed, auto gc off, the shared hooks. A
    /// worktree's repository borrows the objects of its repository's unit
    /// (`objects/info/alternates`), so a push sends only what that one
    /// lacks.
    ///
    /// # Errors
    ///
    /// git fails.
    pub fn ensure(&self, unit: &str) -> Result<PathBuf> {
        let path = self.path(unit);
        if self.exists(unit) {
            return Ok(path);
        }
        let _one_at_a_time = self
            .creating
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.exists(unit) {
            return Ok(path);
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        git_ok(&["init", "-q", "--bare", &path.to_string_lossy()], None)?;
        for (key, value) in [
            ("http.receivepack", "true"),
            ("receive.shallowUpdate", "true"),
            ("receive.denyDeletes", "false"),
            ("receive.denyNonFastForwards", "false"),
            ("gc.auto", "0"),
            ("core.sharedRepository", "umask"),
            ("core.hooksPath", &self.hooks.to_string_lossy()),
        ] {
            git_ok(&["config", key, value], Some(&path))?;
        }
        if let Some((base, _)) = worktree_of(unit)
            && self.exists(base)
        {
            // NOTE: relative to the objects directory, so the store can move as a whole
            let up = "../".repeat(unit.split('/').count() - base.split('/').count() + 2);
            let store = base.rsplit('/').next().unwrap_or(base);
            fs::write(
                path.join("objects/info/alternates"),
                format!("{up}{store}.git/objects\n"),
            )?;
        }
        info!("workspace: created {}", path.display());
        Ok(path)
    }

    /// `refs/sync/<host>` of a unit: host → commit.
    pub fn sync_refs(&self, unit: &str) -> Result<BTreeMap<String, String>> {
        let out = git_ok(
            &[
                "for-each-ref",
                "--format=%(refname)%00%(objectname)",
                &format!("{SYNC_REFS}/"),
            ],
            Some(&self.path(unit)),
        )?;
        Ok(out
            .lines()
            .filter_map(|l| {
                let (name, sha) = l.split_once('\0')?;
                let host = name.strip_prefix(&format!("{SYNC_REFS}/"))?;
                (!host.contains('/')).then(|| (host.to_owned(), sha.to_owned()))
            })
            .collect())
    }

    /// A page of a unit's snapshots across hosts, newest first; empty for
    /// a unit without any.
    pub fn history(&self, unit: &str, list: &List) -> Result<Page<HistoryEntry>> {
        let empty = Page {
            items: Vec::new(),
            total: 0,
            limit: list.limit,
            offset: list.offset,
        };
        if !self.exists(unit) {
            return Ok(empty);
        }
        let path = self.path(unit);
        let refs: Vec<String> = self.sync_refs(unit)?.into_values().collect();
        if refs.is_empty() {
            return Ok(empty);
        }
        let of_refs = |args: &[&str]| {
            let args: Vec<&str> = args
                .iter()
                .copied()
                .chain(refs.iter().map(String::as_str))
                .collect();
            git_ok(&args, Some(&path))
        };
        let total: usize = of_refs(&["rev-list", "--count"])?.trim().parse()?;
        // NOTE: git refuses to skip more than an i32 holds
        if list.offset >= total {
            return Ok(Page { total, ..empty });
        }
        // NOTE: the names of the changed files come with the log: a git process per snapshot
        // took seconds for a long page
        let out = of_refs(&[
            "log",
            &format!("--skip={}", list.offset),
            &format!("--max-count={}", list.limit),
            "--diff-merges=first-parent",
            "--no-renames",
            "--name-only",
            "--format=%x1e%H%x1f%P%x1f%ct%x1f%s%x1f%b%x1f",
        ])?;
        let items = out.split('\x1e').filter_map(entry).collect();
        Ok(Page {
            items,
            total,
            ..empty
        })
    }

    /// A blob of a unit's repository, for the panel.
    pub fn blob(&self, unit: &str, oid: &str) -> Result<Vec<u8>> {
        if oid.len() < 40 || !oid.chars().all(|c| c.is_ascii_hexdigit()) {
            bail!("bad object id");
        }
        let out = std::process::Command::new("git")
            .args(["cat-file", "blob", oid])
            .current_dir(self.path(unit))
            .stdin(Stdio::null())
            .output()?;
        if !out.status.success() {
            bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
        }
        if out.stdout.len() > MAX_BLOB {
            bail!("the file is larger than {} MB", MAX_BLOB >> 20);
        }
        Ok(out.stdout)
    }

    /// Every repository with its size, largest first; measured at most
    /// every `SIZES_TTL`.
    pub fn sizes(&self) -> Vec<RepoSize> {
        if let Ok(cache) = self.sizes.lock()
            && let Some((at, sizes)) = cache.as_ref()
            && at.elapsed() < SIZES_TTL
        {
            return sizes.clone();
        }
        let mut out = Vec::new();
        let mut stack = vec![self.root.clone()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if !path.is_dir() || entry.file_name() == ".hooks" {
                    continue;
                }
                if path.extension().is_some_and(|e| e == "git") && path.join("HEAD").is_file() {
                    let unit = path
                        .strip_prefix(&self.root)
                        .map(|p| p.to_string_lossy().trim_end_matches(".git").to_owned())
                        .unwrap_or_default();
                    out.push(RepoSize {
                        unit,
                        bytes: super::units::size_of(&path, &[]).1,
                    });
                } else {
                    stack.push(path);
                }
            }
        }
        out.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.unit.cmp(&b.unit)));
        if let Ok(mut cache) = self.sizes.lock() {
            *cache = Some((Instant::now(), out.clone()));
        }
        out
    }

    /// Takes away what the hub kept of a removed worktree: its repository
    /// (with the directories it leaves empty), and in its repository's
    /// store the commits each host put there for it to stand on.
    ///
    /// # Errors
    ///
    /// `unit` is no worktree's id, or a file or ref cannot be removed.
    /// Deletes a project's unit repository and its worktrees' (kept under
    /// `<unit>/`): the project was removed everywhere.
    ///
    /// # Errors
    ///
    /// `unit` is a worktree or no unit, or the directories cannot go.
    pub fn forget(&self, unit: &str) -> Result<()> {
        if !valid_unit(unit) || worktree_of(unit).is_some() {
            bail!("{unit} is no project's unit");
        }
        for path in [self.path(unit), self.root.join(unit)] {
            if path.exists() && path.starts_with(&self.root) && path != self.root {
                fs::remove_dir_all(&path)
                    .with_context(|| format!("removing {}", path.display()))?;
                info!("workspace: removed {}", path.display());
            }
        }
        let mut above = self.path(unit).parent().map(Path::to_owned);
        while let Some(dir) = above.filter(|dir| *dir != self.root && dir.starts_with(&self.root)) {
            // NOTE: refuses a directory that still holds something
            if fs::remove_dir(&dir).is_err() {
                break;
            }
            above = dir.parent().map(Path::to_owned);
        }
        Ok(())
    }

    pub fn discard(&self, unit: &str) -> Result<()> {
        let Some((base, name)) = worktree_of(unit).filter(|_| valid_unit(unit)) else {
            bail!("{unit} is no worktree");
        };
        let path = self.path(unit);
        if path.exists() {
            fs::remove_dir_all(&path).with_context(|| format!("removing {}", path.display()))?;
            info!("workspace: removed {}", path.display());
        }
        let mut above = path.parent();
        while let Some(dir) = above.filter(|dir| *dir != self.root && dir.starts_with(&self.root)) {
            // NOTE: refuses a directory that still holds something
            if fs::remove_dir(dir).is_err() {
                break;
            }
            above = dir.parent();
        }
        if self.exists(base) {
            let store = self.path(base);
            let tips = git_ok(
                &[
                    "for-each-ref",
                    "--format=%(refname)",
                    &format!("{TIPS_REFS}/"),
                ],
                Some(&store),
            )?;
            for tip in tips.lines() {
                let kept_for = tip
                    .strip_prefix(TIPS_REFS)
                    .and_then(|rest| rest.strip_prefix('/'))
                    .and_then(|rest| rest.split_once("/store/"));
                if kept_for.is_some_and(|(host, worktree)| !host.contains('/') && worktree == name)
                {
                    git_ok(&["update-ref", "-d", tip], Some(&store))?;
                }
            }
        }
        self.sizes_stale();
        Ok(())
    }

    /// The next `sizes()` measures again (a push landed).
    pub fn sizes_stale(&self) {
        if let Ok(mut cache) = self.sizes.lock() {
            *cache = None;
        }
    }
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// A snapshot from its record in [`Repos::history`]'s log; None for what
/// stands before the first one.
fn entry(record: &str) -> Option<HistoryEntry> {
    let fields: Vec<&str> = record.splitn(6, '\x1f').collect();
    let [commit, parents, ct, subject, body, names] = fields[..] else {
        return None;
    };
    let branch = body
        .lines()
        .find_map(|l| l.strip_prefix("branch "))
        .filter(|b| *b != "detached")
        .map(|b| b.strip_prefix("refs/heads/").unwrap_or(b).to_owned());
    // NOTE: git quotes a name with an odd character in it
    let changed = names
        .lines()
        .filter(|name| name.trim_start_matches('"').starts_with("work/"))
        .count();
    Some(HistoryEntry {
        commit: commit.to_owned(),
        host: super::snapshot::Meta::host_of(subject)
            .unwrap_or_default()
            .to_owned(),
        at: ct.trim().parse::<i64>().unwrap_or(0) * 1000,
        merge: parents.contains(' '),
        // a first snapshot changed nothing against another
        files: if parents.is_empty() {
            0
        } else {
            changed as u64
        },
        branch,
    })
}

/// Runs git on the hub (no token, no excludes needed) and returns stdout.
fn git_ok(args: &[&str], dir: Option<&Path>) -> Result<String> {
    let mut cmd = std::process::Command::new("git");
    cmd.args(args)
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C");
    if let Some(dir) = dir {
        cmd.current_dir(dir);
    }
    let out = cmd.output().context("starting git")?;
    if !out.status.success() {
        bail!(
            "git {} failed: {}",
            args.first().unwrap_or(&""),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `ccdash gc`: `git gc --quiet` over every repository under `root`. A
/// repository whose objects another one borrows (a worktree's from its
/// repository's) is packed but never pruned: what it no longer reaches
/// itself may be all that holds the borrower's history together.
///
/// # Errors
///
/// A repository's gc fails (the others still ran).
pub fn gc(root: &Path) -> Result<()> {
    let mut repos = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if !path.is_dir() || entry.file_name() == ".hooks" {
                continue;
            }
            if path.extension().is_some_and(|e| e == "git") && path.join("HEAD").is_file() {
                repos.push(path);
            } else {
                stack.push(path);
            }
        }
    }
    let real = |p: PathBuf| fs::canonicalize(&p).unwrap_or(p);
    let lent: BTreeSet<PathBuf> = repos
        .iter()
        .flat_map(|repo| {
            let objects = repo.join("objects");
            fs::read_to_string(objects.join("info/alternates"))
                .unwrap_or_default()
                .lines()
                .map(|line| real(objects.join(line.trim())))
                .collect::<Vec<_>>()
        })
        .collect();
    let mut failed = Vec::new();
    let count = repos.len();
    for path in repos {
        let args: &[&str] = if lent.contains(&real(path.join("objects"))) {
            &["-c", "gc.pruneExpire=never", "gc", "--quiet"]
        } else {
            &["gc", "--quiet"]
        };
        if let Err(e) = git_ok(args, Some(&path)) {
            failed.push(format!("{}: {e:#}", path.display()));
        }
        prune_incoming(&path.join("objects"));
    }
    println!("{count} repositories collected");
    if !failed.is_empty() {
        bail!("{} failed:\n{}", failed.len(), failed.join("\n"));
    }
    Ok(())
}

/// Quarantine directories of pushes that never finished (`incoming-*`,
/// a day old) are removed; `git gc` leaves them alone.
fn prune_incoming(objects: &Path) {
    let day = std::time::Duration::from_secs(86_400);
    for entry in fs::read_dir(objects).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > day);
        if name.starts_with("incoming-") && old {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// The pre-receive guard: on `refs/sync/<host>`, a commit with more than
/// one parent is accepted only if every extra parent is the current tip
/// of another host's ref (the compare-and-swap that stops three hosts
/// merging the same pair at once from ping-ponging), or if the commit is
/// already on the hub as another host's tip or behind it (a snapshot
/// taken over as is). Refused pushes get the tips on stderr as
/// `ccdash-tip <host> <sha>` lines.
pub fn pre_receive() -> i32 {
    let stdin = std::io::stdin();
    let mut updates: Vec<(String, String, String)> = Vec::new();
    for line in stdin.lock().lines().map_while(Result::ok) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if let [old, new, name] = parts[..] {
            updates.push((old.to_owned(), new.to_owned(), name.to_owned()));
        }
    }
    let tips = match git_ok(
        &[
            "for-each-ref",
            "--format=%(refname)%00%(objectname)",
            &format!("{SYNC_REFS}/"),
        ],
        None,
    ) {
        Ok(out) => out,
        Err(e) => {
            eprintln!("ccdash-refused: {e:#}");
            return 1;
        }
    };
    let current: HashMap<String, String> = tips
        .lines()
        .filter_map(|l| {
            let (name, sha) = l.split_once('\0')?;
            Some((name.to_owned(), sha.to_owned()))
        })
        .collect();
    let mut stderr = std::io::stderr();
    for (old, new, name) in &updates {
        let Some(host) = name.strip_prefix(&format!("{SYNC_REFS}/")) else {
            continue;
        };
        if host.contains('/') || new.chars().all(|c| c == '0') {
            continue;
        }
        let parents = match git_ok(&["rev-list", "--parents", "-n", "1", new], None) {
            Ok(out) => out
                .split_whitespace()
                .skip(1)
                .map(str::to_owned)
                .collect::<Vec<_>>(),
            Err(e) => {
                let _ = writeln!(stderr, "ccdash-refused: {e:#}");
                return 1;
            }
        };
        if parents.len() < 2 {
            continue;
        }
        let others: HashMap<&str, &str> = current
            .iter()
            .filter(|(n, _)| n.as_str() != name)
            .filter_map(|(n, sha)| {
                let h = n.strip_prefix(&format!("{SYNC_REFS}/"))?;
                (!h.contains('/')).then_some((h, sha.as_str()))
            })
            .collect();
        // NOTE: another host's merge commit, taken over as this host's
        // snapshot, is on the hub already (it or a descendant is that host's tip)
        let adopted = others.values().any(|tip| {
            *tip == new
                || std::process::Command::new("git")
                    .args(["merge-base", "--is-ancestor", new, tip])
                    .stdin(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
        });
        if adopted {
            continue;
        }
        for parent in &parents[1..] {
            // NOTE: a parent on the pusher's own old chain is fine (a re-merge)
            if parent == old || others.values().any(|tip| *tip == parent) {
                continue;
            }
            let _ = writeln!(
                stderr,
                "ccdash-refused: {name} merges {} which is not another host's current tip",
                &parent[..8.min(parent.len())]
            );
            for (h, tip) in &others {
                let _ = writeln!(stderr, "ccdash-tip {h} {tip}");
            }
            return 1;
        }
    }
    0
}

// ---------------------------------------------------------------------------
// smart HTTP

/// The host a collector token names, on every `/git/` request.
#[derive(Clone)]
struct Host(String);

/// What the routes share.
#[derive(Clone)]
pub struct GitState {
    pub repos: Arc<Repos>,
    /// Tells the core about a receive-pack that ran.
    pub cmds: mpsc::Sender<Cmd>,
}

/// The `/git/` routes: `/{unit}.git/info/refs`, `/{unit}.git/git-upload-pack`,
/// `/{unit}.git/git-receive-pack`, each behind a collector token.
pub fn routes<S>(state: GitState, tokens: Tokens) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/{*rest}", any(git_route))
        .layer(middleware::from_fn_with_state(tokens, collector_auth))
        .with_state(state)
}

async fn collector_auth(
    State(tokens): State<Tokens>,
    mut request: Request,
    next: Next,
) -> Response {
    let given = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::to_owned);
    let Some(host) = given.and_then(|t| tokens.host_of(&t)) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    request.extensions_mut().insert(Host(host));
    next.run(request).await
}

fn text(status: StatusCode, message: impl Into<String>) -> Response {
    (status, message.into()).into_response()
}

async fn git_route(
    State(state): State<GitState>,
    Extension(Host(host)): Extension<Host>,
    AxPath(rest): AxPath<String>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let Some((unit, tail)) = rest.split_once(".git/") else {
        return text(StatusCode::NOT_FOUND, "not a repository path");
    };
    if !valid_unit(unit) || !valid_host(&host) {
        return text(StatusCode::BAD_REQUEST, "bad unit or host");
    }
    let query = uri.query().unwrap_or_default();
    let service = match (method.as_str(), tail) {
        ("GET", "info/refs") => query
            .split('&')
            .find_map(|kv| kv.strip_prefix("service="))
            .unwrap_or_default()
            .to_owned(),
        ("POST", "git-upload-pack") => "git-upload-pack".into(),
        ("POST", "git-receive-pack") => "git-receive-pack".into(),
        ("GET", "HEAD") => "git-upload-pack".into(),
        _ => return text(StatusCode::NOT_FOUND, "not a smart HTTP endpoint"),
    };
    if !matches!(service.as_str(), "git-upload-pack" | "git-receive-pack") {
        return text(StatusCode::FORBIDDEN, "dumb HTTP is not served");
    }
    let receiving = service == "git-receive-pack";
    let repos = state.repos.clone();
    let unit_owned = unit.to_owned();
    let ready = tokio::task::spawn_blocking(move || {
        if receiving {
            repos.ensure(&unit_owned).map(|_| true)
        } else {
            Ok(repos.exists(&unit_owned))
        }
    })
    .await;
    match ready {
        Ok(Ok(true)) => {}
        Ok(Ok(false)) => return text(StatusCode::NOT_FOUND, "the hub has no such unit yet"),
        Ok(Err(e)) => {
            warn!("workspace: preparing {unit}: {e:#}");
            return text(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"));
        }
        Err(_) => return text(StatusCode::INTERNAL_SERVER_ERROR, "join"),
    }

    let started = Instant::now();
    let mut cmd = tokio::process::Command::new("git");
    cmd.arg("http-backend")
        .env("GIT_PROJECT_ROOT", &state.repos.root)
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("PATH_INFO", format!("/{unit}.git/{tail}"))
        .env("QUERY_STRING", query)
        .env("REQUEST_METHOD", method.as_str())
        .env("REMOTE_USER", &host)
        .env("REMOTE_ADDR", "127.0.0.1")
        .env("GATEWAY_INTERFACE", "CGI/1.1")
        .env("SERVER_PROTOCOL", "HTTP/1.1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .current_dir(&state.repos.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (name, env) in [
        (header::CONTENT_TYPE, "CONTENT_TYPE"),
        (header::CONTENT_LENGTH, "CONTENT_LENGTH"),
        (header::CONTENT_ENCODING, "HTTP_CONTENT_ENCODING"),
    ] {
        if let Some(v) = headers.get(&name).and_then(|v| v.to_str().ok()) {
            cmd.env(env, v);
        }
    }
    if let Some(v) = headers.get("git-protocol").and_then(|v| v.to_str().ok()) {
        cmd.env("HTTP_GIT_PROTOCOL", v);
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            warn!("workspace: starting git http-backend: {e}");
            return text(StatusCode::INTERNAL_SERVER_ERROR, "git is not available");
        }
    };
    let mut stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    // the request body streams into the backend
    let feeder = tokio::spawn(async move {
        let mut bytes: u64 = 0;
        let mut stream = body.into_data_stream();
        if let Some(mut stdin) = stdin.take() {
            while let Some(chunk) = stream.next().await {
                let Ok(chunk) = chunk else { break };
                bytes += chunk.len() as u64;
                if stdin.write_all(&chunk).await.is_err() {
                    break;
                }
            }
            let _ = stdin.shutdown().await;
        }
        bytes
    });
    let errors = tokio::spawn(async move {
        let mut text = String::new();
        if let Some(mut stderr) = stderr {
            let _ = stderr.read_to_string(&mut text).await;
        }
        text
    });

    // NOTE: http-backend prints its headers before the service reads the
    // request; a proxy that sees response headers while it is still sending
    // the body (nginx, HTTP/2) resets the stream. The whole body goes in
    // first; receive-pack and upload-pack write nothing before they have it.
    let bytes = feeder.await.unwrap_or(0);

    // the CGI headers, then the body as it comes
    let Some(stdout) = stdout else {
        return text(StatusCode::INTERNAL_SERVER_ERROR, "no stdout");
    };
    let mut reader = BufReader::new(stdout);
    let mut status = StatusCode::OK;
    let mut response_headers = HeaderMap::new();
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line).await {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => {
                warn!("workspace: reading git http-backend: {e}");
                return text(StatusCode::BAD_GATEWAY, "git http-backend failed");
            }
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("Status") {
            if let Some(code) = value.split(' ').next().and_then(|c| c.parse::<u16>().ok()) {
                status = StatusCode::from_u16(code).unwrap_or(StatusCode::OK);
            }
        } else if let (Ok(name), Ok(value)) = (
            header::HeaderName::from_bytes(name.trim().as_bytes()),
            HeaderValue::from_str(value),
        ) {
            response_headers.insert(name, value);
        }
    }
    let first = Bytes::copy_from_slice(reader.buffer());
    let mut stdout = reader.into_inner();
    let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(16);
    let cmds = state.cmds.clone();
    let (unit_owned, host_owned) = (unit.to_owned(), host.clone());
    let failed_status = !status.is_success();
    tokio::spawn(async move {
        let mut bytes_out = first.len() as u64;
        if !first.is_empty() && tx.send(Ok(first)).await.is_err() {
            return;
        }
        let mut buf = vec![0u8; 64 << 10];
        loop {
            match stdout.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    bytes_out += n as u64;
                    if tx
                        .send(Ok(Bytes::copy_from_slice(&buf[..n])))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e)).await;
                    break;
                }
            }
        }
        drop(tx);
        let exit = child.wait().await;
        let err_text = errors.await.unwrap_or_default();
        let ok = exit.as_ref().is_ok_and(|s| s.success()) && !failed_status;
        if !ok || !err_text.trim().is_empty() {
            debug!(
                "workspace: git http-backend for {unit_owned} ({service}) exited {exit:?}: {}",
                err_text.trim()
            );
        }
        let _ = cmds
            .send(Cmd::WorkspaceTransfer {
                host: host_owned.clone(),
                unit: unit_owned.clone(),
                kind: if receiving { "push" } else { "fetch" }.into(),
                bytes_in: bytes,
                bytes_out,
                ms: started.elapsed().as_millis() as u64,
                ok,
            })
            .await;
        if receiving && ok && method == Method::POST {
            let _ = cmds
                .send(Cmd::WorkspacePushed {
                    unit: unit_owned,
                    host: host_owned,
                    bytes,
                })
                .await;
        }
    });
    let mut response = Response::new(Body::from_stream(ReceiverStream::new(rx)));
    *response.status_mut() = status;
    *response.headers_mut() = response_headers;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
}

/// What a host reported last, kept by the core.
#[derive(Debug, Clone, Default)]
pub struct Reported {
    pub status: super::WorkspaceStatus,
    pub units: HashMap<String, UnitStatus>,
    pub at: i64,
}

#[cfg(test)]
mod tests;
