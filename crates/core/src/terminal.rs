//! Shells on the machines, shown in the panel: a real terminal on the
//! machine a session runs on, with the browser (a phone as much as a
//! desktop) as its screen and keyboard.
//!
//! The shell lives in tmux, driven in control mode by the collector
//! ([`tmux`]): it outlives the browser, the link and the collector itself,
//! and the browser keeps its own scrollback and selection, because control
//! mode hands over the program's bytes untouched. Bytes do not travel over
//! the collector's link: for every attachment the collector dials a socket
//! of its own to the hub ([`relay`]), which splices it to the browser's
//! ([`hub`]).
//!
//! On the wire, between browser and hub and between hub and collector
//! alike: **binary frames are terminal bytes, text frames are small JSON
//! messages** ([`Control`]). The hub never looks into the bytes.

use serde::{Deserialize, Serialize};

use crate::TS;

/// What a starting session is told on a machine that keeps shells: the
/// panel offers Run on a block of commands, and a block that names its
/// language is one it never has to guess about.
pub const RUN_GUIDE: &str = "### Commands for the user (ccdash)\n\
    Put commands the user is to run themselves in a ```sh block, one command per line \
    and nothing else in it: the panel offers Run on such a block and puts each command \
    at a shell's prompt for them to send.";

/// A session's starting context with [`RUN_GUIDE`] after it, where the
/// session's machine keeps shells (`on`); the guide alone when there is
/// nothing else.
pub fn guided(text: Option<String>, on: bool) -> Option<String> {
    match (text, on) {
        (Some(text), true) => Some(format!("{}\n{RUN_GUIDE}\n", text.trim_end())),
        (None, true) => Some(format!("{RUN_GUIDE}\n")),
        (text, false) => text,
    }
}

/// The smallest and largest screen a browser may ask for.
pub const COLS: (u16, u16) = (2, 1000);
pub const ROWS: (u16, u16) = (1, 500);

/// A screen size as a browser gives it, brought into bounds.
pub fn clamp(cols: u16, rows: u16) -> (u16, u16) {
    (cols.clamp(COLS.0, COLS.1), rows.clamp(ROWS.0, ROWS.1))
}

/// Whether `id` is a shell's id as the hub makes them: lowercase letters
/// and digits, so it is safe in a tmux session name and a URL.
pub fn valid_id(id: &str) -> bool {
    (8..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// The most minutes a shell may be given to sit idle: a year.
pub const MOST_IDLE_MINS: u32 = 365 * 24 * 60;

/// What goes on in a shell.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Doing {
    /// Its machine does not say: a collector below protocol 44, or one that
    /// cannot read its processes. Such a shell is never ended by itself.
    #[default]
    Unknown,
    /// A command runs in it, in front or in the background: its name.
    Running { command: String },
    /// It sits at its prompt since `since` (ms): when a key last came, a
    /// byte was printed, a browser opened it or its last command ended,
    /// whichever was latest.
    Idle { since: i64 },
}

/// A shell tmux keeps on a machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Shell {
    pub id: String,
    /// The directory its foreground program is in now.
    pub cwd: String,
    /// The program in its foreground (`fish`, `vim`, `cargo`).
    pub command: String,
    /// The name it was given in the panel; none until it has one.
    #[serde(default)]
    pub title: Option<String>,
    /// The Claude Code session whose page it was opened from.
    #[serde(default)]
    pub session: Option<String>,
    /// When it was started, in milliseconds.
    pub created_at: i64,
    /// A browser is on it now.
    pub attached: bool,
    /// Whether a command runs in it, or since when none does.
    #[serde(default)]
    pub doing: Doing,
    /// The idle minutes after which it is ended, set for this shell alone;
    /// 0 is never, none is as the shared setting says.
    #[serde(default)]
    pub timeout_mins: Option<u32>,
}

impl Shell {
    /// How long it may sit idle, in milliseconds, where shells are given
    /// `default_mins`; none when it is kept for good.
    pub fn may_idle(&self, default_mins: u32) -> Option<i64> {
        let mins = self.timeout_mins.unwrap_or(default_mins);
        (mins > 0).then(|| i64::from(mins) * 60_000)
    }

    /// Whether it has sat idle for as long as it may at `now`. Never while
    /// a command runs in it, nor when its machine does not say.
    pub fn is_overdue(&self, default_mins: u32, now: i64) -> bool {
        match (&self.doing, self.may_idle(default_mins)) {
            (Doing::Idle { since }, Some(may)) => now - since >= may,
            _ => false,
        }
    }
}

/// A browser on a shell. Several may be on one at once: each has an
/// attachment, and a seat, of its own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seat {
    /// What the machine names it by when it dials the hub for it, so that
    /// each browser gets its own socket; empty from a hub below protocol 45.
    #[serde(default)]
    pub key: String,
    /// What the others on the shell see it called.
    #[serde(default)]
    pub name: String,
}

/// Who is on a shell, as the browsers on it are told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Viewer {
    pub name: String,
    /// It is the browser that reads this.
    pub you: bool,
    /// The shell has the size of its screen.
    pub sizes: bool,
}

/// What the hub asks a machine to do with the shell `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum TerminalAsk {
    /// Start it in `cwd` and dial the hub for its bytes.
    Open {
        cwd: String,
        cols: u16,
        rows: u16,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        session: Option<String>,
        /// As of `Timeout`.
        #[serde(default)]
        timeout_mins: Option<u32>,
        #[serde(default)]
        seat: Seat,
    },
    /// Join whoever is on it and dial the hub for its bytes.
    Attach {
        cols: u16,
        rows: u16,
        /// It is used there from the start: the shell gets this size.
        /// Otherwise it keeps the one it has while others are on it.
        #[serde(default = "yes")]
        take: bool,
        #[serde(default)]
        seat: Seat,
    },
    /// End it, with everything running in it.
    Kill,
    /// Give it a name.
    Rename { title: String },
    /// Set after how many idle minutes it is ended: 0 is never, none as
    /// the shared setting says.
    Timeout {
        #[serde(default)]
        mins: Option<u32>,
    },
    /// End it if it has sat idle for `idle_ms`. The machine looks for
    /// itself, and refuses when a command runs in it or it was used since:
    /// what the hub knows is up to half a minute old.
    Expire { idle_ms: i64 },
}

fn yes() -> bool {
    true
}

/// A text frame on a terminal's socket. Unknown ones are ignored on both
/// sides, so either may learn new ones first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Control {
    /// Browser → machine: its screen changed size. The shell's follows
    /// while this browser sizes it.
    Resize {
        cols: u16,
        rows: u16,
    },
    /// Browser → machine: the shell is used here now (the keyboard came to
    /// it). It gets this size, and the other browsers follow.
    Take {
        cols: u16,
        rows: u16,
    },
    /// Browser → machine, answered with `Pong`: the whole path is alive.
    Ping,
    Pong,
    /// Machine → browser, first: the shell is there, bytes follow.
    Ready {
        id: String,
        cols: u16,
        rows: u16,
        /// It was started just now; false for one that was kept, whose
        /// screen is replayed before live output.
        fresh: bool,
        /// As of `Size`.
        #[serde(default = "yes")]
        yours: bool,
    },
    /// Machine → browser: the size the shell has now, ahead of what is
    /// drawn for it.
    Size {
        cols: u16,
        rows: u16,
        /// This browser sizes it, and alone answers what a program asks of
        /// its terminal: an answer of each would be typed into the shell.
        yours: bool,
    },
    /// Machine → browser: who is on the shell, whenever that changes.
    Viewers {
        viewers: Vec<Viewer>,
    },
    /// Machine or hub → browser, last, before the socket closes.
    Closed {
        reason: Ended,
        #[serde(default)]
        error: Option<String>,
    },
}

/// Why a terminal's socket ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    /// The shell exited.
    Exit,
    /// Another browser took the shell over; it lives on there. Only from a
    /// machine below protocol 45, which lets one browser on a shell.
    Replaced,
    /// The shell was ended from the panel.
    Killed,
    /// It sat idle for as long as it may, and was ended for that.
    Idle,
    /// The machine could not start or reach it; `error` says why.
    Error,
}

/// WebSocket close codes of a terminal's socket, beside the normal 1000.
pub mod close {
    /// The shell is gone.
    pub const GONE: u16 = 4410;
    /// The machine did not bring the shell up.
    pub const FAILED: u16 = 4502;
}

#[cfg(test)]
mod tests;
