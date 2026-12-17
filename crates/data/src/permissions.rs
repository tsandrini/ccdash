//! What a token of the web UI and API may do. A permission is a code,
//! `resource:action`; every route under `/api/v1` names the one it needs
//! (`crate::hub::routes`). A token is granted a preset, defined here and
//! kept in step with the codes, or a set of codes of its own
//! (`crate::tokens`). The catalogue reaches the panel as a generated file
//! (`web/src/lib/api/permissions.json`, see `crate::api`), so there is no
//! table of codes to keep.
//!
//! A code arrives with the route that enforces it, never ahead of it.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::TS;

/// What a code grants beyond what its name says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum Hint {
    /// Amounts to running code on a workstation, or to granting oneself
    /// more.
    Escalation,
    /// Reaches further than it looks: into sessions, or what is hidden.
    Sensitive,
}

/// Declares [`Permission`]: a variant, its code, its hint and its
/// description per line, in the order the panel lists them.
macro_rules! permissions {
    ($($variant:ident = $code:literal, $hint:expr, $description:literal;)*) => {
        /// One thing a token may do: the code a route needs.
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS,
        )]
        #[ts(export_to = "types.ts")]
        pub enum Permission {
            $(
                #[doc = $description]
                #[serde(rename = $code)]
                $variant,
            )*
        }

        impl Permission {
            /// Every permission, in the order they are declared.
            pub const ALL: &'static [Permission] = &[$(Self::$variant,)*];

            /// The code, `resource:action`.
            pub const fn code(self) -> &'static str {
                match self {
                    $(Self::$variant => $code,)*
                }
            }
        }

        // NOTE: words for the panel: read only where its catalogue is generated (`catalogue_json`)
        #[cfg_attr(not(test), allow(dead_code))]
        impl Permission {
            /// What it allows, in a line.
            pub const fn description(self) -> &'static str {
                match self {
                    $(Self::$variant => $description,)*
                }
            }

            /// What it grants beyond what its name says, if anything.
            pub const fn hint(self) -> Option<Hint> {
                match self {
                    $(Self::$variant => $hint,)*
                }
            }
        }
    };
}

const ESCALATION: Option<Hint> = Some(Hint::Escalation);
const SENSITIVE: Option<Hint> = Some(Hint::Sensitive);

permissions! {
    SessionsRead = "sessions:read", None,
        "See sessions with their conversations, the machines, past sessions and history";
    SessionsReply = "sessions:reply", ESCALATION,
        "Send prompts and messages to sessions, and write their drafts";
    SessionsAnswer = "sessions:answer", ESCALATION,
        "Answer a session's permission prompts and questions";
    SessionsStop = "sessions:stop", None,
        "Stop and interrupt sessions";
    SessionsManage = "sessions:manage", None,
        "Rename sessions, set their project, mark them resolved, forget them, open them on their machine";
    SessionsLaunch = "sessions:launch", ESCALATION,
        "Start sessions on a machine";
    ShellsRead = "shells:read", None,
        "See the shells kept on the machines";
    ShellsUse = "shells:use", ESCALATION,
        "Open, attach, name and end shells on the machines";
    WorktreesRead = "worktrees:read", None,
        "See the machines' worktrees and what they change";
    WorktreesManage = "worktrees:manage", ESCALATION,
        "Remove worktrees, try them in their base checkout and take that back";
    MachinesPower = "machines:power", None,
        "Suspend, lock and wake machines";
    MachinesForget = "machines:forget", None,
        "Drop an offline machine from the list";
    NotesRead = "notes:read", None,
        "Read notes, the projects' boards, the graph and reports";
    NotesWrite = "notes:write", SENSITIVE,
        "Write, verify and remove notes; notes are put into sessions at their start";
    ProjectsManage = "projects:manage", ESCALATION,
        "Make, rename and remove projects with their directories, and download them";
    AttachmentsRead = "attachments:read", None,
        "See and open the files attached to prompts";
    AttachmentsWrite = "attachments:write", None,
        "Attach files, pin and remove them, have recordings put into words";
    AnalyticsRead = "analytics:read", None,
        "See usage, limits and what the store keeps";
    SyncRead = "sync:read", None,
        "See how the machines' copies of Claude Code's state stand";
    SyncManage = "sync:manage", None,
        "Resync a machine's state and settle its conflicts";
    WorkspaceRead = "workspace:read", None,
        "See the workspace sync: units, machines, history and conflicts";
    WorkspaceManage = "workspace:manage", ESCALATION,
        "Change the workspace sync's configuration and units, settle what it holds";
    DevicesRead = "devices:read", None,
        "See the devices and keys, and which of them get notifications";
    DevicesManage = "devices:manage", ESCALATION,
        "Pair devices and make keys, rename and revoke them";
    SettingsRead = "settings:read", None,
        "Read the shared settings";
    SettingsWrite = "settings:write", SENSITIVE,
        "Change the shared settings, also which projects are private";
    PrivateView = "private:view", SENSITIVE,
        "Show private projects on this device";
    PushManage = "push:manage", None,
        "Get notifications on this device: of what it sees, with the buttons its other permissions allow";
}

impl Permission {
    /// The permission `code` names.
    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|p| p.code() == code)
    }

    /// Whether it only reads: its action is `read`.
    pub fn reads(self) -> bool {
        self.code().ends_with(":read")
    }
}

impl std::fmt::Display for Permission {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

/// A set of permissions defined here, so it follows the codes as they are
/// added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "kebab-case")]
pub enum Preset {
    /// Every permission, also those added later.
    Owner,
    /// Every permission that only reads.
    ReadOnly,
    /// Every permission that only reads, and notifications: it looks, it
    /// is told, it answers nothing.
    Observer,
}

impl Preset {
    /// Every preset, in the order the panel offers them.
    pub const ALL: [Preset; 3] = [Self::Owner, Self::Observer, Self::ReadOnly];

    /// The name the store and the API use.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::ReadOnly => "read-only",
            Self::Observer => "observer",
        }
    }

    /// The preset `name` names.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == name)
    }

    /// Whether the preset holds `permission`.
    pub fn holds(self, permission: Permission) -> bool {
        match self {
            Self::Owner => true,
            Self::ReadOnly => permission.reads(),
            Self::Observer => permission.reads() || permission == Permission::PushManage,
        }
    }

    /// Its permissions as they stand now, in the catalogue's order.
    pub fn codes(self) -> Vec<Permission> {
        Permission::ALL
            .iter()
            .copied()
            .filter(|p| self.holds(*p))
            .collect()
    }
}

// NOTE: words for the panel: read only where its catalogue is generated (`catalogue_json`)
#[cfg_attr(not(test), allow(dead_code))]
impl Preset {
    /// What the panel calls it.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Owner => "Owner",
            Self::ReadOnly => "Read-only",
            Self::Observer => "Observer",
        }
    }

    /// What it allows, in a line.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Owner => "Everything, also what is added later",
            Self::ReadOnly => {
                "Sees what the panel shows and changes nothing; no private projects, no notifications"
            }
            Self::Observer => {
                "Sees what the panel shows and gets notifications; answers no prompt, changes nothing, no private projects"
            }
        }
    }
}

/// What a token is granted: a preset, or a set of codes of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Grant {
    Preset(Preset),
    Codes(BTreeSet<Permission>),
}

impl Grant {
    /// Everything: the bootstrap token's, and every token's from before
    /// there were permissions.
    pub const OWNER: Grant = Grant::Preset(Preset::Owner);

    /// A set of its own from `codes`.
    pub fn of(codes: impl IntoIterator<Item = Permission>) -> Self {
        Self::Codes(codes.into_iter().collect())
    }

    /// Whether the token may do what `permission` names.
    pub fn holds(&self, permission: Permission) -> bool {
        match self {
            Self::Preset(preset) => preset.holds(permission),
            Self::Codes(codes) => codes.contains(&permission),
        }
    }

    /// The preset, when it is one.
    pub fn preset(&self) -> Option<Preset> {
        match self {
            Self::Preset(preset) => Some(*preset),
            Self::Codes(_) => None,
        }
    }

    /// The permissions it holds now, in the catalogue's order.
    pub fn codes(&self) -> Vec<Permission> {
        match self {
            Self::Preset(preset) => preset.codes(),
            Self::Codes(codes) => codes.iter().copied().collect(),
        }
    }

    /// What `other` holds and this does not: empty when a token with this
    /// grant may hand `other` out. A preset is so granted only by a token
    /// that holds every one of its codes.
    pub fn lacks_of(&self, other: &Grant) -> Vec<Permission> {
        other
            .codes()
            .into_iter()
            .filter(|p| !self.holds(*p))
            .collect()
    }
}

/// What a refused request is told (403): the codes its route needs and
/// those of them the token lacks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Denied {
    pub message: String,
    pub required: Vec<Permission>,
    pub missing: Vec<Permission>,
}

impl Denied {
    /// The refusal of `who` ("this device", "this key") for lacking
    /// `missing` of `required`.
    pub fn new(who: &str, what: &str, required: Vec<Permission>, missing: Vec<Permission>) -> Self {
        let codes: Vec<&str> = missing.iter().map(|p| p.code()).collect();
        Self {
            message: format!("{who} may not {what}: missing {}", codes.join(", ")),
            required,
            missing,
        }
    }
}

// NOTE: the 403 of `hub::routes`; the trait is axum's, so the impl is the type's crate's
impl axum::response::IntoResponse for Denied {
    fn into_response(self) -> axum::response::Response {
        (axum::http::StatusCode::FORBIDDEN, axum::Json(self)).into_response()
    }
}

/// The catalogue as the panel is given it, in a file (indented with tabs,
/// as the panel's files are): every code with its description and hint,
/// and the presets with the codes they hold now.
#[cfg(any(test, feature = "testing"))]
pub fn catalogue_json() -> String {
    use serde_json::json;

    let permissions: Vec<_> = Permission::ALL
        .iter()
        .map(|p| json!({ "code": p, "description": p.description(), "hint": p.hint() }))
        .collect();
    let presets: Vec<_> = Preset::ALL
        .iter()
        .map(|p| {
            json!({
                "name": p,
                "label": p.label(),
                "description": p.description(),
                "codes": p.codes(),
            })
        })
        .collect();
    let mut out = Vec::new();
    let tabs = serde_json::ser::PrettyFormatter::with_indent(b"\t");
    let mut json = serde_json::Serializer::with_formatter(&mut out, tabs);
    json!({ "permissions": permissions, "presets": presets })
        .serialize(&mut json)
        .expect("the catalogue is plain data");
    out.push(b'\n');
    String::from_utf8(out).expect("JSON is UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_resource_action_and_no_two_alike() {
        let mut seen = BTreeSet::new();
        for p in Permission::ALL {
            let (resource, action) = p.code().split_once(':').expect("resource:action");
            assert!(
                !resource.is_empty()
                    && !action.is_empty()
                    && p.code().chars().all(|c| c.is_ascii_lowercase() || c == ':'),
                "{p}"
            );
            assert!(seen.insert(p.code()), "{p} twice");
            assert_eq!(Permission::parse(p.code()), Some(*p));
            assert_eq!(
                serde_json::to_value(p).unwrap(),
                serde_json::Value::from(p.code())
            );
            assert!(!p.description().is_empty());
        }
        assert_eq!(Permission::parse("sessions:fly"), None);
    }

    #[test]
    fn presets_follow_the_codes() {
        assert_eq!(Preset::Owner.codes(), Permission::ALL);
        let read_only = Preset::ReadOnly.codes();
        assert!(!read_only.is_empty());
        for p in Permission::ALL {
            assert_eq!(read_only.contains(p), p.code().ends_with(":read"), "{p}");
        }
        // what a read-only token must never hold, whatever is added
        for p in [
            Permission::PrivateView,
            Permission::PushManage,
            Permission::DevicesManage,
            Permission::SessionsReply,
        ] {
            assert!(!Preset::ReadOnly.holds(p), "{p}");
        }
        // an observer is a read-only token that is told: the reads and the notifications,
        // and nothing a notification's button could do
        let observer = Preset::Observer.codes();
        for p in Permission::ALL {
            assert_eq!(
                observer.contains(p),
                p.reads() || *p == Permission::PushManage,
                "{p}"
            );
        }
        for p in [
            Permission::SessionsAnswer,
            Permission::SessionsReply,
            Permission::SessionsStop,
            Permission::PrivateView,
            Permission::DevicesManage,
        ] {
            assert!(!Preset::Observer.holds(p), "{p}");
        }
        // NOTE: no observer could be trusted with notifications if they came to more
        assert_eq!(Permission::PushManage.hint(), None);
        for preset in Preset::ALL {
            assert_eq!(Preset::parse(preset.name()), Some(preset));
            assert_eq!(
                serde_json::to_value(preset).unwrap(),
                serde_json::Value::from(preset.name())
            );
        }
        assert_eq!(Preset::parse("root"), None);
    }

    #[test]
    fn a_grant_hands_out_only_what_it_holds() {
        use Permission::{DevicesManage, NotesRead, SessionsRead, SessionsReply};
        let own = Grant::of([DevicesManage, SessionsRead, NotesRead]);
        assert!(own.holds(SessionsRead) && !own.holds(SessionsReply));
        assert_eq!(own.preset(), None);
        assert_eq!(own.codes(), [SessionsRead, NotesRead, DevicesManage]);
        assert!(
            own.lacks_of(&Grant::of([SessionsRead, NotesRead]))
                .is_empty()
        );
        assert_eq!(
            own.lacks_of(&Grant::of([SessionsRead, SessionsReply])),
            [SessionsReply]
        );
        // a preset only with every one of its codes
        assert!(!own.lacks_of(&Grant::Preset(Preset::ReadOnly)).is_empty());
        assert!(!own.lacks_of(&Grant::OWNER).is_empty());
        let reads = Grant::of(Preset::ReadOnly.codes());
        assert!(reads.lacks_of(&Grant::Preset(Preset::ReadOnly)).is_empty());
        assert!(Grant::OWNER.lacks_of(&own).is_empty());
        assert!(Grant::OWNER.lacks_of(&Grant::OWNER).is_empty());
        assert_eq!(Grant::OWNER.preset(), Some(Preset::Owner));
    }

    #[test]
    fn a_refusal_names_what_is_missing() {
        let denied = Denied::new(
            "this key",
            "do that",
            vec![Permission::SessionsStop],
            vec![Permission::SessionsStop],
        );
        assert_eq!(
            serde_json::to_value(&denied).unwrap(),
            serde_json::json!({
                "message": "this key may not do that: missing sessions:stop",
                "required": ["sessions:stop"],
                "missing": ["sessions:stop"],
            })
        );
    }
}
