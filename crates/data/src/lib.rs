//! The hub's data: the store and what reads and writes it (knowledge,
//! analytics, the catalog, history, settings, tokens, notifications),
//! under the hub's HTTP and core code, which a change up there leaves
//! alone.
//!
//! The shared crate's modules are given on at the root, so `crate::model`
//! reads here as it does there.

pub use ccdash_core::{
    TS, actions, agent_message, ask, config, db, event, fsx, git, machine, markdown, migrations,
    model, paths, projects, protocol, record, report, state, task_notification, terminal,
    text_enum, util, visibility, wire, wrap_up,
};

pub mod actors;
pub mod analytics;
pub mod attachments;
pub mod catalog;
pub mod claims;
pub mod command;
pub mod conversation;
pub mod drafts;
pub mod events;
pub mod harness;
pub mod history;
pub mod knowledge;
pub mod limit_readings;
pub mod list;
pub mod messages;
mod nested;
pub mod notify;
pub mod permissions;
pub mod push;
pub mod replay;
pub mod samples;
pub mod sessions;
pub mod settings;
pub mod store;
pub mod telemetry;
pub mod time_range;
pub mod tokens;
pub mod waits;

pub mod worktrees {
    pub use ccdash_core::worktrees::*;

    pub mod log;
}

// NOTE: the rows of the two syncs; what moves the files and the commits is the hub's

pub mod sync {
    pub use ccdash_core::sync::*;

    pub mod conflicts;
    pub mod files;
    pub mod history;
}

pub mod workspace {
    pub use ccdash_core::workspace::*;

    pub mod conflicts;
    pub mod coverage;
    pub mod setup;
    pub mod traffic;
}

// NOTE: the rows of the hub's own modules, under the paths the hub has them at

pub mod hub {
    pub mod machines;
    pub mod projects;
    pub mod removals;
    pub mod reports;
    pub mod workspaces;
}

#[cfg(test)]
mod tests;
