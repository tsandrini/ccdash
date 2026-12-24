//! Notifications, on the phone and in a browser at the desk. An open
//! prompt or a finished turn notifies after a wait unless it ends first,
//! and its notification is taken down once it ends. The wait is a device's
//! own ([`Audience`]): a few seconds for one at the desk, which stands in
//! for a desktop notification, longer for every other, so that a prompt
//! answered at the desk never reaches the phone; while the session's own
//! window has focus, the longest for both ([`Delays`], [`Stages`]). Prompt
//! notifications carry buttons that answer through `/act/{key}/{action}`
//! on the hub, so the phone (or a watch mirroring it) answers without
//! opening anything. The [`Composer`] turns the live state into notes; a
//! [`Sink`] delivers them (Web Push, in `push`), each to the devices that
//! see what it is about, with the buttons each may press
//! ([`button_codes`]).

mod run;

pub use run::run;

use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{
    TS,
    model::{Activity, Ask, AskKind, ProjectAsk, Session},
    permissions::{Grant, Permission},
    settings::{Effective, Scope},
    state::State,
    util::truncate,
};

const BODY_LEN: usize = 400;
const LABEL_LEN: usize = 40;
/// At most three buttons; the service worker fits the phone's own limit
/// from the same list.
const MAX_BUTTONS: usize = 3;

/// A notification that is due once its wait passes.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    /// Identifies the notification (the push tag); the delete addresses it.
    pub seq: String,
    pub opened_at: i64,
    /// The session's window has keyboard focus.
    pub focused: bool,
    /// The workspace and the project of what it is about (a session, a
    /// unit of the workspace sync); none for what stands in no workspace.
    /// A device whose token is held to some workspaces is sent it only for
    /// one of those, so never for what stands in none.
    pub place: Option<(String, Option<String>)>,
    /// About a private project: a device that does not show them gets
    /// [`Content::private`] instead.
    pub private: bool,
    pub content: Content,
}

/// What kind of thing a notification is about; a device mutes kinds
/// (Settings › This device), the hub skips it for those.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// A tool call waiting for permission.
    Permission,
    /// `AskUserQuestion`.
    Question,
    /// A plan to approve.
    Plan,
    /// A finished turn.
    Turn,
    /// A held workspace snapshot.
    WsHeld,
    /// A workspace conflict.
    WsConflict,
    /// A new directory over the threshold.
    WsNew,
    /// A unit failing for a while.
    WsFailing,
}

impl Category {
    /// Every kind, in the order the settings list them.
    pub const ALL: [Category; 8] = [
        Self::Permission,
        Self::Question,
        Self::Plan,
        Self::Turn,
        Self::WsHeld,
        Self::WsConflict,
        Self::WsNew,
        Self::WsFailing,
    ];

    /// The name a subscription's `categories` list uses.
    pub fn name(self) -> &'static str {
        match self {
            Self::Permission => "permission",
            Self::Question => "question",
            Self::Plan => "plan",
            Self::Turn => "turn",
            Self::WsHeld => "ws_held",
            Self::WsConflict => "ws_conflict",
            Self::WsNew => "ws_new",
            Self::WsFailing => "ws_failing",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == name)
    }

    /// The permission that reads what a notification of this kind tells:
    /// a device whose token lacks it is not sent one.
    pub fn reads(self) -> Permission {
        match self {
            Self::Permission | Self::Question | Self::Plan | Self::Turn => Permission::SessionsRead,
            Self::WsHeld | Self::WsConflict | Self::WsNew | Self::WsFailing => {
                Permission::WorkspaceRead
            }
        }
    }
}

/// The permission the button `action` needs: a device is sent the button
/// only when its token holds it, and `/act` takes its press only then.
/// Every button answers a prompt today (`allow`, `deny`, `always`,
/// `o<n>`); one that replies or stops a session gets its own code here.
/// None for what is no button.
///
/// The answers to a project a session asks for (`project_allow`,
/// `project_deny`) take the code that manages projects too.
pub fn button_codes(action: &str) -> Option<&'static [Permission]> {
    const ANSWER: &[Permission] = &[Permission::SessionsAnswer];
    const PROJECT: &[Permission] = &[Permission::SessionsAnswer, Permission::ProjectsManage];
    let option = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    match action {
        "allow" | "deny" | "always" => Some(ANSWER),
        PROJECT_ALLOW | PROJECT_DENY => Some(PROJECT),
        _ if action.strip_prefix('o').is_some_and(option) => Some(ANSWER),
        _ => None,
    }
}

/// The buttons of a project request's notification: add or restore it,
/// and refuse.
pub const PROJECT_ALLOW: &str = "project_allow";
pub const PROJECT_DENY: &str = "project_deny";

/// What every backend shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Content {
    pub title: String,
    pub body: String,
    /// The session the notification is about.
    pub session: String,
    /// Deep link into the panel: the session's page.
    pub url: String,
    /// The ask's own secret, when the prompt answers from a button. It
    /// never leaves the hub: each device's link is made from it and from
    /// the device's subscription (`push::act_key`).
    #[serde(skip)]
    pub secret: Option<String>,
    pub buttons: Vec<Button>,
    /// More answers than buttons: offer opening the panel.
    pub more: bool,
    /// A prompt, as opposed to a finished turn.
    pub urgent: bool,
    pub category: Category,
}

impl Content {
    /// What a device that does not show private projects gets instead:
    /// no title, text, session or buttons; the link opens the panel.
    pub fn private(&self, web_url: &str) -> Self {
        let title = if self.urgent {
            "A private session needs you"
        } else {
            "A private session is done"
        };
        Self {
            title: title.into(),
            body: String::new(),
            session: String::new(),
            url: web_url.to_owned(),
            secret: None,
            buttons: Vec::new(),
            more: false,
            urgent: self.urgent,
            category: self.category,
        }
    }

    /// What a device whose token is granted `grant` gets: without the
    /// buttons the token may not press ([`button_codes`]), and without the
    /// offer to answer in the panel when it may answer nothing. The notice
    /// itself stays: it opens the panel.
    pub fn granted(&self, grant: &Grant) -> Self {
        let buttons: Vec<Button> = self
            .buttons
            .iter()
            .filter(|b| {
                button_codes(&b.action)
                    .is_some_and(|codes| codes.iter().all(|code| grant.holds(*code)))
            })
            .cloned()
            .collect();
        Self {
            secret: self.secret.clone().filter(|_| !buttons.is_empty()),
            more: self.more && grant.holds(Permission::SessionsAnswer),
            buttons,
            ..self.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Button {
    pub label: String,
    /// The `/act` action: `allow`, `deny`, `always`, `o<n>`.
    pub action: String,
}

/// Turns the live state into notification candidates.
pub struct Composer {
    /// What notifies, and where: the shared settings as last read.
    settings: Arc<Effective>,
    web_url: String,
    /// Things that started before the daemon did never notify.
    started_at: i64,
}

impl Composer {
    /// One that notifies as the settings' defaults say, until `prefer`.
    pub fn new(web_url: String, started_at: i64) -> Self {
        Self {
            settings: Arc::default(),
            web_url: web_url.trim_end_matches('/').to_owned(),
            started_at,
        }
    }

    /// What notifies from now on: the shared settings as they are. A kind
    /// (`notify.permissions`, `.questions`, `.plans`, `.turns`) is asked at
    /// the session's project, then its workspace, then everywhere.
    pub fn prefer(&mut self, settings: Arc<Effective>) {
        self.settings = settings;
    }

    /// Candidates for every open ask and finished turn; `keys` maps ask ids
    /// to their secrets, which the buttons' links are made from.
    pub fn notes(&self, state: &State, keys: &HashMap<&str, &str>, now: i64) -> Vec<Note> {
        let mut out = Vec::new();
        let only: Vec<String> = self.settings.get("notify.workspaces", &Scope::everywhere());
        let private = self.settings.private();
        for s in state.sessions() {
            let covered = only.is_empty() || s.workspace.as_ref().is_some_and(|w| only.contains(w));
            if s.activity == Activity::Gone || !covered {
                continue;
            }
            let place = s.workspace.clone().map(|ws| (ws, s.project.clone()));
            let private = s
                .workspace
                .as_deref()
                .is_some_and(|ws| private.holds(ws, s.project.as_deref()));
            let focused = state
                .focused()
                .is_some_and(|f| s.window.as_ref().is_some_and(|w| w.id == f));
            for ask in &s.asks {
                if ask.at < self.started_at || !self.wanted(&ask.kind, s) {
                    continue;
                }
                let key = keys.get(ask.id.as_str()).copied();
                out.push(Note {
                    seq: format!("ask-{}", ask.id),
                    opened_at: ask.at,
                    focused,
                    place: place.clone(),
                    private,
                    content: self.ask_content(s, ask, key),
                });
            }
            // NOTE: hooked only: unhooked turns come from the agents poll, which flaps
            if s.hooked
                && !s.is_agent()
                && s.activity == Activity::YourTurn
                && s.asks.iter().all(|a| a.kind.held_by_hub())
                && s.activity_since >= self.started_at
                && s.activity_since <= now
                && self.wants("notify.turns", s)
            {
                out.push(Note {
                    seq: format!("turn-{}-{}", s.id, s.activity_since),
                    opened_at: s.activity_since,
                    focused,
                    place,
                    private,
                    content: self.turn_content(s),
                });
            }
        }
        out.sort_by(|a, b| a.seq.cmp(&b.seq));
        out
    }

    /// Whether the kind `key` names notifies for this session.
    fn wants(&self, key: &str, s: &Session) -> bool {
        let scope = Scope::of_session(s.workspace.as_deref(), s.project.as_deref());
        self.settings.get(key, &scope)
    }

    fn wanted(&self, kind: &AskKind, s: &Session) -> bool {
        let key = match kind {
            AskKind::Tool { .. } => "notify.permissions",
            AskKind::Question { .. } => "notify.questions",
            AskKind::Plan { .. } => "notify.plans",
            AskKind::Project { .. } => "notify.permissions",
        };
        self.wants(key, s)
    }

    fn click(&self, s: &Session) -> String {
        format!("{}/sessions/{}", self.web_url, s.id)
    }

    fn ask_content(&self, s: &Session, ask: &Ask, key: Option<&str>) -> Content {
        let label = label(s);
        let mut buttons: Vec<Button> = Vec::new();
        let mut more = false;
        let button = |label: &str, action: &str| Button {
            label: truncate(label, LABEL_LEN),
            action: action.to_owned(),
        };
        let (title, body) = match &ask.kind {
            AskKind::Tool {
                tool,
                description,
                input,
                always,
            } => {
                let detail = input
                    .iter()
                    .find(|(k, _)| {
                        matches!(k.as_str(), "command" | "file_path" | "url" | "pattern")
                    })
                    .or(input.first())
                    .map(|(_, v)| v.as_str())
                    .unwrap_or_default();
                let body = [description.as_deref().unwrap_or_default(), detail]
                    .into_iter()
                    .filter(|t| !t.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                buttons.push(button("Allow", "allow"));
                buttons.push(button("Deny", "deny"));
                if always.is_some() {
                    buttons.push(button("Always", "always"));
                }
                (format!("{label}: allow {tool}?"), body)
            }
            AskKind::Question { questions } => {
                let body = questions
                    .iter()
                    .map(|q| {
                        let options = q
                            .options
                            .iter()
                            .map(|o| o.label.as_str())
                            .collect::<Vec<_>>()
                            .join(" · ");
                        format!("{}\n{options}", q.question)
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n");
                match questions.as_slice() {
                    [q] if !q.multi_select => {
                        let fits = q.options.len() <= MAX_BUTTONS;
                        let shown = if fits { MAX_BUTTONS } else { MAX_BUTTONS - 1 };
                        for (i, o) in q.options.iter().take(shown).enumerate() {
                            buttons.push(button(&o.label, &format!("o{i}")));
                        }
                        more = !fits;
                    }
                    _ => more = true,
                }
                (format!("{label} asks"), body)
            }
            AskKind::Plan { plan } => {
                buttons.push(button("Approve", "allow"));
                buttons.push(button("Keep planning", "deny"));
                (format!("{label}: plan ready"), plan.clone())
            }
            AskKind::Project {
                name, request, why, ..
            } => {
                let title = match request {
                    ProjectAsk::Add => {
                        buttons.push(button("Add", PROJECT_ALLOW));
                        format!("Claude wants a new project: {name}")
                    }
                    ProjectAsk::Restore => {
                        buttons.push(button("Restore", PROJECT_ALLOW));
                        format!("Claude wants a removed project back: {name}")
                    }
                    ProjectAsk::Create => {
                        buttons.push(button("Make", PROJECT_ALLOW));
                        format!("Claude wants to make a project: {name}")
                    }
                };
                buttons.push(button("Refuse", PROJECT_DENY));
                let body = match why.as_deref() {
                    Some(why) => format!("{label}\n{why}"),
                    None => label.clone(),
                };
                (title, body)
            }
        };
        if key.is_none() {
            buttons.clear();
        }
        Content {
            title,
            body: truncate(&body, BODY_LEN),
            session: s.id.clone(),
            url: self.click(s),
            secret: key.map(str::to_owned),
            buttons,
            more,
            urgent: true,
            category: match &ask.kind {
                AskKind::Tool { .. } => Category::Permission,
                AskKind::Question { .. } => Category::Question,
                AskKind::Plan { .. } => Category::Plan,
                AskKind::Project { .. } => Category::Permission,
            },
        }
    }

    fn turn_content(&self, s: &Session) -> Content {
        let body = match (&s.waiting_for, &s.reply) {
            (Some(error), _) if error.starts_with("error:") => error.clone(),
            (_, Some(reply)) if !reply.text.trim().is_empty() => reply.text.clone(),
            _ => "Claude finished.".into(),
        };
        // NOTE: a session started from the panel has no terminal: it finished
        let title = if s.launched {
            format!("Finished: {}", label(s))
        } else {
            format!("{}: your turn", label(s))
        };
        Content {
            title,
            body: truncate(&body, BODY_LEN),
            session: s.id.clone(),
            url: self.click(s),
            secret: None,
            buttons: Vec::new(),
            more: false,
            urgent: false,
            category: Category::Turn,
        }
    }
}

/// A session's name for a line of text: its title, name or directory.
pub fn label(s: &Session) -> String {
    let label = s
        .title
        .clone()
        .or_else(|| s.name.clone())
        .unwrap_or_else(|| {
            Path::new(&s.cwd).file_name().map_or_else(
                || s.id.chars().take(8).collect(),
                |n| n.to_string_lossy().into(),
            )
        });
    truncate(&label, LABEL_LEN)
}

/// The devices a note is due for at one time: each of the two has its own
/// wait ([`Delays`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Audience {
    /// The devices at the desk (`push::Subscription::desk`): a browser on
    /// the computer the owner works at.
    Desk,
    /// Every other device: a phone, a tablet.
    Away,
}

impl Audience {
    /// Both, in the order a note is published to them when it is due for
    /// both at once.
    pub const ALL: [Audience; 2] = [Self::Desk, Self::Away];
}

/// A notification backend.
pub trait Sink: Send + 'static {
    const NAME: &'static str;
    /// Sends `note` to the devices of `to` that were not sent it yet.
    fn publish(&self, note: &Note, to: Audience) -> impl Future<Output = Result<()>> + Send;
    /// Takes the note `seq` down wherever it was sent.
    fn delete(&self, seq: &str) -> impl Future<Output = Result<()>> + Send;
}

/// How long a note waits before it shows, in seconds: shared with whoever
/// changes it while the notes are being published.
#[derive(Debug, Clone)]
pub struct Delays {
    desk: Arc<AtomicU64>,
    normal: Arc<AtomicU64>,
    focused: Arc<AtomicU64>,
}

impl Delays {
    /// The waits of a device at the desk (`notify.desk_delay_secs`), of
    /// every other (`notify.delay_secs`) and of both while the session's
    /// window has focus (`notify.focused_delay_secs`).
    pub fn new(desk: u64, normal: u64, focused: u64) -> Self {
        Self {
            desk: Arc::new(AtomicU64::new(desk)),
            normal: Arc::new(AtomicU64::new(normal)),
            focused: Arc::new(AtomicU64::new(focused)),
        }
    }

    /// The waits from now on; a note already waiting is measured anew.
    pub fn set(&self, desk: u64, normal: u64, focused: u64) {
        self.desk.store(desk, Ordering::Relaxed);
        self.normal.store(normal, Ordering::Relaxed);
        self.focused.store(focused, Ordering::Relaxed);
    }

    fn of(&self, to: Audience, focused: bool) -> u64 {
        let wait = match (focused, to) {
            (true, _) => &self.focused,
            (false, Audience::Desk) => &self.desk,
            (false, Audience::Away) => &self.normal,
        };
        wait.load(Ordering::Relaxed)
    }

    /// When `note` is due for `to`, in milliseconds.
    fn due(&self, note: &Note, to: Audience) -> i64 {
        let wait = i64::try_from(self.of(to, note.focused)).unwrap_or(i64::MAX);
        note.opened_at.saturating_add(wait.saturating_mul(1000))
    }
}

/// The notifier's bookkeeping, apart from the sink it publishes to: whom
/// each live note went out to so far.
#[derive(Debug, Default)]
pub struct Stages {
    /// The audiences each live note was published to, by its `seq`.
    shown: HashMap<String, Vec<Audience>>,
}

/// What [`Stages::step`] found to do.
#[derive(Debug, Default, PartialEq)]
pub struct Due<'a> {
    /// Notes that were published and are no more: to take down.
    pub ended: Vec<String>,
    /// Notes whose wait for an audience has passed, each with that
    /// audience: to publish, in this order.
    pub publish: Vec<(&'a Note, Audience)>,
    /// When the next wait passes, in milliseconds; none when nothing waits.
    pub next: Option<i64>,
}

impl Stages {
    /// What is to be done at `now` (milliseconds) for the notes as they
    /// are, under `delays`, and marks it done. A note is due for each
    /// audience once, after that audience's wait; one that ended between
    /// two of them goes to the later one no more and is taken down where
    /// it went.
    pub fn step<'a>(&mut self, notes: &'a [Note], delays: &Delays, now: i64) -> Due<'a> {
        let mut due = Due::default();
        self.shown.retain(|seq, _| {
            let live = notes.iter().any(|n| &n.seq == seq);
            if !live {
                due.ended.push(seq.clone());
            }
            live
        });
        due.ended.sort();
        for note in notes {
            for to in Audience::ALL {
                if self.shown.get(&note.seq).is_some_and(|s| s.contains(&to)) {
                    continue;
                }
                let at = delays.due(note, to);
                if at <= now {
                    self.shown.entry(note.seq.clone()).or_default().push(to);
                    due.publish.push((note, to));
                } else {
                    due.next = Some(due.next.map_or(at, |next| next.min(at)));
                }
            }
        }
        due
    }
}

#[cfg(test)]
mod tests;
