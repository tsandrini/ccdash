//! The hub's data: the store and what reads and writes it (knowledge,
//! analytics, the catalog, history, settings, tokens, notifications),
//! under the hub's HTTP and core code, which a change up there leaves
//! alone.
//!
//! The shared crate's modules are given on at the root, so `crate::model`
//! reads here as it does there.

pub use ccdash_core::{
    TS, actions, agent_message, ask, attachments, config, fsx, git, machine, markdown, model,
    paths, projects, protocol, report, state, task_notification, terminal, util, visibility, wire,
    worktrees, wrap_up,
};

pub mod analytics;
pub mod catalog;
pub mod claims;
pub mod command;
pub mod conversation;
pub mod drafts;
pub mod harness;
pub mod history;
pub mod knowledge;
pub mod list;
pub mod messages;
pub mod notify;
pub mod permissions;
pub mod push;
pub mod replay;
pub mod settings;
pub mod store;
pub mod time_range;
pub mod tokens;
pub mod waits;

// NOTE: what the store and the export name of the hub's own modules (their tables, a
// report's file), under the paths the hub has them at

pub mod sync {
    pub use ccdash_core::sync::*;

    pub mod hub;
}

pub mod workspace {
    pub use ccdash_core::workspace::*;

    pub mod hub;
}

pub mod hub {
    pub mod projects;
    pub mod removals;
    pub mod reports;
    pub mod workspaces;
}

#[cfg(test)]
mod tests;
