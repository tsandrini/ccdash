//! The hub: the task that owns the state, the HTTP API, the collectors'
//! links, and the hub's halves of the two syncs and of terminals; the
//! demo, and the export of the API's types.
//!
//! The modules of the shared crate and of the data layer are given on at
//! the root, so `crate::model` and `crate::store` read here as they do
//! there; a module several crates have a part of is the lower parts with
//! this crate's files beside them.

pub use ccdash_core::{
    TS, actions, agent_message, ask, completion, config, db, directory, event, fsx, git, machine,
    markdown, model, paths, projects, protocol, report, state, task_notification, util, visibility,
    wire, worktrees, wrap_up,
};
pub use ccdash_data::{
    actors, analytics, attachments, claims, command, conversation, drafts, events, harness,
    history, knowledge, limit_readings, list, messages, notify, permissions, push, replay, samples,
    sessions, settings, store, telemetry, time_range, tokens, waits,
};

pub mod api;
pub mod demo;
pub mod hub;

pub mod catalog {
    pub use ccdash_data::catalog::*;

    // NOTE: end to end: they write through the hub's sync mirror
    #[cfg(test)]
    mod tests;
}

pub mod sync {
    pub use ccdash_core::sync::*;

    pub mod hub;
}

pub mod workspace {
    pub use ccdash_core::workspace::*;

    pub mod hub;
}

pub mod terminal {
    pub use ccdash_core::terminal::*;

    pub mod hub;
}

#[cfg(test)]
mod tests;
