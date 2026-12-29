//! What the hub and the collector share: the model, the protocol, the
//! session reducer, the configuration, and the shared halves of what both
//! sides have a part of (the two syncs, terminals, knowledge, worktrees).
//! Nothing here names the collector's, the data layer's or the hub's crate.

pub mod actions;
pub mod agent_message;
pub mod ask;
pub mod attachments;
pub mod claims;
pub mod completion;
pub mod config;
pub mod db;
pub mod directory;
pub mod event;
pub mod fsx;
pub mod git;
pub mod harness;
pub mod knowledge;
pub mod machine;
pub mod markdown;
pub mod model;
pub mod paths;
pub mod projects;
pub mod protocol;
pub mod report;
pub mod state;
pub mod store;
pub mod sync;
pub mod task_notification;
pub mod terminal;
pub mod util;
pub mod visibility;
#[cfg(windows)]
pub mod win;
pub mod wire;
pub mod workspace;
pub mod worktrees;
pub mod wrap_up;

/// `derive(TS)` on the models. With the `ts` feature it is ts-rs's and
/// gives each its TypeScript type, which `just types` writes for the
/// panel; without it the derive of `ccdash-no-ts`, which emits nothing,
/// so that no other build expands it.
#[cfg(not(feature = "ts"))]
pub use ccdash_no_ts::TS;
#[cfg(feature = "ts")]
pub use ts_rs::TS;

/// `0.1.0`; with the commit and the protocol when the build names its
/// commit (`CCDASH_REV`, as the Windows release job does).
pub fn version() -> &'static str {
    static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| {
        let version = env!("CARGO_PKG_VERSION");
        match option_env!("CCDASH_REV").filter(|rev| !rev.is_empty()) {
            Some(rev) => format!(
                "{version} ({}, protocol {})",
                rev.get(..7).unwrap_or(rev),
                protocol::VERSION
            ),
            None => version.to_owned(),
        }
    })
}

#[cfg(test)]
mod tests;
