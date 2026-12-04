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
use ts_rs::TS;

pub mod hub;
#[cfg(unix)]
pub mod machine;
#[cfg(unix)]
pub mod relay;
#[cfg(unix)]
pub mod replay;
#[cfg(unix)]
pub mod tmux;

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
    },
    /// Take it over from whoever is on it and dial the hub for its bytes.
    Attach { cols: u16, rows: u16 },
    /// End it, with everything running in it.
    Kill,
    /// Give it a name.
    Rename { title: String },
}

/// A text frame on a terminal's socket. Unknown ones are ignored on both
/// sides, so either may learn new ones first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Control {
    /// Browser → machine: the screen changed size.
    Resize {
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
    /// Another browser took the shell over; it lives on there.
    Replaced,
    /// The shell was ended from the panel.
    Killed,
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
mod tests {
    use super::*;

    #[test]
    fn the_run_guide_follows_the_context_where_shells_are_kept() {
        assert_eq!(guided(None, false), None);
        assert_eq!(
            guided(Some("notes\n".into()), false).as_deref(),
            Some("notes\n")
        );
        assert_eq!(guided(None, true), Some(format!("{RUN_GUIDE}\n")));
        assert_eq!(
            guided(Some("notes\n".into()), true),
            Some(format!("notes\n{RUN_GUIDE}\n"))
        );
    }

    #[test]
    fn control_frames_are_tagged_json() {
        let text = serde_json::to_string(&Control::Resize { cols: 80, rows: 24 }).unwrap();
        assert_eq!(text, r#"{"t":"resize","cols":80,"rows":24}"#);
        assert_eq!(
            serde_json::from_str::<Control>(r#"{"t":"ping"}"#).unwrap(),
            Control::Ping
        );
        let closed = serde_json::to_string(&Control::Closed {
            reason: Ended::Replaced,
            error: None,
        })
        .unwrap();
        assert_eq!(closed, r#"{"t":"closed","reason":"replaced","error":null}"#);
    }

    #[test]
    fn ids_are_plain() {
        assert!(valid_id("a1b2c3d4e5f6"));
        assert!(!valid_id("short"));
        assert!(!valid_id("has-dash-in-it"));
        assert!(!valid_id("UPPERCASE12"));
        assert!(!valid_id("semi;colon12"));
    }

    #[test]
    fn sizes_are_clamped() {
        assert_eq!(clamp(0, 0), (2, 1));
        assert_eq!(clamp(5000, 5000), (1000, 500));
        assert_eq!(clamp(120, 40), (120, 40));
    }
}
