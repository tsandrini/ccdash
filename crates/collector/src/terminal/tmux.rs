//! tmux as the keeper of shells, driven in control mode.
//!
//! A shell is a tmux session on a server of ccdash's own (`tmux -L
//! <socket>`, no configuration file), named `ccdash-<id>`. A [`Client`] is
//! one `tmux -C` process attached to it with pipes: commands go in as
//! lines, each answered by a `%begin` … `%end` block in the order they
//! were sent; what the shell's program writes comes out as `%output`
//! lines, its bytes octal-escaped; keys go in as `send-keys -H`. tmux owns
//! the pty, so the shell lives on when the client, or the collector, goes.
//!
//! What tmux insists on, learnt the hard way elsewhere:
//! - the server's options are set on the command line that creates the
//!   first session: a server started for them alone exits at once
//!   (`exit-empty`);
//! - commands chained with `;` answer one block each;
//! - `window-size` stays `latest` globally (`manual` crashes tmux 3.3a and
//!   3.5a on the next session); `resize-window` sizes one window;
//! - a pane is named by its `%id`, a window by its `@id`.

use std::{
    collections::VecDeque,
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::{mpsc, oneshot},
};
use tracing::debug;

use super::{Doing, Shell, replay};
use crate::util;

/// A one-shot tmux command (list, kill, has) answers within this.
const ONE_SHOT: Duration = Duration::from_secs(5);
/// A command over a client's pipe answers within this.
const REPLY: Duration = Duration::from_secs(5);
/// Bytes of keys in one `send-keys -H`.
const KEYS_PER_COMMAND: usize = 256;
/// Output waiting for the relay before the reader stops reading tmux.
const BACKLOG: usize = 64;
/// Lines of scrollback a shell keeps, and how many a reattach replays.
const HISTORY: u32 = 5000;
pub const REPLAY_HISTORY: u32 = 2000;
/// Between the fields of a `list-sessions` line.
const SEP: char = '\u{1f}';

/// The tmux server that keeps this machine's shells.
#[derive(Debug, Clone)]
pub struct Tmux {
    /// The tmux program.
    pub program: String,
    /// The server's socket name (`tmux -L`).
    pub socket: String,
    /// The shell new sessions start; tmux's own choice when none.
    pub shell: Option<String>,
    /// Start the server in a systemd scope of its own, so it outlives the
    /// collector's unit.
    pub scope: bool,
}

/// A shell as tmux tells of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// What it does is for the processes to say: [`Doing::Unknown`] here.
    pub shell: Shell,
    /// The first process of each of its panes: one, unless it was given
    /// more on the machine itself.
    pub pids: Vec<u32>,
    /// When something was last printed or typed in it, or a client came to
    /// it (ms). One that only stays attached does not count.
    pub used_at: i64,
}

/// A line of [`Tmux::list`], and whether it is the pane that shows.
fn pane(line: &str) -> Option<(Kept, bool)> {
    let mut fields = line.split(SEP);
    let id = fields.next()?.strip_prefix("ccdash-")?.to_owned();
    let pid = fields.next()?.parse().ok()?;
    let in_session: i64 = fields.next()?.parse().ok()?;
    let in_window: i64 = fields.next()?.parse().ok()?;
    let shown = fields.next()? == "11";
    let created: i64 = fields.next()?.parse().ok()?;
    let attached = fields.next()? != "0";
    let cwd = fields.next()?.to_owned();
    let command = fields.next()?.to_owned();
    let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    let shell = Shell {
        id,
        cwd,
        command,
        title: fields.next().and_then(some),
        session: fields.next().and_then(some),
        created_at: created * 1000,
        attached,
        doing: Doing::Unknown,
        timeout_mins: fields.next().and_then(|mins| mins.parse().ok()),
    };
    let kept = Kept {
        shell,
        pids: vec![pid],
        used_at: in_session.max(in_window) * 1000,
    };
    Some((kept, shown))
}

/// What a client's reader hands on.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// Bytes the shell's program wrote.
    Output(Vec<u8>),
    /// tmux let this client go: the shell ended, or another client took it
    /// over. Nothing follows.
    Exit,
}

/// Who waits for the next reply block.
enum Waiter {
    /// Nobody: a key press, a resize.
    Ignore,
    Reply(oneshot::Sender<Result<Vec<Vec<u8>>, String>>),
    /// As `Reply`, and output is handed on from this block's end: the
    /// screen was captured, what comes after it is new.
    ReplyThenForward(oneshot::Sender<Result<Vec<Vec<u8>>, String>>),
}

/// One `tmux -C` process attached to a shell.
pub struct Client {
    // NOTE: killed on drop, which detaches it; the shell stays
    _child: Child,
    stdin: tokio::sync::Mutex<ChildStdin>,
    waiters: Arc<Mutex<VecDeque<Waiter>>>,
    forward: Arc<AtomicBool>,
    events: Option<mpsc::Receiver<Event>>,
    pane: String,
    window: String,
}

impl Tmux {
    /// The session name of the shell `id`.
    pub fn name(id: &str) -> String {
        format!("ccdash-{id}")
    }

    fn command(&self) -> Command {
        let mut command = Command::new(util::program(&self.program));
        command.args(["-L", &self.socket, "-u", "-f", "/dev/null"]);
        // NOTE: inside someone's tmux the client would talk to that server's session
        command.env_remove("TMUX");
        command
    }

    async fn one_shot(&self, args: &[&str]) -> Option<std::process::Output> {
        let mut command = self.command();
        command.args(args);
        util::output_within(&mut command, ONE_SHOT).await?.ok()
    }

    /// tmux's version (`3.5a`); none when it cannot be run.
    pub async fn version(&self) -> Option<String> {
        let mut command = Command::new(util::program(&self.program));
        command.arg("-V");
        let output = util::output_within(&mut command, ONE_SHOT).await?.ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        Some(text.trim().strip_prefix("tmux ")?.to_owned())
    }

    /// Whether the shell `id` is there.
    pub async fn has(&self, id: &str) -> bool {
        let target = format!("={}", Self::name(id));
        self.one_shot(&["has-session", "-t", &target])
            .await
            .is_some_and(|o| o.status.success())
    }

    /// The shells the server keeps; none while it does not run.
    pub async fn list(&self) -> Vec<Kept> {
        let format = [
            "#{session_name}",
            "#{pane_pid}",
            "#{session_activity}",
            "#{window_activity}",
            "#{window_active}#{pane_active}",
            "#{session_created}",
            "#{session_attached}",
            "#{pane_current_path}",
            "#{pane_current_command}",
            "#{@ccdash_title}",
            "#{@ccdash_session}",
            "#{@ccdash_timeout}",
        ]
        .join(&SEP.to_string());
        // NOTE: by pane: a shell attached on the machine itself can be given more of them
        let Some(output) = self.one_shot(&["list-panes", "-a", "-F", &format]).await else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        let mut kept: Vec<Kept> = Vec::new();
        for (pane, shown) in String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(pane)
        {
            match kept.iter_mut().find(|k| k.shell.id == pane.shell.id) {
                None => kept.push(pane),
                Some(known) => {
                    known.pids.extend(&pane.pids);
                    known.used_at = known.used_at.max(pane.used_at);
                    if shown {
                        known.shell = pane.shell;
                    }
                }
            }
        }
        kept.sort_by(|a, b| {
            let (a, b) = (&a.shell, &b.shell);
            a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id))
        });
        kept
    }

    /// Ends the shell `id` with everything running in it.
    pub async fn kill(&self, id: &str) -> Result<()> {
        let target = format!("={}", Self::name(id));
        let output = self
            .one_shot(&["kill-session", "-t", &target])
            .await
            .context("tmux did not answer")?;
        if !output.status.success() {
            bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
        }
        Ok(())
    }

    /// Names the shell `id`, and notes the Claude Code session it belongs to.
    pub async fn label(&self, id: &str, title: Option<&str>, session: Option<&str>) -> Result<()> {
        for (option, value) in [("@ccdash_title", title), ("@ccdash_session", session)] {
            if value.is_some() {
                self.note(id, option, value).await?;
            }
        }
        Ok(())
    }

    /// Notes after how many idle minutes the shell `id` is ended; none
    /// takes the note away.
    pub async fn set_timeout(&self, id: &str, mins: Option<u32>) -> Result<()> {
        let mins = mins.map(|mins| mins.to_string());
        self.note(id, "@ccdash_timeout", mins.as_deref()).await
    }

    /// Sets an option of the shell `id`'s own, or with none unsets it.
    async fn note(&self, id: &str, option: &str, value: Option<&str>) -> Result<()> {
        // NOTE: an option's target is a pane: the colon makes `=name` the session, exactly
        let target = format!("={}:", Self::name(id));
        let args = match value {
            Some(value) => vec!["set-option", "-t", &target, option, value],
            None => vec!["set-option", "-u", "-t", &target, option],
        };
        let output = self.one_shot(&args).await.context("tmux did not answer")?;
        if !output.status.success() {
            bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
        }
        Ok(())
    }

    /// Attaches a client to the shell `id`, starting the shell in `cwd`
    /// when it is not there. Any other client on it is let go.
    ///
    /// # Errors
    ///
    /// When tmux cannot be started, or refuses the session (a directory
    /// that is gone, say), with tmux's words.
    pub async fn open(&self, id: &str, cwd: &str, cols: u16, rows: u16) -> Result<Client> {
        let mut chain: Vec<Vec<String>> = [
            format!("history-limit {HISTORY}"),
            "default-terminal xterm-256color".to_owned(),
            "window-size latest".to_owned(),
            "exit-empty on".to_owned(),
            "detach-on-destroy on".to_owned(),
            "remain-on-exit off".to_owned(),
            "status off".to_owned(),
        ]
        .iter()
        .map(|option| {
            let mut words = vec!["set".to_owned(), "-g".to_owned()];
            words.extend(option.split(' ').map(str::to_owned));
            words
        })
        .collect();
        if let Some(shell) = &self.shell {
            chain.push(
                ["set", "-g", "default-shell", shell]
                    .map(str::to_owned)
                    .to_vec(),
            );
        }
        chain.push(
            [
                "new-session",
                "-A",
                "-D",
                "-s",
                &Self::name(id),
                "-x",
                &cols.to_string(),
                "-y",
                &rows.to_string(),
                "-c",
                cwd,
            ]
            .map(str::to_owned)
            .to_vec(),
        );
        let preceding = chain.len() - 1;

        let mut command = if self.scope && under_systemd() && !self.running().await {
            // NOTE: the server forks off this client and stays in its cgroup
            let mut scoped = Command::new("systemd-run");
            scoped.args(["--user", "--scope", "--quiet", "--collect", "--"]);
            scoped.arg(util::program(&self.program));
            scoped.args(["-L", &self.socket, "-u", "-f", "/dev/null"]);
            scoped.env_remove("TMUX");
            scoped
        } else {
            self.command()
        };
        command.arg("-C");
        for (i, words) in chain.iter().enumerate() {
            if i > 0 {
                command.arg(";");
            }
            command.args(words);
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut child = command
            .spawn()
            .with_context(|| format!("starting {}", self.program))?;
        let stdin = child.stdin.take().context("no pipe to tmux")?;
        let stdout = child.stdout.take().context("no pipe from tmux")?;

        let (created, made) = oneshot::channel();
        let mut queue: VecDeque<Waiter> = (0..preceding).map(|_| Waiter::Ignore).collect();
        queue.push_back(Waiter::Reply(created));
        let waiters = Arc::new(Mutex::new(queue));
        let forward = Arc::new(AtomicBool::new(false));
        let (tx, events) = mpsc::channel(BACKLOG);
        tokio::spawn(read(stdout, waiters.clone(), forward.clone(), tx));

        let mut client = Client {
            _child: child,
            stdin: tokio::sync::Mutex::new(stdin),
            waiters,
            forward,
            events: Some(events),
            pane: String::new(),
            window: String::new(),
        };
        tokio::time::timeout(REPLY, made)
            .await
            .context("tmux did not answer")?
            .context("tmux went away")?
            .map_err(|why| anyhow!("{why}"))?;
        let ids = client
            .ask("display-message -p '#{pane_id} #{window_id}'")
            .await?;
        let line = String::from_utf8_lossy(ids.first().context("tmux named no pane")?).into_owned();
        let (pane, window) = line.split_once(' ').context("tmux named no pane")?;
        client.pane = pane.to_owned();
        client.window = window.to_owned();
        Ok(client)
    }

    async fn running(&self) -> bool {
        self.one_shot(&["list-sessions"])
            .await
            .is_some_and(|o| o.status.success())
    }
}

impl Client {
    /// The stream of what the shell writes; taken once, by the relay.
    pub fn events(&mut self) -> mpsc::Receiver<Event> {
        self.events.take().expect("events are taken once")
    }

    /// Hands output on from now: for a shell started just now, whose first
    /// bytes are its prompt.
    pub fn forward(&self) {
        self.forward.store(true, Ordering::Release);
    }

    async fn send(&self, command: &str, waiter: Waiter) -> Result<()> {
        let mut stdin = self.stdin.lock().await;
        // NOTE: under the pipe's lock, so replies are matched in the order commands were written
        self.waiters.lock().expect("waiters").push_back(waiter);
        stdin.write_all(command.as_bytes()).await?;
        stdin.write_all(b"\n").await?;
        stdin.flush().await?;
        Ok(())
    }

    async fn tell(&self, command: &str) -> Result<()> {
        self.send(command, Waiter::Ignore).await
    }

    /// Runs a tmux command and returns the lines of its answer.
    pub async fn ask(&self, command: &str) -> Result<Vec<Vec<u8>>> {
        let (tx, rx) = oneshot::channel();
        self.send(command, Waiter::Reply(tx)).await?;
        await_reply(rx).await
    }

    /// Types `bytes` into the shell.
    pub async fn keys(&self, bytes: &[u8]) -> Result<()> {
        for chunk in bytes.chunks(KEYS_PER_COMMAND) {
            let mut command = format!("send-keys -t {} -H", self.pane);
            for byte in chunk {
                command.push_str(&format!(" {byte:02x}"));
            }
            self.tell(&command).await?;
        }
        Ok(())
    }

    /// Gives the shell's screen a new size.
    pub async fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        self.tell(&format!(
            "resize-window -t {} -x {cols} -y {rows}",
            self.window
        ))
        .await
    }

    /// The bytes that draw a kept shell as it stands on an empty screen:
    /// its scrollback, its screen, the cursor and the terminal's modes.
    /// Output is handed on from the moment the screen was read, so nothing
    /// is lost and nothing shows twice.
    pub async fn replay(&self) -> Result<Vec<u8>> {
        let pane = &self.pane;
        let facts = self
            .ask(&format!(
                "display-message -p -t {pane} '{}'",
                replay::FORMAT
            ))
            .await?;
        let facts = replay::Facts::parse(facts.first().map(Vec::as_slice).unwrap_or_default())
            .context("tmux described no pane")?;
        let (history, saved) = if facts.alternate {
            // NOTE: a program holds the alternate screen: the one it left is saved, history is out of reach
            let saved = self
                .ask(&format!("capture-pane -p -e -a -q -t {pane}"))
                .await?;
            (Vec::new(), Some(saved))
        } else {
            let history = self
                .ask(&format!(
                    "capture-pane -p -e -J -S -{REPLAY_HISTORY} -E -1 -t {pane}"
                ))
                .await?;
            (history, None)
        };
        let (tx, rx) = oneshot::channel();
        self.send(
            &format!("capture-pane -p -e -t {pane}"),
            Waiter::ReplyThenForward(tx),
        )
        .await?;
        let screen = await_reply(rx).await?;
        Ok(replay::build(&history, &screen, saved.as_deref(), &facts))
    }
}

async fn await_reply(rx: oneshot::Receiver<Result<Vec<Vec<u8>>, String>>) -> Result<Vec<Vec<u8>>> {
    tokio::time::timeout(REPLY, rx)
        .await
        .context("tmux did not answer")?
        .context("tmux went away")?
        .map_err(|why| anyhow!("{why}"))
}

/// Whether this process runs as a systemd unit (which sets the variable).
fn under_systemd() -> bool {
    std::env::var_os("INVOCATION_ID").is_some()
}

/// Reads a client's pipe to its end: reply blocks to their waiters, output
/// to the relay (which slows this reader, and so tmux, when it is slow).
async fn read(
    stdout: ChildStdout,
    waiters: Arc<Mutex<VecDeque<Waiter>>>,
    forward: Arc<AtomicBool>,
    events: mpsc::Sender<Event>,
) {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    // NOTE: a block ends with the numbers it began with; its lines may start with anything
    let mut block: Option<(Vec<u8>, Vec<Vec<u8>>)> = None;
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        if let Some((tag, lines)) = &mut block {
            let closes = |prefix: &[u8]| line.strip_prefix(prefix) == Some(tag.as_slice());
            let ok = if closes(b"%end ") {
                true
            } else if closes(b"%error ") {
                false
            } else {
                lines.push(line.clone());
                continue;
            };
            let (_, lines) = block.take().expect("in a block");
            let result = if ok {
                Ok(lines)
            } else {
                Err(lines
                    .iter()
                    .map(|l| String::from_utf8_lossy(l).into_owned())
                    .collect::<Vec<_>>()
                    .join(" "))
            };
            let waiter = waiters.lock().expect("waiters").pop_front();
            match waiter {
                Some(Waiter::Reply(tx)) => drop(tx.send(result)),
                Some(Waiter::ReplyThenForward(tx)) => {
                    forward.store(true, Ordering::Release);
                    drop(tx.send(result));
                }
                Some(Waiter::Ignore) | None => {
                    if let Err(why) = result {
                        debug!("tmux: {why}");
                    }
                }
            }
            continue;
        }
        if let Some(tag) = line.strip_prefix(b"%begin ") {
            block = Some((tag.to_vec(), Vec::new()));
        } else if let Some(rest) = line.strip_prefix(b"%output ") {
            if !forward.load(Ordering::Acquire) {
                continue;
            }
            let data = rest
                .iter()
                .position(|b| *b == b' ')
                .map(|at| &rest[at + 1..])
                .unwrap_or_default();
            if events.send(Event::Output(unescape(data))).await.is_err() {
                return;
            }
        }
    }
    // NOTE: whoever still waits hears that tmux went away, by its sender dropping
    waiters.lock().expect("waiters").clear();
    let _ = events.send(Event::Exit).await;
}

/// The bytes of an `%output` line: tmux writes control characters and the
/// backslash as `\ooo`, everything else as it is.
fn unescape(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        let octal = |b: u8| (b'0'..=b'7').contains(&b);
        if data[i] == b'\\'
            && i + 3 < data.len()
            && octal(data[i + 1])
            && octal(data[i + 2])
            && octal(data[i + 3])
        {
            let value = u32::from(data[i + 1] - b'0') * 64
                + u32::from(data[i + 2] - b'0') * 8
                + u32::from(data[i + 3] - b'0');
            out.push(value as u8);
            i += 4;
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A server of the test's own, gone with it.
    pub(in crate::terminal) struct Server(pub(in crate::terminal) Tmux);

    impl Server {
        pub(in crate::terminal) fn new(tag: &str) -> Self {
            Self(Tmux {
                program: "tmux".into(),
                socket: format!("ccdash-test-{tag}-{}", std::process::id()),
                shell: Some("/bin/sh".into()),
                scope: false,
            })
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            let tmux = |args: &[&str]| {
                std::process::Command::new("tmux")
                    .args(["-L", &self.0.socket])
                    .args(args)
                    .stderr(Stdio::null())
                    .output()
            };
            // NOTE: tmux leaves a server's socket behind; a test's is named after its process
            let asked = tmux(&["display-message", "-p", "#{socket_path}"]).ok();
            let _ = tmux(&["kill-server"]);
            let socket = asked
                .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
                .filter(|path| !path.is_empty())
                .or_else(|| {
                    use std::os::unix::fs::MetadataExt;
                    let uid = std::fs::metadata("/proc/self").ok()?.uid();
                    let dir = std::env::var("TMUX_TMPDIR").unwrap_or_else(|_| "/tmp".into());
                    Some(format!("{dir}/tmux-{uid}/{}", self.0.socket))
                });
            if let Some(socket) = socket {
                let _ = std::fs::remove_file(socket);
            }
        }
    }

    /// Output until `needle` shows, or the shell ends.
    async fn until(events: &mut mpsc::Receiver<Event>, needle: &str) -> String {
        let mut seen = Vec::new();
        let wait = async {
            while let Some(event) = events.recv().await {
                match event {
                    Event::Output(bytes) => seen.extend(bytes),
                    Event::Exit => break,
                }
                if String::from_utf8_lossy(&seen).contains(needle) {
                    break;
                }
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(10), wait).await;
        String::from_utf8_lossy(&seen).into_owned()
    }

    #[test]
    fn output_lines_are_unescaped() {
        assert_eq!(unescape(br"hi\015\012"), b"hi\r\n");
        assert_eq!(unescape(br"\033[31mred\033[0m"), b"\x1b[31mred\x1b[0m");
        assert_eq!(unescape(br"a\134b"), br"a\b");
        // not an escape: too short, or not octal
        assert_eq!(unescape(br"end\01"), br"end\01");
        assert_eq!(unescape(br"\999"), br"\999");
        assert_eq!(unescape("žluťoučký".as_bytes()), "žluťoučký".as_bytes());
    }

    #[tokio::test]
    async fn a_shell_runs_what_is_typed_and_ends_with_exit() {
        let server = Server::new("run");
        let tmux = &server.0;
        assert!(
            tmux.version().await.is_some(),
            "tmux is needed for the tests"
        );
        assert!(tmux.list().await.is_empty());

        let mut client = tmux.open("aaaaaaaa0001", "/tmp", 80, 24).await.unwrap();
        client.forward();
        let mut events = client.events();
        client.keys(b"echo one-$((40+2))\n").await.unwrap();
        let seen = until(&mut events, "one-42").await;
        assert!(seen.contains("one-42"), "{seen:?}");

        tmux.label("aaaaaaaa0001", Some("it's \"mine\""), Some("s-1"))
            .await
            .unwrap();
        let shells = tmux.list().await;
        assert_eq!(shells.len(), 1, "{shells:?}");
        let shell = &shells[0].shell;
        assert_eq!(shell.id, "aaaaaaaa0001");
        assert_eq!(shell.cwd, "/tmp");
        assert_eq!(shell.title.as_deref(), Some("it's \"mine\""));
        assert_eq!(shell.session.as_deref(), Some("s-1"));
        assert!(shell.attached);

        client.keys(b"exit\n").await.unwrap();
        until(&mut events, "\u{0}never").await;
        assert!(!tmux.has("aaaaaaaa0001").await);
    }

    #[tokio::test]
    async fn a_shell_outlives_its_client_and_replays_its_screen() {
        let server = Server::new("keep");
        let tmux = &server.0;
        {
            let mut client = tmux.open("bbbbbbbb0002", "/tmp", 80, 24).await.unwrap();
            client.forward();
            let mut events = client.events();
            client.keys(b"echo kept-$((1+1)); cd /\n").await.unwrap();
            until(&mut events, "kept-2").await;
        }
        // the client is gone, the shell is not
        for _ in 0..50 {
            if tmux.list().await.first().is_some_and(|s| !s.shell.attached) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let shells = tmux.list().await;
        assert_eq!(shells.len(), 1, "{shells:?}");
        assert!(!shells[0].shell.attached);
        assert_eq!(shells[0].shell.cwd, "/");

        let mut client = tmux
            .open("bbbbbbbb0002", "/nowhere", 100, 30)
            .await
            .unwrap();
        client.resize(100, 30).await.unwrap();
        let replay = String::from_utf8_lossy(&client.replay().await.unwrap()).into_owned();
        assert!(replay.contains("kept-2"), "{replay:?}");
        // live output follows the replay, once
        let mut events = client.events();
        client.keys(b"echo after-$((2+2))\n").await.unwrap();
        let seen = until(&mut events, "after-4").await;
        assert!(seen.contains("after-4"), "{seen:?}");
        assert!(!seen.contains("kept-2"), "{seen:?}");
        let size = client
            .ask(&format!(
                "display-message -p -t {} '#{{pane_width}}x#{{pane_height}}'",
                client.pane
            ))
            .await
            .unwrap();
        assert_eq!(size, vec![b"100x30".to_vec()]);
    }

    #[tokio::test]
    async fn a_second_client_takes_the_shell_over() {
        let server = Server::new("take");
        let tmux = &server.0;
        let mut first = tmux.open("cccccccc0003", "/tmp", 80, 24).await.unwrap();
        first.forward();
        let mut events = first.events();
        let _second = tmux.open("cccccccc0003", "/tmp", 80, 24).await.unwrap();
        // the first is let go, the shell is still there
        let ended = tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(event) = events.recv().await {
                if event == Event::Exit {
                    return true;
                }
            }
            false
        })
        .await;
        assert_eq!(ended, Ok(true));
        assert!(tmux.has("cccccccc0003").await);
        tmux.kill("cccccccc0003").await.unwrap();
        assert!(!tmux.has("cccccccc0003").await);
    }

    #[tokio::test]
    async fn a_directory_that_is_gone_falls_back_and_many_keys_arrive_whole() {
        let server = Server::new("keys");
        let tmux = &server.0;
        let mut client = tmux
            .open("dddddddd0004", "/no/such/directory", 80, 24)
            .await
            .unwrap();
        client.forward();
        let mut events = client.events();
        // more than one command's worth of keys
        let word = "x".repeat(600);
        client
            .keys(format!("printf '%s' {word} | wc -c\n").as_bytes())
            .await
            .unwrap();
        let seen = until(&mut events, "600").await;
        assert!(seen.contains("600"), "{seen:?}");
    }
}
