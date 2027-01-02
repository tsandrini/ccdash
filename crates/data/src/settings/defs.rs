//! Every shared setting, defined once. A new setting is a new entry here,
//! in the section it is named for (`<section>.<name>`); the panel draws
//! its control from the entry, and `cargo test api` hands the entry to it.
//!
//! Words: a `label` names the setting in a few words, no full stop. `help`
//! says in a sentence what changing it does, where the label leaves that
//! open; it is empty otherwise.

use serde::Deserialize;
use serde_json::{Value, json};

use super::{Choice, Definition, Kind, ScopeKind};

/// Set once for all of the owner's devices; nothing narrower.
const EVERYWHERE: &[ScopeKind] = &[ScopeKind::Everywhere];
/// A workspace and a project can each have their own.
const ANYWHERE: &[ScopeKind] = &[
    ScopeKind::Everywhere,
    ScopeKind::Workspace,
    ScopeKind::Project,
];
/// Only a project has it.
const PROJECT: &[ScopeKind] = &[ScopeKind::Project];
/// A workspace can have its own; a project cannot.
const WORKSPACES: &[ScopeKind] = &[ScopeKind::Everywhere, ScopeKind::Workspace];

/// What the composer's vim starts with: the habits of a Neovim user, as
/// far as the panel's emulation follows.
const VIMRC: &str = "\" The panel's vim, set up like your Neovim: one ex command per line.
imap jk <Esc>
imap kj <Esc>
vmap jk <Esc>
vmap kj <Esc>
nmap <Space>w :w<CR>
nmap <Space>q :q<CR>
nmap <Space>r :noh<CR>";

fn choice(options: &[(Value, &str)]) -> Kind {
    Kind::Choice {
        options: options
            .iter()
            .map(|(value, label)| Choice {
                value: value.clone(),
                label: (*label).to_owned(),
            })
            .collect(),
    }
}

fn setting(key: &'static str, label: &'static str, help: &'static str, kind: Kind) -> Definition {
    Definition {
        key,
        section: key.split('.').next().unwrap_or(key),
        label,
        help,
        kind,
        default: Value::Null,
        scopes: EVERYWHERE,
        check: None,
        workspaces: false,
        projects: false,
    }
}

/// A list of projects, each `<workspace>/<project>`.
const PROJECTS: Kind = Kind::List {
    max_items: 1000,
    max: 300,
};

/// Each entry names a project of a workspace; one named twice counts once.
fn projects_listed(value: Value) -> Result<Value, String> {
    let mut kept: Vec<Value> = Vec::new();
    for entry in value.as_array().into_iter().flatten() {
        if super::project_in(entry).is_none() {
            return Err(format!("{entry} is no project: \"<workspace>/<project>\"."));
        }
        if !kept.contains(entry) {
            kept.push(entry.clone());
        }
    }
    Ok(Value::Array(kept))
}

impl Definition {
    fn with_default(mut self, value: Value) -> Self {
        self.default = value;
        self
    }

    fn with_check(mut self, check: fn(Value) -> Result<Value, String>) -> Self {
        self.check = Some(check);
        self
    }

    /// A workspace and a project can set their own: for what is about the
    /// sessions working there, never for how the panel looks or behaves.
    fn per_project(mut self) -> Self {
        self.scopes = ANYWHERE;
        self
    }

    /// A workspace can set its own, a project cannot: for what is about a
    /// workspace's projects as a whole.
    fn per_workspace(mut self) -> Self {
        self.scopes = WORKSPACES;
        self
    }

    /// Its value lists workspaces by name ([`Definition::workspaces`]).
    fn names_workspaces(mut self) -> Self {
        self.workspaces = true;
        self
    }

    /// Its value lists projects ([`Definition::projects`]).
    fn names_projects(mut self) -> Self {
        self.projects = true;
        self.with_default(json!([])).with_check(projects_listed)
    }

    /// Only a project can set it: a fact about that one project.
    fn of_project(mut self) -> Self {
        self.scopes = PROJECT;
        self
    }
}

/// A text kept for the composer, under a name.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Template {
    name: String,
    text: String,
}

const TEMPLATES_MAX: usize = 50;
const TEMPLATE_NAME_MAX: usize = 60;
const TEMPLATE_TEXT_MAX: usize = 20_000;

/// The templates as kept: each a name and a text, the empty ones dropped.
fn templates(value: Value) -> Result<Value, String> {
    let list: Vec<Template> = serde_json::from_value(value)
        .map_err(|_| "Templates are a list of a name and a text each.".to_owned())?;
    let mut kept = Vec::new();
    for template in list {
        let name = template.name.trim();
        if name.is_empty() && template.text.trim().is_empty() {
            continue;
        }
        if name.chars().count() > TEMPLATE_NAME_MAX {
            return Err(format!(
                "A template's name is at most {TEMPLATE_NAME_MAX} characters."
            ));
        }
        if template.text.chars().count() > TEMPLATE_TEXT_MAX {
            return Err(format!(
                "A template's text is at most {TEMPLATE_TEXT_MAX} characters."
            ));
        }
        kept.push(json!({ "name": name, "text": template.text }));
    }
    if kept.len() > TEMPLATES_MAX {
        return Err(format!("At most {TEMPLATES_MAX} templates are kept."));
    }
    Ok(Value::Array(kept))
}

/// The keys that label a jump: each once, no blanks, two at least.
fn hop_keys(value: Value) -> Result<Value, String> {
    let mut keys = String::new();
    for c in value.as_str().unwrap_or_default().chars() {
        if !c.is_whitespace() && !keys.contains(c) {
            keys.push(c);
        }
    }
    if keys.chars().count() < 2 {
        return Err("A jump needs at least two label keys.".into());
    }
    Ok(Value::String(keys))
}

/// How hard the graph's notes push and pull: each within what its slider
/// on the graph goes to.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Physics {
    repulsion: f64,
    distance: f64,
    gravity: f64,
}

fn physics(value: Value) -> Result<Value, String> {
    // NOTE: serde would read a list of three numbers as the three fields
    let read = value
        .is_object()
        .then(|| serde_json::from_value::<Physics>(value.clone()).ok());
    let Some(Some(p)) = read else {
        return Err("The graph's physics are a repulsion, a distance and a gravity.".into());
    };
    let within = (5.0..=200.0).contains(&p.repulsion)
        && (5.0..=120.0).contains(&p.distance)
        && (0.0..=0.3).contains(&p.gravity);
    if !within {
        return Err("Repulsion is 5 to 200, the link length 5 to 120, gravity 0 to 0.3.".into());
    }
    Ok(value)
}

/// Every setting, in the order the panel lists a section's.
pub fn all() -> Vec<Definition> {
    vec![
        // --- The composer: the field prompts and replies are written in.
        setting(
            "composer.vim",
            "Vim keys",
            "Auto is on with a mouse or trackpad and off on a touch screen.",
            choice(&[
                (json!("auto"), "Auto"),
                (json!("on"), "On"),
                (json!("off"), "Off"),
            ]),
        )
        .with_default(json!("off")),
        setting(
            "composer.numbers",
            "Line numbers",
            "Auto shows relative numbers with vim keys, and none without.",
            choice(&[
                (json!("auto"), "Auto"),
                (json!("off"), "None"),
                (json!("absolute"), "Absolute"),
                (json!("relative"), "Relative"),
            ]),
        )
        .with_default(json!("auto")),
        setting(
            "composer.markdown",
            "Markdown set apart as you type",
            "Headings, emphasis, code and links.",
            Kind::Switch,
        )
        .with_default(json!(true)),
        setting(
            "composer.wrap",
            "Wrap long lines",
            "Off, they scroll sideways.",
            Kind::Switch,
        )
        .with_default(json!(true)),
        setting(
            "composer.paths",
            "Complete file paths as you type",
            "One that starts with /, ./, ../ or ~/ lists what is there on the session's machine.",
            Kind::Switch,
        )
        .with_default(json!(true)),
        setting(
            "composer.clipboard",
            "The system clipboard is the unnamed register",
            "Yanks and deletes go to it, and the browser's paste keys paste as p does.",
            Kind::Switch,
        )
        .with_default(json!(true)),
        setting(
            "composer.paste",
            "A bare p pastes",
            "Reading the clipboard is a permission the browser may ask for; the register never asks.",
            choice(&[
                (json!("clipboard"), "The system clipboard"),
                (json!("register"), "The register"),
            ]),
        )
        .with_default(json!("clipboard")),
        setting(
            "composer.hop",
            "Hop",
            "A comma and two characters label every match in view; a label jumps there.",
            Kind::Switch,
        )
        .with_default(json!(true)),
        setting(
            "composer.hop_keys",
            "Hop's label keys",
            "The nearest match gets the first key.",
            Kind::Text {
                max: 40,
                multiline: false,
                code: true,
            },
        )
        .with_default(json!("asdfghjkl"))
        .with_check(hop_keys),
        setting(
            "composer.vimrc",
            "Vimrc",
            "Ex commands the field's vim starts with, one per line, as far as it follows Neovim.",
            Kind::Text {
                max: 20_000,
                multiline: true,
                code: true,
            },
        )
        .with_default(json!(VIMRC)),
        setting(
            "composer.quick_replies",
            "Quick replies",
            "Ctrl Shift 1 to 9 sends the first nine.",
            Kind::List {
                max_items: 20,
                max: 200,
            },
        )
        .with_default(json!([
            "Continue",
            "Yes",
            "No",
            "Explain what you did",
            "Run the tests and report"
        ])),
        setting(
            "composer.templates",
            "Templates",
            "Texts kept under a name, put into the field from its menu.",
            Kind::Custom {
                editor: "templates".into(),
            },
        )
        .with_default(json!([]))
        .with_check(templates),
        // --- Attachments: what goes with a prompt, and what comes back from Claude.
        setting(
            "attachments.resize",
            "Make photos smaller before they are uploaded",
            "Nothing Claude would have seen is lost, and the upload is a fraction of the size.",
            Kind::Switch,
        )
        .with_default(json!(true)),
        setting(
            "attachments.edge",
            "A photo's longest side",
            "Newer Claude models see up to 2576 pixels, older ones 1568.",
            choice(&[
                (json!(2576), "2576 px"),
                (json!(1568), "1568 px, a third of the upload"),
            ]),
        )
        .with_default(json!(2576)),
        setting(
            "attachments.claude_pictures",
            "Keep the pictures Claude looks at",
            "A picture Claude reads, or a tool gives it, is shown in the chat and kept on the hub. \
            What Claude shows you on purpose is kept either way.",
            Kind::Switch,
        )
        .with_default(json!(true))
        .per_project(),
        setting(
            "attachments.keep_days",
            "Files are dropped after",
            "Yours and Claude's alike, unless marked Keep. 0: never by age.",
            Kind::Number {
                min: 0,
                max: 3650,
                unit: "days".into(),
            },
        )
        .with_default(json!(30)),
        // --- Notifications: what reaches a device at all. Each device then picks its kinds.
        setting(
            "notify.permissions",
            "Permission prompts notify",
            "",
            Kind::Switch,
        )
        .with_default(json!(true))
        .per_project(),
        setting("notify.questions", "Questions notify", "", Kind::Switch)
            .with_default(json!(true))
        .per_project(),
        setting("notify.plans", "Plans to approve notify", "", Kind::Switch)
            .with_default(json!(true))
        .per_project(),
        setting(
            "notify.turns",
            "Finished turns notify",
            "Of interactive sessions and of sessions started from the panel.",
            Kind::Switch,
        )
        .with_default(json!(true))
        .per_project(),
        setting(
            "notify.delay_secs",
            "Wait before notifying",
            "So a prompt answered at the desk in the meantime never notifies a phone.",
            Kind::Number {
                min: 0,
                max: 3600,
                unit: "seconds".into(),
            },
        )
        .with_default(json!(15)),
        setting(
            "notify.desk_delay_secs",
            "Wait before notifying a device at the desk",
            "A browser on the computer you work at, marked so under Push on this device. Short, so that it stands in for a desktop notification; a prompt answered at once or a turn that goes on never shows.",
            Kind::Number {
                min: 0,
                max: 3600,
                unit: "seconds".into(),
            },
        )
        .with_default(json!(3)),
        setting(
            "notify.focused_delay_secs",
            "Wait while the session's window has focus",
            "",
            Kind::Number {
                min: 0,
                max: 3600,
                unit: "seconds".into(),
            },
        )
        .with_default(json!(120)),
        setting(
            "notify.workspaces",
            "Only these workspaces notify",
            "By name; with none listed, every session notifies.",
            Kind::List {
                max_items: 50,
                max: 100,
            },
        )
        .with_default(json!([]))
        .names_workspaces(),
        // --- Knowledge: the memories, issues and documents of the workspaces.
        setting(
            "knowledge.worktrees",
            "Tell every starting session to work in worktrees",
            "A session is told at its start to change a repository in a worktree of its own.",
            Kind::Switch,
        )
        .with_default(json!(false))
        .per_project(),
        setting(
            "knowledge.reflect",
            "Mark memories stale",
            "Once a day, a memory nobody verified or recalled for a while is marked: it stays \
            searchable and is left out of what a session is given.",
            Kind::Switch,
        )
        .with_default(json!(true)),
        setting(
            "knowledge.stale_unverified_days",
            "A memory nobody verified turns stale after",
            "0: never.",
            Kind::Number {
                min: 0,
                max: 3650,
                unit: "days".into(),
            },
        )
        .with_default(json!(90)),
        setting(
            "knowledge.stale_unrecalled_days",
            "A memory nobody recalled turns stale after",
            "0: never.",
            Kind::Number {
                min: 0,
                max: 3650,
                unit: "days".into(),
            },
        )
        .with_default(json!(60)),
        // --- Projects: which directories of a workspace are projects is the owner's to say.
        setting(
            "projects.claude_adds",
            "Claude adds projects without asking",
            "A session that writes a note into a directory that is no project yet makes it one. \
            Off: it asks, and you answer on its session or on the Projects page. A removed \
            project comes back only when you say so.",
            Kind::Switch,
        )
        .with_default(json!(false))
        .per_workspace(),
        // --- Terminals: the shells the machines keep.
        setting(
            "terminals.idle_hours",
            "An idle shell is ended after",
            "A shell can be given a time of its own on the Terminals page. 0: never.",
            Kind::Number {
                min: 0,
                max: 8760,
                unit: "hours".into(),
            },
        )
        .with_default(json!(24)),
        // --- Private projects: kept from other projects' sessions and, unless shown, from screens.
        setting(
            "private.project",
            "Private project",
            "Other projects' sessions never see its notes or sessions, and a device shows it \
            only when it shows private projects. Its own sessions still read the workspace; \
            what they write stays in the project.",
            Kind::Switch,
        )
        .with_default(json!(false))
        .of_project(),
        setting(
            "private.desktops",
            "Machines whose desktop leaves private projects out",
            "By name: their tray and ccdash status show no session of a private project, even when a device shows them.",
            Kind::List {
                max_items: 50,
                max: 100,
            },
        )
        .with_default(json!([])),
        // --- The Projects page as a hand arranged it: set there, no row in Settings.
        setting(
            "projects.pinned",
            "Pinned projects",
            "On top of the Projects page, in this order.",
            PROJECTS,
        )
        .names_projects(),
        setting(
            "projects.order",
            "Projects in an order of your own",
            "Before the others of their workspace, which come the latest first.",
            PROJECTS,
        )
        .names_projects(),
        setting(
            "projects.small",
            "Projects shown small",
            "Until something goes on there.",
            PROJECTS,
        )
        .names_projects(),
        // --- Appearance: what looks the same wherever it is looked at.
        setting(
            "appearance.background",
            "Background",
            "A pattern behind the page. It stays in its place while the page scrolls.",
            choice(&[
                (json!("none"), "None"),
                (json!("dots"), "Dots"),
                (json!("grid"), "Grid"),
                (json!("blueprint"), "Blueprint"),
                (json!("lines"), "Lines"),
                (json!("diagonal"), "Diagonal"),
                (json!("glow"), "Glow"),
            ]),
        )
        .with_default(json!("dots")),
        setting(
            "appearance.background_strength",
            "How strong the background is",
            "",
            choice(&[
                (json!("faint"), "Faint"),
                (json!("normal"), "Normal"),
                (json!("strong"), "Strong"),
            ]),
        )
        .with_default(json!("faint")),
        setting(
            "appearance.background_pages",
            "Pages with the background",
            "",
            choice(&[
                (json!("projects"), "Projects"),
                (json!("all"), "Every page"),
            ]),
        )
        .with_default(json!("projects")),
        // --- What runs under a session: its subagents and the sessions it started.
        setting(
            "agents.pane",
            "Agents in the list of sessions",
            "Auto is a square for each, and their names under the session you have open.",
            choice(&[
                (json!("auto"), "Auto"),
                (json!("squares"), "Squares"),
                (json!("names"), "Names"),
            ]),
        )
        .with_default(json!("auto")),
        setting(
            "agents.chat",
            "Agents at work in the chat",
            "Bars show who ran when and side by side with whom; the list, what each one does.",
            choice(&[(json!("bars"), "Bars over time"), (json!("list"), "List")]),
        )
        .with_default(json!("bars")),
        // --- The knowledge graph: how it is drawn, not what it is filtered to.
        setting(
            "graph.view",
            "The graph is drawn in",
            "",
            choice(&[(json!("2d"), "2D"), (json!("3d"), "3D")]),
        )
        .with_default(json!("2d")),
        setting(
            "graph.colour",
            "A note's colour says its",
            "",
            choice(&[
                (json!("kind"), "Kind"),
                (json!("project"), "Project"),
                (json!("age"), "Age"),
                (json!("links"), "Links"),
                (json!("recalls"), "Recalls"),
            ]),
        )
        .with_default(json!("kind")),
        setting(
            "graph.size",
            "A note's size says its",
            "",
            choice(&[
                (json!("recalls"), "Recalls"),
                (json!("links"), "Links"),
                (json!("same"), "Nothing: all the same"),
            ]),
        )
        .with_default(json!("recalls")),
        setting(
            "graph.layout",
            "The graph is laid out",
            "",
            choice(&[
                (json!("force"), "Free"),
                (json!("clusters"), "By project"),
                (json!("timeline"), "On a timeline"),
            ]),
        )
        .with_default(json!("force")),
        setting(
            "graph.physics",
            "The graph's physics",
            "How hard notes push apart, how long a link is and how strongly all are drawn to the \
            middle: set with the sliders on the graph.",
            Kind::Custom {
                editor: "graph_physics".into(),
            },
        )
        .with_default(json!({ "repulsion": 40, "distance": 30, "gravity": 0.05 }))
        .with_check(physics),
    ]
}

#[cfg(test)]
mod tests;
