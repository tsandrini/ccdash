//! Phone notifications. An open prompt or a finished turn notifies after a
//! short wait unless it ends first, and its notification is taken down once
//! it ends. Prompt notifications carry buttons that answer through
//! `/act/{key}/{action}` on the hub, so the phone (or a watch mirroring it)
//! answers without opening anything. The [`Composer`] turns the live state
//! into notes; a [`Sink`] delivers them (Web Push, in `push`), each to the
//! devices that see what it is about, with the buttons each may press
//! ([`button_code`]).

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tracing::warn;
use ts_rs::TS;

use crate::{
    model::{Activity, Ask, AskKind, Session},
    permissions::{Grant, Permission},
    settings::{Effective, Scope},
    state::State,
    util::{now_ms, truncate},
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
pub fn button_code(action: &str) -> Option<Permission> {
    let option = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    match action {
        "allow" | "deny" | "always" => Some(Permission::SessionsAnswer),
        _ if action.strip_prefix('o').is_some_and(option) => Some(Permission::SessionsAnswer),
        _ => None,
    }
}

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
    /// buttons the token may not press ([`button_code`]), and without the
    /// offer to answer in the panel when it may answer nothing. The notice
    /// itself stays: it opens the panel.
    pub fn granted(&self, grant: &Grant) -> Self {
        let buttons: Vec<Button> = self
            .buttons
            .iter()
            .filter(|b| button_code(&b.action).is_some_and(|code| grant.holds(code)))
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
        let private = crate::visibility::Private::of(&self.settings);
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
                && s.asks.is_empty()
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

/// A notification backend.
pub trait Sink: Send + 'static {
    const NAME: &'static str;
    fn publish(&self, note: &Note) -> impl Future<Output = Result<()>> + Send;
    fn delete(&self, seq: &str) -> impl Future<Output = Result<()>> + Send;
}

/// How long a note waits before it shows, in seconds: shared with whoever
/// changes it while the notes are being published.
#[derive(Debug, Clone)]
pub struct Delays {
    normal: Arc<AtomicU64>,
    focused: Arc<AtomicU64>,
}

impl Delays {
    pub fn new(normal: u64, focused: u64) -> Self {
        Self {
            normal: Arc::new(AtomicU64::new(normal)),
            focused: Arc::new(AtomicU64::new(focused)),
        }
    }

    /// The waits from now on; a note already waiting is measured anew.
    pub fn set(&self, normal: u64, focused: u64) {
        self.normal.store(normal, Ordering::Relaxed);
        self.focused.store(focused, Ordering::Relaxed);
    }

    fn of(&self, focused: bool) -> u64 {
        let wait = if focused { &self.focused } else { &self.normal };
        wait.load(Ordering::Relaxed)
    }
}

/// Publishes notes to `sink` once their wait passes and deletes the ones
/// that ended.
pub async fn run<S: Sink>(delays: Delays, mut rx: watch::Receiver<Vec<Note>>, sink: S) {
    let mut shown: HashSet<String> = HashSet::new();
    let mut last_error = None;
    loop {
        let notes = rx.borrow_and_update().clone();
        let now = now_ms();
        let live: HashSet<&str> = notes.iter().map(|n| n.seq.as_str()).collect();
        let ended: Vec<String> = shown
            .iter()
            .filter(|seq| !live.contains(seq.as_str()))
            .cloned()
            .collect();
        for seq in ended {
            shown.remove(&seq);
            report::<S>(sink.delete(&seq).await, &mut last_error);
        }
        let mut next = None::<i64>;
        for note in &notes {
            if shown.contains(&note.seq) {
                continue;
            }
            let wait = delays.of(note.focused);
            let due = note.opened_at + 1000 * i64::try_from(wait).unwrap_or(i64::MAX / 2000);
            if due <= now {
                shown.insert(note.seq.clone());
                report::<S>(sink.publish(note).await, &mut last_error);
            } else {
                next = Some(next.map_or(due, |n| n.min(due)));
            }
        }
        let sleep = next.map_or(Duration::from_secs(3600), |due| {
            Duration::from_millis(u64::try_from(due - now_ms()).unwrap_or(0))
        });
        tokio::select! {
            changed = rx.changed() => if changed.is_err() { return },
            () = tokio::time::sleep(sleep) => {}
        }
    }
}

/// Logs each new kind of failure once.
fn report<S: Sink>(result: Result<()>, last_error: &mut Option<String>) {
    match result {
        Ok(()) => *last_error = None,
        Err(e) => {
            let message = format!("{e:#}");
            if last_error.as_ref() != Some(&message) {
                warn!("{}: {message}", S::NAME);
                *last_error = Some(message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_waits_can_change_while_notes_are_published() {
        let delays = Delays::new(15, 120);
        let held = delays.clone();
        assert_eq!((held.of(false), held.of(true)), (15, 120));
        delays.set(0, 30);
        assert_eq!((held.of(false), held.of(true)), (0, 30));
    }
    use crate::{
        model::{Choice, Question},
        state::Effects,
        wire::{Envelope, Source},
        workspace::Workspaces,
    };

    const SID: &str = "11111111-2222-3333-4444-555555555555";

    fn state_with_prompt(ts: i64) -> State {
        let mut st = State::new("h".into(), Vec::new(), Workspaces::default());
        let mut fx = Effects::default();
        for (event, extra) in [
            ("UserPromptSubmit", json!({"prompt": "go"})),
            (
                "PermissionRequest",
                json!({"tool_name": "Bash", "tool_input": {"command": "ls"}}),
            ),
        ] {
            let mut payload =
                json!({"session_id": SID, "cwd": "/w/repo", "hook_event_name": event});
            payload
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            let env = Envelope {
                v: 1,
                source: Source::Hook,
                ts,
                pid: None,
                remote_id: None,
                applied_title: None,
                launch: None,
                project: None,
                branch: None,
                private: false,
                payload,
            };
            st.apply(&env, &mut fx);
        }
        st
    }

    fn tool_ask(at: i64) -> Ask {
        Ask {
            id: "a1".into(),
            agent_id: None,
            at,
            kind: AskKind::Tool {
                tool: "Bash".into(),
                description: Some("List files".into()),
                input: vec![("command".into(), "ls".into())],
                always: Some("Bash(ls *)".into()),
            },
        }
    }

    const WEB: &str = "http://10.0.0.2:7837/";

    fn composer() -> Composer {
        Composer::new(WEB.into(), 1_000)
    }

    /// A composer under the given settings, each set everywhere.
    fn preferring(values: &[(&str, serde_json::Value)], started_at: i64) -> Composer {
        let values: Vec<_> = values
            .iter()
            .map(|(key, value)| (*key, Scope::everywhere(), value.clone()))
            .collect();
        let mut composer = Composer::new("http://x".into(), started_at);
        composer.prefer(Arc::new(Effective::of(&values)));
        composer
    }

    fn payload_category(c: &Content) -> String {
        serde_json::to_value(c).unwrap()["category"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn prompts_get_buttons_with_their_key() {
        let mut st = state_with_prompt(2_000);
        assert!(st.add_ask(SID, tool_ask(2_000), &mut Effects::default()));
        let keys = HashMap::from([("a1", "k3y")]);
        let notes = composer().notes(&st, &keys, 3_000);
        let [note] = notes.as_slice() else {
            panic!("{notes:?}")
        };
        assert_eq!((note.seq.as_str(), note.opened_at), ("ask-a1", 2_000));
        let c = &note.content;
        assert_eq!(c.title, "repo: allow Bash?");
        assert_eq!(c.body, "List files\nls");
        assert_eq!(c.url, format!("http://10.0.0.2:7837/sessions/{SID}"));
        assert_eq!(
            (c.session.as_str(), c.secret.as_deref()),
            (SID, Some("k3y"))
        );
        assert_eq!(note.place, None, "a session in no workspace");
        assert!(c.urgent && !c.more);
        assert_eq!(c.category, Category::Permission);
        assert_eq!(payload_category(c), "permission");
        let actions: Vec<&str> = c.buttons.iter().map(|b| b.action.as_str()).collect();
        assert_eq!(actions, ["allow", "deny", "always"]);

        // The push payload carries them for the service worker to lay out, and never
        // the ask's own secret: the sink puts each device's link there.
        let payload = serde_json::to_value(c).unwrap();
        assert_eq!(payload.get("key"), None);
        assert_eq!(payload.get("secret"), None);
        assert!(!payload.to_string().contains("k3y"));
        assert_eq!(
            payload["buttons"][1],
            json!({"label": "Deny", "action": "deny"})
        );

        // Without a secret there is nothing to press.
        let notes = composer().notes(&st, &HashMap::new(), 3_000);
        assert!(notes[0].content.buttons.is_empty() && notes[0].content.secret.is_none());

        // Nothing from before the daemon started; nothing for turned-off kinds.
        let late = Composer::new("http://x".into(), 5_000);
        assert!(late.notes(&st, &keys, 6_000).is_empty());
        let quiet = preferring(&[("notify.permissions", json!(false))], 0);
        assert!(quiet.notes(&st, &keys, 3_000).is_empty());

        // Turned off in the panel while the hub runs, and on again.
        let mut live = composer();
        let off = [("notify.permissions", Scope::everywhere(), json!(false))];
        live.prefer(Arc::new(Effective::of(&off)));
        assert!(live.notes(&st, &keys, 3_000).is_empty());
        live.prefer(Arc::default());
        assert_eq!(live.notes(&st, &keys, 3_000).len(), 1);
    }

    #[test]
    fn a_device_gets_the_buttons_its_token_may_press() {
        use crate::permissions::Preset;

        let mut st = state_with_prompt(2_000);
        assert!(st.add_ask(SID, tool_ask(2_000), &mut Effects::default()));
        let notes = composer().notes(&st, &HashMap::from([("a1", "k3y")]), 3_000);
        let full = &notes[0].content;
        let actions =
            |c: &Content| -> Vec<String> { c.buttons.iter().map(|b| b.action.clone()).collect() };
        // an owner's device: as composed
        assert_eq!(&full.granted(&Grant::OWNER), full);
        // one that answers nothing: the notice without a button and without the secret
        for grant in [
            Grant::Preset(Preset::ReadOnly),
            Grant::of([Permission::SessionsRead, Permission::PushManage]),
            Grant::of([Permission::SessionsReply, Permission::SessionsStop]),
        ] {
            let seen = full.granted(&grant);
            assert!(
                actions(&seen).is_empty() && seen.secret.is_none(),
                "{grant:?}"
            );
            assert_eq!(
                (&seen.title, &seen.body, &seen.url),
                (&full.title, &full.body, &full.url)
            );
        }
        let answers = Grant::of([Permission::SessionsAnswer]);
        assert_eq!(
            actions(&full.granted(&answers)),
            ["allow", "deny", "always"]
        );
        assert_eq!(full.granted(&answers).secret.as_deref(), Some("k3y"));
        // "Answer" (open the panel for the rest) only where the device may answer there
        let mut more = full.clone();
        more.more = true;
        assert!(more.granted(&answers).more);
        assert!(!more.granted(&Grant::Preset(Preset::ReadOnly)).more);

        for action in ["allow", "deny", "always", "o0", "o12"] {
            assert_eq!(
                button_code(action),
                Some(Permission::SessionsAnswer),
                "{action}"
            );
        }
        for action in ["", "o", "ox", "o-1", "open", "stop", "reply", "Allow"] {
            assert_eq!(button_code(action), None, "{action}");
        }
        assert_eq!(Category::Permission.reads(), Permission::SessionsRead);
        assert_eq!(Category::Turn.reads(), Permission::SessionsRead);
        assert_eq!(Category::WsHeld.reads(), Permission::WorkspaceRead);
    }

    #[test]
    fn questions_fit_their_options_into_three_buttons() {
        let session = |options: usize, multi: bool| {
            let mut s = state_with_prompt(2_000);
            let ask = Ask {
                id: "q".into(),
                agent_id: None,
                at: 2_000,
                kind: AskKind::Question {
                    questions: vec![Question {
                        question: "Which?".into(),
                        header: "Pick".into(),
                        options: (0..options)
                            .map(|i| Choice {
                                label: format!("opt{i}"),
                                description: String::new(),
                            })
                            .collect(),
                        multi_select: multi,
                    }],
                },
            };
            assert!(s.add_ask(SID, ask, &mut Effects::default()));
            s
        };
        let labels = |options, multi| -> (Vec<String>, bool) {
            let st = session(options, multi);
            let notes = composer().notes(&st, &HashMap::from([("q", "k")]), 3_000);
            let c = &notes[0].content;
            (c.buttons.iter().map(|b| b.label.clone()).collect(), c.more)
        };
        assert_eq!(
            labels(3, false),
            (vec!["opt0".into(), "opt1".into(), "opt2".into()], false)
        );
        assert_eq!(labels(4, false), (vec!["opt0".into(), "opt1".into()], true));
        assert_eq!(labels(2, true), (Vec::new(), true));
    }

    #[test]
    fn finished_turns_notify_with_the_reply() {
        let mut st = state_with_prompt(2_000);
        let mut fx = Effects::default();
        let env = Envelope {
            v: 1,
            source: Source::Hook,
            ts: 4_000,
            pid: None,
            remote_id: None,
            applied_title: None,
            launch: None,
            project: None,
            branch: None,
            private: false,
            payload: json!({"session_id": SID, "hook_event_name": "Stop",
                "last_assistant_message": "All done."}),
        };
        st.apply(&env, &mut fx);
        let notes = composer().notes(&st, &HashMap::new(), 5_000);
        assert_eq!(notes[0].seq, format!("turn-{SID}-4000"));
        assert_eq!(notes[0].content.body, "All done.");
        assert_eq!(notes[0].content.category, Category::Turn);
        assert_eq!(Category::parse("ws_held"), Some(Category::WsHeld));
        assert!(
            Category::ALL
                .iter()
                .all(|c| Category::parse(c.name()) == Some(*c))
        );
        assert!(!notes[0].content.urgent && notes[0].content.buttons.is_empty());

        let elsewhere = preferring(&[("notify.workspaces", json!(["work"]))], 0);
        assert!(elsewhere.notes(&st, &HashMap::new(), 5_000).is_empty());
        let no_turns = preferring(&[("notify.turns", json!(false))], 0);
        assert!(no_turns.notes(&st, &HashMap::new(), 5_000).is_empty());
    }

    #[test]
    fn a_workspace_and_a_project_notify_as_they_set_it() {
        // a session in the project `repo` of the workspace `w`, waiting on a permission
        let mut st = State::new(
            "h".into(),
            Vec::new(),
            Workspaces::new(&["/w".into()], "/home"),
        );
        let mut fx = Effects::default();
        for event in ["UserPromptSubmit", "PermissionRequest"] {
            let env = Envelope {
                v: 1,
                source: Source::Hook,
                ts: 2_000,
                pid: None,
                remote_id: None,
                applied_title: None,
                launch: None,
                project: None,
                branch: None,
                private: false,
                payload: json!({"session_id": SID, "cwd": "/w/repo", "hook_event_name": event,
                    "prompt": "go", "tool_name": "Bash", "tool_input": {"command": "ls"}}),
            };
            st.apply(&env, &mut fx);
        }
        assert!(st.add_ask(SID, tool_ask(2_000), &mut Effects::default()));
        let session = st.session(SID).unwrap();
        assert_eq!(
            (session.workspace.as_deref(), session.project.as_deref()),
            (Some("w"), Some("repo"))
        );
        // a note says where what it is about stands: a device held to other workspaces is not sent it
        let placed = Composer::new("http://x".into(), 0).notes(&st, &HashMap::new(), 3_000);
        assert_eq!(placed[0].place, Some(("w".into(), Some("repo".into()))));
        let notes = |values: &[(&str, Scope, serde_json::Value)]| {
            let mut composer = Composer::new("http://x".into(), 0);
            composer.prefer(Arc::new(Effective::of(values)));
            composer.notes(&st, &HashMap::new(), 3_000).len()
        };
        let key = "notify.permissions";
        assert_eq!(notes(&[]), 1, "the default");
        // off everywhere, on for the workspace, off again for the project
        assert_eq!(notes(&[(key, Scope::everywhere(), json!(false))]), 0);
        let workspace = [
            (key, Scope::everywhere(), json!(false)),
            (key, Scope::workspace("w"), json!(true)),
        ];
        assert_eq!(notes(&workspace), 1);
        let project = [
            (key, Scope::workspace("w"), json!(true)),
            (key, Scope::project("w", "repo"), json!(false)),
        ];
        assert_eq!(notes(&project), 0);
        // another project's setting is nothing to this session
        assert_eq!(
            notes(&[(key, Scope::project("w", "other"), json!(false))]),
            1
        );
    }

    #[test]
    fn background_sessions_notify_unless_claude_started_them() {
        let mut st = state_with_prompt(2_000);
        let mut fx = Effects::default();
        let poll = |st: &mut State, fx: &mut Effects| {
            st.agents(
                &[crate::state::AgentEntry {
                    session_id: SID.into(),
                    kind: Some("background".into()),
                    ..Default::default()
                }],
                3_000,
                fx,
            );
        };
        poll(&mut st, &mut fx);
        let stop = Envelope {
            v: 1,
            source: Source::Hook,
            ts: 4_000,
            pid: None,
            remote_id: None,
            applied_title: None,
            launch: None,
            project: None,
            branch: None,
            private: false,
            payload: json!({"session_id": SID, "hook_event_name": "Stop",
                "last_assistant_message": "Done."}),
        };
        st.apply(&stop, &mut fx);
        // the owner's, started in a terminal
        let notes = composer().notes(&st, &HashMap::new(), 5_000);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].content.title.ends_with(": your turn"));
        assert!(st.set_launched(SID, None, &mut fx));
        let notes = composer().notes(&st, &HashMap::new(), 5_000);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].content.title.starts_with("Finished: "));
        assert_eq!(notes[0].content.body, "Done.");
        // an agent answers to the session that started it
        let mut agent = state_with_prompt(2_000);
        let mut fx = Effects::default();
        let parent = Envelope {
            ts: 2_100,
            private: false,
            payload: json!({"session_id": "other", "hook_event_name": "PreToolUse",
                "tool_name": "Bash", "tool_input": {"command": "claude --bg go"}}),
            ..stop.clone()
        };
        agent.apply(&parent, &mut fx);
        let start = Envelope {
            ts: 2_200,
            private: false,
            payload: json!({"session_id": "child", "hook_event_name": "SessionStart",
                "source": "startup"}),
            ..stop.clone()
        };
        agent.apply(&start, &mut fx);
        let done = Envelope {
            private: false,
            payload: json!({"session_id": "child", "hook_event_name": "Stop",
                "last_assistant_message": "Done."}),
            ..stop
        };
        agent.apply(&done, &mut fx);
        agent.agents(
            &[crate::state::AgentEntry {
                session_id: "child".into(),
                kind: Some("background".into()),
                pid: Some(1),
                ..Default::default()
            }],
            4_500,
            &mut fx,
        );
        assert!(agent.session("child").is_some_and(Session::is_agent));
        assert!(
            composer()
                .notes(&agent, &HashMap::new(), 5_000)
                .iter()
                .all(|n| n.content.session != "child")
        );
    }
}
