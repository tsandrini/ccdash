//! A machine's side: the collector daemon, the hooks, the local API's
//! client, the MCP channel, and the collector's halves of the two syncs,
//! of terminals and of the Windows workstation.
//!
//! The shared crate's modules are given on at the root, so `crate::model`
//! reads here as it does there; a module both crates have a part of is the
//! shared part with this crate's files beside it.

pub use ccdash_core::{
    agent_message, attachments, claims, completion, config, db, directory, fsx, git, harness,
    knowledge, machine, markdown, migrations, model, paths, projects, protocol, report, state,
    store, task_notification, util, version, visibility, wire, worktrees, wrap_up,
};

pub mod actions;
pub mod agents;
pub mod ask;
pub mod channel;
pub mod claude;
pub mod client;
pub mod collector;
pub mod emit;
pub mod ipc;
pub mod media;
pub mod models;
pub mod niri;
pub mod otlp;
pub mod palette;
pub mod procs;
pub mod usage;
#[cfg(windows)]
pub mod win;

pub mod sync {
    pub use ccdash_core::sync::*;

    pub mod collector;
    #[cfg(unix)]
    mod watch;
    #[cfg(windows)]
    #[path = "watch_windows.rs"]
    mod watch;
}

pub mod workspace {
    pub use ccdash_core::workspace::*;

    pub mod apply;
    pub mod collector;
    mod watch;
    #[cfg(windows)]
    mod watch_windows;
}

pub mod terminal {
    pub use ccdash_core::terminal::*;

    #[cfg(unix)]
    pub mod machine;
    #[cfg(unix)]
    pub mod relay;
    #[cfg(unix)]
    pub mod replay;
    #[cfg(unix)]
    pub mod tmux;
    #[cfg(unix)]
    pub mod viewers;
}

#[cfg(test)]
mod tests;
