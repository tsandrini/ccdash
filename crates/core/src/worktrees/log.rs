//! What the hub's log of worktrees (the data layer's `worktrees::log`) is
//! told of each.

/// A worktree as a machine's report shows it, with what the hub adds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub path: String,
    pub workspace: String,
    pub project: Option<String>,
    pub name: String,
    pub branch: Option<String>,
    /// Files with uncommitted changes and files git does not track yet.
    pub files: u32,
    /// Commits the base checkout lacks.
    pub ahead: u32,
    pub made_by: Option<String>,
    pub made_at: Option<i64>,
    /// The sessions seen working in it now.
    pub sessions: Vec<String>,
    /// It travels between the machines.
    pub travels: bool,
}
