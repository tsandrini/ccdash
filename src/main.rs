//! The `ccdash` binary: the command line over the collector's and the hub's
//! crates.

#[cfg(windows)]
use ccdash_collector::{actions, win};
use ccdash_collector::{ask, channel, client, collector, emit};
use ccdash_core::{config, report, util, version, wire, worktrees};
// NOTE: the protocol's tests name them
#[cfg(test)]
use ccdash_core::{completion, directory, fsx, model, visibility};
#[cfg(test)]
use ccdash_hub::harness;
use ccdash_hub::{demo, hub, knowledge, permissions, store, tokens, workspace};

// NOTE: the tests of the link start a hub and a collector, so they are the binary's
#[cfg(test)]
mod protocol {
    pub use ccdash_core::protocol::*;

    mod link_tests;
    mod recorded;
}

// NOTE: the workspace's manifest is the binary's own, so its test is here
#[cfg(test)]
mod manifest {
    /// The crate of the `derive(TS)` that emits nothing, as `members` names it.
    const NO_TS: &str = "crates/no-ts";

    /// `default-members` leaves the derive's crate out: as a target of its
    /// own it is one build for `cargo build` and another for `cargo test`,
    /// and so is every library, since each depends on it.
    #[test]
    fn default_members_leave_no_ts_out() {
        let manifest: toml::Table = include_str!("../Cargo.toml").parse().unwrap();
        let list = |key: &str| -> Vec<&str> {
            manifest["workspace"]
                .get(key)
                .and_then(toml::Value::as_array)
                .map(|list| list.iter().filter_map(toml::Value::as_str).collect())
                .unwrap_or_default()
        };
        assert!(
            list("members").contains(&NO_TS),
            "{NO_TS} is no member any more: this test holds the wrong path"
        );
        // NOTE: a pattern (`crates/*`) takes the crate in without naming it
        let taken_in = list("default-members")
            .into_iter()
            .find(|member| *member == NO_TS || member.contains(['*', '?', '[']));
        if let Some(entry) = taken_in {
            panic!(
                "`default-members` in Cargo.toml takes {NO_TS} in (\"{entry}\"): every library \
                would be built twice, once for `cargo build` and once for `cargo test`. \
                List the crates with code by name, without it"
            );
        }
    }
}

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

use crate::{
    config::{CollectorConfig, HubConfig},
    wire::Source,
};

#[derive(Parser)]
#[command(version = version(), about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the hub: store, web UI, API, collector links, notifications
    /// (Linux only).
    Hub {
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Run the collector for this machine, reporting to the hub.
    Collector {
        #[arg(long)]
        config: Option<PathBuf>,
        /// Start it again with no console window, its log in
        /// `%LOCALAPPDATA%\ccdash\state\collector.log`, and return.
        #[cfg(windows)]
        #[arg(long)]
        background: bool,
    },
    /// Look at a daemon's configuration file without starting anything.
    Config {
        #[command(subcommand)]
        what: Config,
    },
    /// Claude Code hook: forward the hook payload on stdin to the collector.
    Emit,
    /// Claude Code PermissionRequest hook: hold the prompt open so ccdash can
    /// answer it, alongside the terminal dialog.
    Ask,
    /// Statusline wrapper: forward stdin to the collector, then run COMMAND on it.
    Tee {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// List this machine's sessions as the hub sees them.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Focus a session's window, or attach to a background session.
    Open {
        /// Session id, background short id, or unique id prefix.
        id: String,
    },
    /// Rename a session; Claude Code adopts the title at its next prompt.
    Rename {
        /// Session id, background short id, or unique id prefix.
        id: String,
        #[arg(required = true, trailing_var_arg = true)]
        title: Vec<String>,
    },
    /// Send a message to a session, as if typed into it (needs the ccdash channel).
    Reply {
        /// Session id, background short id, or unique id prefix.
        id: String,
        #[arg(required = true, trailing_var_arg = true)]
        text: Vec<String>,
    },
    /// MCP server for Claude Code's `--channels`: relays replies from
    /// ccdash into the session.
    Channel,
    /// Print the web UI address; with a hub config, a pairing link for one
    /// new device (good for an hour, revoked in Settings › Devices).
    Url {
        #[arg(long)]
        config: Option<PathBuf>,
        /// Read the hub configuration and mint a device token through its
        /// store (default: this machine's collector config, no token).
        #[arg(long)]
        hub: bool,
        /// Also print a QR code to scan with the phone.
        #[arg(long)]
        qr: bool,
        /// How Settings › Devices names the new device (with --hub).
        #[arg(long, default_value = tokens::DEFAULT_LABEL)]
        label: String,
    },
    /// Load data into the hub's database.
    Import {
        #[command(subcommand)]
        what: Import,
    },
    /// Copy the hub's database through the backup API and check the copy.
    Backup {
        #[arg(long)]
        config: Option<PathBuf>,
        /// Where the copy goes (replaced atomically).
        dest: PathBuf,
    },
    /// Try a new version on a copy: copy the hub's database FILE to COPY
    /// and bring the copy up to this version's schema, as the hub does with
    /// its own when it starts. FILE is only read.
    Migrate {
        /// A hub's database or a backup of one.
        file: PathBuf,
        /// Where the copy goes (replaced).
        copy: PathBuf,
    },
    /// Run `git gc` over the hub's workspace repositories (nightly).
    Gc {
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// The workspace sync on this machine: where every unit stands,
    /// resync, init a new machine, adopt existing copies.
    Workspace {
        #[command(subcommand)]
        what: Workspace,
    },
    /// The worktrees of the repositories here: make one for a task, list
    /// them, remove one whose work has landed.
    Worktree {
        #[command(subcommand)]
        what: Worktree,
    },
    /// HTML reports: build one in the shared design, publish one to the hub.
    Report {
        #[command(subcommand)]
        what: Report,
    },
    /// The hub's `pre-receive` hook (run by git, not by hand): a merge
    /// snapshot must build on the other hosts' current tips.
    #[command(hide = true)]
    PreReceive,
    /// A hub on a made-up workspace with two stand-in machines, to try the
    /// panel or take screenshots: a fresh database each run, nothing real
    /// (Linux only).
    Demo {
        /// Where its database and files go (made, or emptied when an earlier
        /// demo made it; default: a `ccdash-demo` temporary directory).
        #[arg(long)]
        dir: Option<PathBuf>,
        #[arg(long, default_value = "127.0.0.1:7840")]
        listen: std::net::SocketAddr,
        /// Also takes a real collector announcing HOST, with the demo's
        /// token (the `token` file in its directory): a dev rig, see
        /// `just rig`.
        #[arg(long, value_name = "HOST")]
        collector: Option<String>,
        /// Web Push on, with a key pair of the demo's own in its
        /// directory: a browser that turns push on is notified of the
        /// demo's sessions (`just rig up --push`).
        #[arg(long)]
        push: bool,
    },
    /// Ends Claude Code process PID and everything under it from inside its
    /// console, then turns off the terminal modes it left on (run by the
    /// collector's stop, not by hand).
    #[cfg(windows)]
    #[command(hide = true)]
    EndTree { pid: u32 },
    /// What only a Windows workstation has: `setup` installs ccdash for
    /// this user, `tray` runs the collector under an icon in the taskbar,
    /// `update` puts the build the hub's protocol calls for in place.
    #[cfg(windows)]
    #[command(subcommand)]
    Win(win::Command),
    /// Write every note of the hub's database as markdown with frontmatter:
    /// `<dir>/<workspace>/<kind>/<slug>.md`. Reads the database directly,
    /// so it works on a backup copy too.
    Export {
        #[arg(long)]
        config: Option<PathBuf>,
        /// A database file to read instead of the configured one.
        #[arg(long)]
        db: Option<PathBuf>,
        dir: PathBuf,
    },
}

#[derive(Subcommand)]
enum Config {
    /// Read FILE as the hub's or the collector's configuration and fail on
    /// what the daemon would only warn of at its start: a key it does not
    /// know (a typo, a key in the wrong table, one of another version of
    /// ccdash). A value of the wrong type fails here as it fails there.
    /// The NixOS and Home Manager modules run it when they build the file.
    Check {
        /// Whose configuration FILE is.
        daemon: Daemon,
        file: PathBuf,
    },
}

/// The two daemons that read a configuration file.
#[derive(Clone, Copy, clap::ValueEnum)]
enum Daemon {
    Hub,
    Collector,
}

#[derive(Subcommand)]
enum Workspace {
    /// Every unit with its state (or one unit).
    Status {
        unit: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Fetch and snapshot everything (or one unit) again, changed remotes
    /// and upstreams included; adds those the other machines' snapshots
    /// carry and this copy lacks.
    Resync { unit: Option<String> },
    /// A new machine: create every unit the hub has and this one lacks.
    Init,
    /// An existing copy of the workspace: take the first snapshot of the
    /// units that exist here and on the hub, then merge.
    Adopt {
        unit: Option<String>,
        /// Which side wins outright instead of merging: `mine` (this
        /// machine's content replaces the hub's) or `hub` (the hub's
        /// content replaces this copy). A stale copy adopts with `hub`,
        /// the freshest one with `mine`.
        #[arg(long, value_parser = ["mine", "hub"])]
        prefer: Option<String>,
    },
}

#[derive(Subcommand)]
enum Worktree {
    /// Make the worktree of a task at `<repo>/.claude/worktrees/<task>`, on
    /// a branch of that name, and set it up to run. One that exists is
    /// left as it is.
    New {
        /// The repository's directory (`.` for the one here).
        repo: PathBuf,
        /// Names the directory and the branch.
        task: String,
        /// What a new branch starts from (default: the repository's HEAD).
        #[arg(long)]
        base: Option<String>,
    },
    /// The worktrees of the repositories at and directly under a
    /// directory (default: here).
    List {
        dir: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Remove a task's worktree and its branch. One that holds uncommitted
    /// files, or commits the repository's checkout lacks, stays; so does
    /// one a process runs in, or with files that cannot be deleted.
    Remove {
        repo: PathBuf,
        task: String,
        /// Remove it with whatever it holds. Not for a session: only a
        /// person discards work.
        #[arg(long)]
        discard: bool,
        /// Ask the processes that run in it to end first. Not for a
        /// session, which ends what it started itself.
        #[arg(long)]
        stop: bool,
    },
    /// Bring a task's changes into the repository's own checkout, as
    /// uncommitted changes that follow the worktree: for the dev server
    /// that runs there. One at a time per repository; never over the
    /// checkout's own changes. Not for a session.
    Try {
        /// The repository's directory (`.` for the one here).
        repo: PathBuf,
        task: String,
    },
    /// Take what is tried in a repository out of its checkout again: the
    /// files go back to what its commit has; one changed there since is
    /// left as it is. Not for a session.
    Back {
        /// The repository's directory (`.` for the one here).
        repo: PathBuf,
    },
}

#[derive(Subcommand)]
enum Import {
    /// A single-host ccdash database (events, samples, sessions…), rows
    /// keeping their host. Safe to repeat.
    Db {
        #[arg(long)]
        config: Option<PathBuf>,
        /// The database to read, e.g. a copy of `~/.local/state/ccdash/ccdash.db`.
        source: PathBuf,
    },
    /// A workspace's `.claude/memory` directory, or one of its
    /// subdirectories: one memory note per file, keyed by its `name`, titled
    /// by its `MEMORY.md`/`INDEX.md` line, sent to the hub through this
    /// machine's collector. Safe to repeat: the hub keeps a note it changed
    /// after the file.
    Memory { dir: PathBuf },
    /// A markdown file: the file as a document and, unless `--doc`, its
    /// checkboxes as issues and its `## Log` entries as progress notes.
    /// Safe to repeat.
    Plan {
        file: PathBuf,
        /// The repo directory name the plan is about (default: none).
        #[arg(long)]
        project: Option<String>,
        /// The document's slug (default: the file stem, prefixed with its
        /// directory when that is not `plans`).
        #[arg(long)]
        slug: Option<String>,
        /// The document only: no issues, no progress notes.
        #[arg(long)]
        doc: bool,
    },
}

#[derive(Subcommand)]
enum Report {
    /// Wrap an HTML body fragment (sections under h2/h3 headings, tables,
    /// figures, tiles) in the report chrome the `ccdash:report` skill
    /// describes: top bar, contents, theme switch, numbered headings.
    /// Headings get ids. Refuses a body that fetches anything from the
    /// network.
    Build {
        /// The body fragment (`-` reads stdin).
        body: PathBuf,
        /// The report's title.
        #[arg(long)]
        title: String,
        /// The date shown (default: today, YYYY-MM-DD).
        #[arg(long)]
        date: Option<String>,
        /// Where the report goes.
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Publish a report to the hub through this machine's collector: the
    /// hub keeps the file, the panel shows it, and a `report` note with
    /// the abstract joins the workspace's knowledge (the workspace is the
    /// current directory's).
    Publish {
        /// The report (built with `build`).
        file: PathBuf,
        /// Title (default: the file's <title>).
        #[arg(long)]
        title: Option<String>,
        /// The note's slug (default: from the title).
        #[arg(long)]
        slug: Option<String>,
        /// One line for lists.
        #[arg(long)]
        summary: Option<String>,
        /// The abstract, markdown.
        #[arg(
            long,
            conflicts_with = "body_file",
            required_unless_present = "body_file"
        )]
        body: Option<String>,
        /// The abstract, read from a markdown file.
        #[arg(long)]
        body_file: Option<PathBuf>,
        /// The project (a repo directory name; default: the directory's).
        #[arg(long)]
        project: Option<String>,
        /// When the report was made, YYYY-MM-DD (default: today).
        #[arg(long)]
        date: Option<String>,
    },
    /// Re-wrap every published report `build` made in the current chrome,
    /// on the hub: a change to the template (the text size switch, say)
    /// reaches published reports only this way, the chrome being baked into
    /// each file. The file replaced is copied first to
    /// `<reports dir>/.archive/<date>/<workspace>/<slug>.html`; the note's
    /// size and hash follow, its version and dates stay. Imported pages of
    /// their own design are left alone. `--dry-run` only lists.
    Rebuild {
        #[arg(long)]
        config: Option<PathBuf>,
        /// A database file instead of the configured one.
        #[arg(long)]
        db: Option<PathBuf>,
        /// Where the replaced files go (default: `.archive/<date>` under
        /// the reports directory).
        #[arg(long)]
        archive: Option<PathBuf>,
        /// List what would change, change nothing.
        #[arg(long)]
        dry_run: bool,
        /// Only these reports, as `workspace/slug` (or a slug alone).
        only: Vec<String>,
    },
    /// Bring older reports in: every `.html` under the paths (directories
    /// are walked; node_modules, target, build and the like skipped) that is
    /// a self-contained HTML document is published through the collector,
    /// titled by its <title>, dated by its modification time, with an
    /// abstract naming where it came from and its sections. Files that fetch
    /// from the network are listed and skipped. `--dry-run` only lists.
    Import {
        /// Files or directories to look through.
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// List what would be published, publish nothing.
        #[arg(long)]
        dry_run: bool,
        /// The project every report goes under (default: the directory's).
        #[arg(long)]
        project: Option<String>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Emit => return exit(emit::run(Source::Hook, &[])),
        Command::Ask => return exit(ask::run()),
        Command::Tee { command } => return exit(emit::run(Source::Statusline, &command)),
        Command::Hub { config } => {
            logging();
            hub_here("the hub")
                .and_then(|()| config::load::<HubConfig>(config))
                .and_then(hub::run)
        }
        #[cfg(windows)]
        Command::Collector {
            config,
            background: true,
        } => collector::background(config),
        Command::Collector { config, .. } => {
            logging();
            config::load::<CollectorConfig>(config).and_then(collector::run)
        }
        Command::Config {
            what: Config::Check { daemon, file },
        } => match daemon {
            Daemon::Hub => config::check::<HubConfig>(&file),
            Daemon::Collector => config::check::<CollectorConfig>(&file),
        }
        .map(|()| println!("{}: nothing the daemon does not know", file.display())),
        Command::Status { json } => client::status(json),
        Command::Open { id } => client::open(&id),
        Command::Rename { id, title } => client::rename(&id, &title.join(" ")),
        Command::Reply { id, text } => client::reply(&id, &text.join(" ")),
        Command::Channel => channel::run(),
        Command::Url {
            config,
            hub,
            qr,
            label,
        } => print_url(config, hub, qr, &label),
        Command::Import {
            what: Import::Db { config, source },
        } => import_db(config, &source),
        Command::Import {
            what: Import::Memory { dir },
        } => std::path::absolute(&dir)
            .map_err(Into::into)
            .and_then(|dir| Ok((hub::import::memory_dir(&dir)?, dir)))
            .and_then(|(notes, dir)| client::import(&dir, notes)),
        Command::Import {
            what:
                Import::Plan {
                    file,
                    project,
                    slug,
                    doc,
                },
        } => std::path::absolute(&file)
            .map_err(Into::into)
            .and_then(|file| {
                let notes =
                    hub::import::plan_file(&file, project.as_deref(), slug.as_deref(), doc)?;
                Ok((notes, file))
            })
            .and_then(|(notes, file)| client::import(&file, notes)),
        Command::Backup { config, dest } => config::load::<HubConfig>(config)
            .and_then(|cfg| hub::backup::backup(&cfg.store_path(), &dest)),
        Command::Migrate { file, copy } => hub::backup::rehearse(&file, &copy).map(|done| {
            println!(
                "{}: version {}, brought to {} in {:.1} s",
                copy.display(),
                done.from,
                done.to,
                done.took.as_secs_f64()
            );
        }),
        Command::Gc { config } => config::load::<HubConfig>(config)
            .and_then(|cfg| workspace::hub::gc(&cfg.sync_dir().join("workspace"))),
        Command::Workspace { what } => match what {
            Workspace::Status { unit, json } => {
                client::workspace("status", unit.as_deref(), None, json)
            }
            Workspace::Resync { unit } => client::workspace("resync", unit.as_deref(), None, false),
            Workspace::Init => client::workspace("init", None, None, false),
            Workspace::Adopt { unit, prefer } => {
                client::workspace("adopt", unit.as_deref(), prefer.as_deref(), false)
            }
        },
        Command::Worktree { what } => worktree(what),
        Command::Report { what } => match what {
            Report::Build {
                body,
                title,
                date,
                output,
            } => report_build(&body, &title, date.as_deref(), &output),
            Report::Import {
                paths,
                dry_run,
                project,
            } => report_import(&paths, dry_run, project.as_deref()),
            Report::Rebuild {
                config,
                db,
                archive,
                dry_run,
                only,
            } => report_rebuild(config, db, archive, &only, dry_run),
            Report::Publish {
                file,
                title,
                slug,
                summary,
                body,
                body_file,
                project,
                date,
            } => std::path::absolute(&file)
                .map_err(Into::into)
                .and_then(|file| {
                    let body = match body_file {
                        Some(path) => std::fs::read_to_string(&path)
                            .with_context(|| format!("reading {}", path.display()))?,
                        None => body.unwrap_or_default(),
                    };
                    client::tool(
                        collector::reports::TOOL,
                        serde_json::json!({
                            "path": file,
                            "title": title,
                            "slug": slug,
                            "summary": summary,
                            "body": body,
                            "project": project,
                            "date": date,
                        }),
                    )
                }),
        },
        Command::PreReceive => return exit(workspace::hub::pre_receive()),
        #[cfg(windows)]
        Command::EndTree { pid } => actions::end_tree_in_console(pid),
        #[cfg(windows)]
        Command::Win(command) => win::run(command),
        Command::Export { config, db, dir } => export(config, db, &dir),
        Command::Demo {
            dir,
            listen,
            collector,
            push,
        } => {
            logging();
            hub_here("ccdash demo, a hub,")
                .and_then(|()| demo::run(dir, listen, collector.as_deref(), push))
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ccdash: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn exit(code: i32) -> ExitCode {
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// The hub runs on Linux only, and so does the demo: a Windows machine is
/// a workstation, its collector reporting to a hub elsewhere.
fn hub_here(what: &str) -> Result<()> {
    if cfg!(windows) {
        anyhow::bail!(
            "{what} runs on Linux only: on Windows run the collector, against a hub on Linux"
        );
    }
    Ok(())
}

fn logging() {
    let builder = tracing_subscriber::fmt().with_env_filter(
        EnvFilter::try_from_env("CCDASH_LOG").unwrap_or_else(|_| EnvFilter::new("info")),
    );
    // NOTE: no journal on Windows: a redirected stderr is the log file itself
    if cfg!(windows) && !std::io::IsTerminal::is_terminal(&std::io::stderr()) {
        builder.with_ansi(false).init();
    } else {
        builder.without_time().init();
    }
}

/// The hub's web address: with a fresh device token minted in the hub's
/// store (`--hub`, on the hub), or just the address a collector reports
/// to.
fn print_url(config: Option<PathBuf>, hub: bool, qr: bool, label: &str) -> Result<()> {
    let url = if hub {
        let cfg: HubConfig = config::load(config)?;
        let label = tokens::label(label).context("the label is empty")?;
        let conn = store::open_writer(&cfg.store_path())?;
        let (_, secret) = tokens::mint(&conn, &label, &permissions::Grant::OWNER, util::now_ms())?;
        eprintln!(
            "A pairing link for one device, good for an hour; revoke it in Settings › Devices."
        );
        util::web_url(&cfg.public_url(), &secret)
    } else {
        let cfg: CollectorConfig = config::load(config)?;
        let base = cfg
            .hub
            .url
            .trim_end_matches("/collect")
            .replacen("wss://", "https://", 1)
            .replacen("ws://", "http://", 1);
        if base.is_empty() {
            anyhow::bail!("hub.url is not set; run with --hub on the hub for the token link");
        }
        base
    };
    if qr {
        println!("{}", util::qr_text(&url)?);
    }
    println!("{url}");
    Ok(())
}

fn export(config: Option<PathBuf>, db: Option<PathBuf>, dir: &Path) -> Result<()> {
    let cfg = config::load::<HubConfig>(config)?;
    let path = db.unwrap_or_else(|| cfg.store_path());
    let conn = rusqlite::Connection::open_with_flags(
        &path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("opening {}", path.display()))?;
    let reports = cfg.reports_dir();
    let n = knowledge::export(&conn, dir, reports.is_dir().then_some(reports.as_path()))?;
    println!("{n} notes written under {}", dir.display());
    Ok(())
}

/// `ccdash report import`: older reports found under `paths`, published
/// one by one (or only listed with `dry_run`).
fn report_import(paths: &[PathBuf], dry_run: bool, project: Option<&str>) -> Result<()> {
    let files = report::find_html(paths)?;
    if files.is_empty() {
        anyhow::bail!("no .html files under the given paths");
    }
    let (mut published, mut skipped, mut failed) = (0, 0, 0);
    for file in &files {
        let Some(found) = report::inspect(file)? else {
            println!("skip     {}: not an HTML document", file.display());
            skipped += 1;
            continue;
        };
        if !found.problems.is_empty() {
            println!(
                "skip     {} ({}): {}",
                file.display(),
                found.title,
                found.problems.join("; ")
            );
            skipped += 1;
            continue;
        }
        let size = format!("{} KB", found.bytes.div_ceil(1024));
        if dry_run {
            println!(
                "would    {} ({size}, {}) as `{}`: {}",
                file.display(),
                found.date,
                found.slug,
                found.title
            );
            continue;
        }
        match client::tool_text(
            collector::reports::TOOL,
            serde_json::json!({
                "path": file,
                "title": found.title,
                "slug": found.slug,
                "summary": found.summary,
                "body": found.body,
                "project": project,
                "date": found.date,
            }),
        ) {
            Ok(text) => {
                println!("ok       {}", text.lines().next().unwrap_or_default());
                published += 1;
            }
            Err(e) => {
                println!("failed   {}: {e:#}", file.display());
                failed += 1;
            }
        }
    }
    if dry_run {
        println!(
            "{} file(s) would be published, {skipped} skipped; run again without --dry-run",
            files.len() - skipped
        );
    } else {
        println!("{published} published, {skipped} skipped, {failed} failed");
    }
    Ok(())
}

/// `ccdash report rebuild`: every built report on the hub in the current
/// chrome, the old files archived.
fn report_rebuild(
    config: Option<PathBuf>,
    db: Option<PathBuf>,
    archive: Option<PathBuf>,
    only: &[String],
    dry_run: bool,
) -> Result<()> {
    let cfg = config::load::<HubConfig>(config)?;
    let path = db.unwrap_or_else(|| cfg.store_path());
    let dir = cfg.reports_dir();
    if !dir.is_dir() {
        anyhow::bail!("no reports directory at {}", dir.display());
    }
    let now = util::now_ms();
    let archive = archive.unwrap_or_else(|| dir.join(".archive").join(knowledge::ymd(now)));
    let conn = if dry_run {
        rusqlite::Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("opening {}", path.display()))?
    } else {
        store::open_writer(&path)?
    };
    let done = hub::reports::rebuild(&conn, &dir, &archive, only, dry_run, now)?;
    if done.is_empty() {
        anyhow::bail!("no report matches");
    }
    let (mut rebuilt, mut outdated) = (0, 0);
    for (workspace, slug, what) in &done {
        use hub::reports::Outcome;
        let (verb, rest) = match what {
            Outcome::Rebuilt { archived, bytes } => {
                rebuilt += 1;
                (
                    "rebuilt ",
                    format!(
                        "({} KB); the old file is at {}",
                        bytes.div_ceil(1024),
                        archived.display()
                    ),
                )
            }
            Outcome::Outdated => {
                outdated += 1;
                ("outdated", "would be rebuilt".into())
            }
            Outcome::Current => ("current ", "already in this chrome".into()),
            Outcome::Foreign => ("foreign ", "its own design, left alone".into()),
            Outcome::Missing => ("missing ", "the note has no file".into()),
        };
        println!("{verb} {workspace}/{slug}: {rest}");
    }
    if dry_run {
        println!(
            "{outdated} of {} report(s) would be rebuilt; run again without --dry-run",
            done.len()
        );
    } else {
        println!("{rebuilt} of {} report(s) rebuilt", done.len());
    }
    Ok(())
}

/// `ccdash report build`: the chrome around a body fragment.
fn report_build(body: &Path, title: &str, date: Option<&str>, output: &Path) -> Result<()> {
    let fragment = if body == Path::new("-") {
        std::io::read_to_string(std::io::stdin())?
    } else {
        std::fs::read_to_string(body).with_context(|| format!("reading {}", body.display()))?
    };
    let today = knowledge::ymd(util::now_ms());
    let html = report::build(
        &report::Meta {
            title,
            date: date.unwrap_or(&today),
        },
        &fragment,
    );
    let problems = report::check(&html);
    for p in problems.iter().filter(|p| !p.fatal) {
        eprintln!("warning: {}", p.text);
    }
    let fatal: Vec<&str> = problems
        .iter()
        .filter(|p| p.fatal)
        .map(|p| p.text.as_str())
        .collect();
    if !fatal.is_empty() {
        anyhow::bail!(
            "the report would not be self-contained:\n- {}",
            fatal.join("\n- ")
        );
    }
    if let Some(dir) = output.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(output, &html).with_context(|| format!("writing {}", output.display()))?;
    println!(
        "wrote {} ({} KB, {} sections)",
        output.display(),
        html.len().div_ceil(1024),
        report::sections(&html).len()
    );
    Ok(())
}

fn import_db(config: Option<PathBuf>, source: &Path) -> Result<()> {
    let cfg: HubConfig = config::load(config)?;
    hub::import::check(source)?;
    let added = hub::import::import(source, &cfg.store_path())
        .with_context(|| format!("importing {}", source.display()))?;
    for (table, n) in added {
        println!("{table}: {n} rows added");
    }
    Ok(())
}

/// `ccdash worktree …`: the door, from a shell.
fn worktree(what: Worktree) -> Result<()> {
    let here = std::env::current_dir()?;
    let session = std::env::var("CLAUDE_CODE_SESSION_ID")
        .ok()
        .filter(|s| !s.is_empty());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let text = match what {
        Worktree::New { repo, task, base } => {
            let repo = here.join(repo);
            runtime.block_on(worktrees::front::new(
                &repo,
                None,
                &task,
                base.as_deref(),
                session.as_deref(),
            ))?
        }
        Worktree::List { dir, json } => {
            let dir = dir.map_or_else(|| here.clone(), |dir| here.join(dir));
            if json {
                serde_json::to_string_pretty(&runtime.block_on(worktrees::front::scan(&dir)))?
            } else {
                runtime.block_on(worktrees::front::list(&dir, session.as_deref()))
            }
        }
        Worktree::Remove {
            repo,
            task,
            discard,
            stop,
        } => {
            // NOTE: `CLAUDECODE` is set in everything a Claude Code session runs
            let in_session = std::env::var_os("CLAUDECODE").is_some();
            if discard && in_session {
                bail!(
                    "a session does not discard work: remove the worktree without --discard \
                        once its work has landed, or leave it to its owner"
                );
            }
            if stop && in_session {
                bail!(
                    "a session does not end what others may have started: end what it started \
                        itself by pid, and leave the rest to the worktree's owner"
                );
            }
            let repo = here.join(repo);
            runtime.block_on(worktrees::front::remove(
                &repo,
                None,
                &task,
                worktrees::door::How { discard, stop },
            ))?
        }
        Worktree::Try { .. } | Worktree::Back { .. }
            if std::env::var_os("CLAUDECODE").is_some() =>
        {
            // NOTE: a session changes repositories in worktrees, never in their own checkout
            bail!("what is tried in a repository's own checkout is for its owner to decide");
        }
        Worktree::Try { repo, task } => {
            let repo = here.join(repo);
            let worktree = repo.join(".claude").join("worktrees").join(&task);
            if !worktree.is_dir() {
                bail!("there is no worktree {task} in {}", repo.display());
            }
            let dir = worktrees::tryout::dir();
            runtime
                .block_on(worktrees::tryout::start(&dir, &repo, &worktree))
                .map_err(anyhow::Error::msg)?
        }
        Worktree::Back { repo } => {
            let dir = worktrees::tryout::dir();
            runtime
                .block_on(worktrees::tryout::stop(&dir, &here.join(repo)))
                .map_err(anyhow::Error::msg)?
        }
    };
    println!("{text}");
    client::worktrees_changed();
    Ok(())
}
