//! What the hub and the collector share: the model, the protocol, the
//! session reducer, the configuration, and the shared halves of what both
//! sides have a part of (the two syncs, terminals, knowledge, worktrees).
//! Nothing here names the collector's, the data layer's or the hub's crate.

pub mod actions;
pub mod agent_message;
pub mod ask;
pub mod attachments;
pub mod claims;
pub mod config;
pub mod fsx;
pub mod git;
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
