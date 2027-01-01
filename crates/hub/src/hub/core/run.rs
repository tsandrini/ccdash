//! The task's loop: one `Cmd` after the other, each handed to the method
//! of `Core` that carries it out.

use anyhow::Result;
use tokio::sync::mpsc;
use tracing::{info, warn};

use super::{Cmd, Core, Dirs, Input, Located, PlaceHost, ProjectPlaces};
use crate::{
    machine::Power,
    model::Update,
    projects::ProjectReply,
    protocol::{Call, Reply, ToCollector},
    state::{Effects, StoreMsg},
    terminal::hub::HostShells,
    util::now_ms,
    wire::Envelope,
    workspace::{conflicts, setup},
    worktrees::WorktreeReply,
    wrap_up,
};

pub(super) async fn run(mut core: Core, mut rx: mpsc::Receiver<Cmd>) {
    while let Some(cmd) = rx.recv().await {
        match cmd {
            Cmd::Input(host, mut input) => {
                let mut fx = Effects::default();
                let Some(opened) = core.before(&host, &mut input) else {
                    continue;
                };
                let Some(state) = core.states.get_mut(&host) else {
                    continue;
                };
                let mut nonce = None;
                let mut asked_project = None;
                match input {
                    Input::Envelope(env) => {
                        state.apply(&env, &mut fx);
                        if let (Some(launch), Some(id)) =
                            (&env.launch, env.payload["session_id"].as_str())
                        {
                            nonce = Some((launch.clone(), id.to_owned()));
                        }
                        asked_project = start_project(&env);
                    }
                    Input::Agents(list, now, dead) => {
                        state.report_dead(&dead);
                        state.agents(&list, now, &mut fx);
                    }
                    Input::Niri(event) => state.niri(event, &mut fx),
                    Input::Procs(polls, now) => state.resources(polls, now, &mut fx),
                    Input::Usage(limits, now) => state.usage(limits, now, &mut fx),
                    Input::Telemetry(records) => {
                        for r in records {
                            fx.store.push(StoreMsg::Telemetry {
                                ts: r.ts,
                                session: r.session,
                                name: r.name,
                                data: r.data,
                            });
                        }
                    }
                }
                core.flush(&host, fx);
                for (id, ts) in opened {
                    core.arrive(&host, &id, ts);
                }
                if let Some((launch, session)) = nonce {
                    core.link(&host, &launch, &session);
                }
                if let Some(asked) = asked_project {
                    core.ask_project(&host, asked);
                }
                core.link_printed(&host);
            }
            Cmd::Tick(now) => {
                core.expire_launches(now);
                core.expire_waking(now);
                core.expire_requests(now);
                core.workspace_flush(now);
                core.end_idle_shells(now);
                let hosts: Vec<String> = core.states.keys().cloned().collect();
                for host in hosts {
                    let mut fx = Effects::default();
                    if let Some(state) = core.states.get_mut(&host) {
                        state.tick(now, &mut fx);
                    }
                    core.flush(&host, fx);
                }
            }
            Cmd::Snapshot(reply) => {
                let _ = reply.send(core.snapshot(now_ms()));
            }
            #[cfg(test)]
            Cmd::Written(reply) => {
                let store = core.store.clone();
                tokio::spawn(async move {
                    // NOTE: the store's writer takes its work in turn
                    let _ = store.exec(|_| ()).await;
                    let _ = reply.send(());
                });
            }
            Cmd::Resolve(key, reply) => {
                let _ = reply.send(core.resolve(&key).map(|(_, s)| s.clone()));
            }
            Cmd::Rename(key, title, reply) => {
                let _ = reply.send(core.rename(&key, &title));
            }
            Cmd::SetProject {
                key,
                project,
                reply,
            } => {
                let _ = reply.send(core.set_project(&key, project));
            }
            Cmd::Reply(key, text, reply) => {
                let _ = reply.send(core.reply(&key, &text, false));
            }
            Cmd::MarkResolved { key, reply } => {
                let _ = reply.send(core.reply(&key, wrap_up::PROMPT, true));
            }
            Cmd::KeepOpen { key, reply } => {
                let _ = reply.send(core.keep_open(&key));
            }
            Cmd::Message {
                key,
                text,
                by,
                reply,
            } => core.message(&key, &text, by, reply),
            Cmd::Inbox { session, inbox } => core.set_inbox(&session, inbox),
            Cmd::Delivered { session } => {
                core.acks.insert(session.clone());
                core.set_inbox(&session, Vec::new());
            }
            Cmd::Injected { host, session } => core.injected(&host, &session),
            Cmd::SessionOf { host, who, reply } => {
                let _ = reply.send(core.session_of(&host, &who).cloned());
            }
            Cmd::ChatEvent { host, event } => core.chat_event(&host, event),
            Cmd::Answer {
                key,
                ask,
                answer,
                reply,
            } => {
                let _ = reply.send(core.answer_session(&key, &ask, &answer, "web"));
            }
            Cmd::AnswerRequest {
                ask,
                answer,
                by,
                reply,
            } => core.answer_request(&ask, &answer, by, reply),
            Cmd::ProjectRequested {
                waiter,
                name,
                result,
            } => core.project_requested(waiter, &name, result),
            Cmd::ProjectDecided {
                id,
                decision,
                result,
                reply,
            } => core.request_decided(&id, &decision, result, reply),
            Cmd::ProjectsChanged { workspace, added } => match added {
                Some((name, session)) => {
                    core.project_added(&workspace, &name, session);
                    core.requests_settle(&workspace);
                }
                None => {
                    core.requests_settle(&workspace);
                    core.notes_resync(Some(workspace));
                }
            },
            Cmd::Requests(reply) => {
                let _ = reply.send(core.requests_view());
            }
            Cmd::Button { press, reply } => {
                let _ = reply.send(core.button(&press));
            }
            Cmd::CollectorOpen {
                host,
                conn,
                protocol,
                unknown_keys,
                terminals,
                features,
                place,
                addr,
                tx,
            } => core.collector_open(
                host,
                conn,
                (protocol, unknown_keys),
                terminals,
                features,
                place,
                addr,
                tx,
            ),
            Cmd::CollectorRefused {
                host,
                protocol,
                reason,
            } => core.collector_refused(&host, protocol, reason),
            Cmd::Unsupported { host, kind, echo } => core.unsupported(host, &kind, &echo),
            Cmd::HubUnknownKeys(keys) => {
                core.hub.unknown_keys = keys;
                let _ = core.updates.send(Update::Hub {
                    hub: core.hub.clone(),
                });
            }
            Cmd::Here { addr, reply } => {
                let _ = reply.send(
                    core.links
                        .iter()
                        .find(|(_, l)| l.addr == Some(addr))
                        .map(|(host, _)| host.clone()),
                );
            }
            Cmd::CollectorClosed { host, conn } => core.collector_closed(&host, conn),
            Cmd::ChannelOpen { host, pid } => core.channel(&host, pid, true),
            Cmd::ChannelClosed { host, pid } => core.channel(&host, pid, false),
            Cmd::Ask { host, id, envelope } => core.open_ask(&host, id, &envelope),
            Cmd::AskGone { host, id } => {
                if let Some(p) = core.pending.get(&id).filter(|p| p.host == host) {
                    let session = p.session.clone();
                    core.pending.remove(&id);
                    let mut fx = Effects::default();
                    if let Some(state) = core.states.get_mut(&host) {
                        state.remove_ask(&session, &id, &mut fx);
                    }
                    core.flush(&host, fx);
                }
            }
            Cmd::Call { host, id, call } => {
                let result = match call {
                    Call::Guard { who } => {
                        let reason = core.guard(&host, &who, now_ms());
                        core.tell(
                            &host,
                            ToCollector::Result {
                                id,
                                result: Ok(Reply::Guard(reason)),
                            },
                        );
                        continue;
                    }
                    Call::Rename { session, title } => core.rename(&session, &title),
                    Call::Reply { session, text } => core.reply(&session, &text, false),
                    Call::Answer {
                        session,
                        ask,
                        answer,
                    } => core.answer_session(&session, &ask, &answer, "desktop"),
                    other => {
                        core.knowledge_call(&host, Some(id), other, now_ms());
                        continue;
                    }
                };
                core.tell(
                    &host,
                    ToCollector::Result {
                        id,
                        result: result.map(|s| Reply::Session(Box::new(s))),
                    },
                );
            }
            Cmd::Queued { host, call, at } => core.knowledge_call(&host, None, call, at),
            Cmd::NotesChanged { notes } => core.notes_changed(notes),
            Cmd::Chat { session, reply } => {
                let _ = reply.send(core.chats.get(&session));
            }
            Cmd::SettingsChanged => {
                core.apply_settings();
                let _ = core.updates.send(Update::Settings);
            }
            Cmd::HarnessChanged(change) => core.harness_changed(change),
            Cmd::HarnessStands => core.harness_stands(),
            Cmd::HarnessProposed(waiting) => {
                core.proposed = waiting;
                core.refresh_notes();
            }
            Cmd::HarnessNeed { host, id, version } => core.harness_need(&host, id, version),
            Cmd::HarnessOn { host, entries } => core.harness_on(host, entries),
            Cmd::HarnessChangedOn { host, body } => core.harness_changed_on(&host, body),
            Cmd::NotesResync { workspace } => core.notes_resync(workspace),
            Cmd::Reflect => core.reflect(),
            Cmd::Launch { req, reply } => {
                let _ = reply.send(core.launch(req));
            }
            Cmd::LaunchOf(id, reply) => {
                let _ = reply.send(core.launches.get(&id).map(|s| s.launch.clone()));
            }
            Cmd::Draft { key, text, reply } => {
                let _ = reply.send(core.set_draft(&key, text));
            }
            Cmd::Edit {
                key,
                host,
                text,
                reply,
            } => {
                let _ = reply.send(core.edit_draft(&key, &host, text));
            }
            Cmd::EditCancel { key, reply } => {
                let _ = reply.send(core.cancel_edit(&key));
            }
            Cmd::Edited {
                host,
                id,
                key,
                text,
                error,
            } => core.edited(&host, &id, &key, text, error),
            Cmd::Launched {
                host,
                launch,
                session,
                error,
            } => core.launched(&host, &launch, session, error),
            Cmd::Settled {
                host,
                launch,
                behind,
            } => core.files_settled(&host, &launch, behind, now_ms()),
            Cmd::Stop { key, reply } => match core.stop(&key) {
                Ok(id) => core.stops.entry(id).or_default().push(reply),
                Err(e) => {
                    let _ = reply.send(Err(e));
                }
            },
            Cmd::Stopped {
                host,
                session,
                error,
            } => core.stopped(&host, &session, error),
            Cmd::Interrupt { key, reply } => {
                let _ = reply.send(core.interrupt(&key));
            }
            Cmd::Interrupted { host, session, at } => core.interrupted(&host, &session, at),
            Cmd::Forget { key, reply } => {
                let _ = reply.send(core.forget(&key));
            }
            Cmd::Open { key, reply } => {
                let _ = reply.send(core.open(&key));
            }
            Cmd::Dirs { host, dirs } => {
                core.dirs.insert(host, dirs);
            }
            Cmd::Worktrees { host, worktrees } => {
                let now = now_ms();
                let seen = worktrees
                    .iter()
                    .map(|w| crate::worktrees::log::Seen {
                        path: w.path.clone(),
                        workspace: w.workspace.clone(),
                        project: w.project.clone(),
                        name: w.name.clone(),
                        branch: w.branch.clone(),
                        files: w.changed + w.untracked,
                        ahead: w.ahead.unwrap_or(0),
                        made_by: w.made_by.clone(),
                        made_at: w.made_at,
                        sessions: core.sessions_in(&host, &w.path),
                        travels: core
                            .worktree_unit(&host, &w.path)
                            .and_then(|unit| core.unit_sync(&host, &unit))
                            .is_some_and(|sync| sync.travels),
                    })
                    .collect();
                core.store
                    .send(&host, StoreMsg::Worktrees { ts: now, seen });
                core.worktrees.insert(host.clone(), (now, worktrees));
                let _ = core.updates.send(Update::Worktrees { host });
            }
            Cmd::WorktreeList(reply) => {
                let _ = reply.send(core.worktree_list());
            }
            Cmd::Terminals { host, shells } => {
                core.terminals.insert(host.clone(), shells);
                let _ = core.updates.send(Update::Terminals { host });
            }
            Cmd::TerminalList(reply) => {
                let mut hosts: Vec<HostShells> = core
                    .terminals
                    .iter()
                    .map(|(host, shells)| HostShells {
                        host: host.clone(),
                        shells: shells.clone(),
                    })
                    .collect();
                hosts.sort_by(|a, b| a.host.cmp(&b.host));
                let _ = reply.send(hosts);
            }
            Cmd::TerminalHost { host, reply } => {
                let _ = reply.send(core.terminal_host(&host));
            }
            Cmd::TerminalAsk {
                host,
                id,
                what,
                answer,
            } => core.terminal_ask(&host, id, what, answer),
            Cmd::TerminalAnswer { host, ask, error } => {
                // NOTE: an answer from another machine than the one asked is not one
                if let Some((asked, answer)) = core.terminal_waits.remove(&ask) {
                    if asked == host {
                        let _ = answer.send(error.map_or(Ok(()), Err));
                    } else {
                        core.terminal_waits.insert(ask, (asked, answer));
                    }
                }
            }
            Cmd::WorktreeAsk {
                host,
                path,
                what,
                reply,
            } => core.worktree_ask(&host, path, what, reply),
            Cmd::PathAsk {
                host,
                dir,
                name,
                reply,
            } => core.path_ask(&host, dir, name, reply),
            Cmd::PathAnswer {
                host,
                id,
                listed,
                error,
            } => {
                // NOTE: an answer from another machine than the one asked is not one
                if let Some((asked, reply)) = core.path_waits.remove(&id) {
                    if asked == host {
                        let _ = reply.send(error.map_or(Ok(listed), Err));
                    } else {
                        core.path_waits.insert(id, (asked, reply));
                    }
                }
            }
            Cmd::DirectoryAsk {
                host,
                dir,
                op,
                reply,
            } => core.directory_ask(&host, dir, op, reply),
            Cmd::DirectoryAnswer {
                host,
                id,
                facts,
                done,
                error,
            } => core.directory_answer(&host, id, facts, done, error),
            Cmd::WorkspacesChanged { kept, reply } => {
                core.workspaces_changed(&kept);
                let _ = reply.send(());
            }
            Cmd::WorkspacesLooked => core.workspaces_told(),
            Cmd::ProjectAsk {
                host,
                workspace,
                name,
                op,
                reply,
            } => core.project_ask(&host, workspace, name, op, reply),
            Cmd::ProjectAnswer {
                host,
                id,
                facts,
                done,
                error,
            } => {
                // NOTE: an answer from another machine than the one asked is not one
                if let Some((asked, reply)) = core.project_waits.remove(&id) {
                    if asked == host {
                        let _ = reply.send(match (facts, done, error) {
                            (Some(facts), _, None) => Ok(ProjectReply::Facts(facts)),
                            (None, Some(done), None) => Ok(ProjectReply::Done(done)),
                            (_, _, error) => {
                                Err(error.unwrap_or_else(|| "no answer came back".into()))
                            }
                        });
                    } else {
                        core.project_waits.insert(id, (asked, reply));
                    }
                }
            }
            Cmd::ProjectGone { workspace, name } => core.forget_project_unit(&workspace, &name),
            Cmd::WantAdopt { unit, hosts } => {
                for host in hosts {
                    core.adopt_wanted.insert((host, unit.clone()));
                }
            }
            Cmd::ProjectPlaces {
                workspace,
                name,
                reply,
            } => {
                let mut hosts: Vec<PlaceHost> = core
                    .hosts
                    .keys()
                    .filter(|h| core.serves(h, &workspace))
                    .map(|h| PlaceHost {
                        host: h.clone(),
                        connected: core.links.contains_key(h),
                        has_dir: core
                            .dirs
                            .get(h)
                            .map(|d| d.get(&workspace).is_some_and(|ps| ps.contains(&name))),
                    })
                    .collect();
                hosts.sort_by(|a, b| a.host.cmp(&b.host));
                let _ = reply.send(ProjectPlaces {
                    unit: core.project_unit(&workspace, &name),
                    hosts,
                });
            }
            Cmd::WorktreeAnswer {
                host,
                id,
                changes,
                done,
                error,
            } => {
                // NOTE: an answer from another machine than the one asked is not one
                if let Some((asked, reply)) = core.worktree_waits.remove(&id) {
                    if asked == host {
                        let _ = reply.send(match (changes, done, error) {
                            (Some(changes), _, None) => Ok(WorktreeReply::Changes(changes)),
                            (None, Some(done), None) => Ok(WorktreeReply::Done(done)),
                            (_, _, error) => {
                                Err(error.unwrap_or_else(|| "no answer came back".into()))
                            }
                        });
                    } else {
                        core.worktree_waits.insert(id, (asked, reply));
                    }
                }
            }
            Cmd::Skills { host, skills } => {
                core.skills.insert(host, skills);
            }
            Cmd::Models { host, models } => {
                core.models.insert(host, models);
            }
            Cmd::HostModels(reply) => {
                let _ = reply.send(core.models.clone());
            }
            Cmd::HarnessFound {
                host,
                walk,
                part,
                last,
                items,
            } => core.harness_found(host, walk, part, last, items),
            Cmd::Palette { host, palette } => {
                if let Some(status) = core.hosts.get_mut(&host)
                    && status.palette != palette
                {
                    status.palette = palette;
                    core.save_host(&host);
                    core.hosts_changed();
                }
            }
            Cmd::Machine { host, report } => core.machine_report(&host, *report),
            Cmd::HubMachine(report) => {
                core.hub.machine = Some(*report);
                let _ = core.updates.send(Update::Hub {
                    hub: core.hub.clone(),
                });
            }
            Cmd::Power {
                host,
                action,
                force,
                names,
                reply,
            } => {
                if let Err(e) = core.power(&host, action, force, names, reply) {
                    info!("no {} of {host}: {e}", action.name());
                }
            }
            Cmd::PowerDone { host, id, error } => core.power_done(&host, &id, error),
            Cmd::Transcribe {
                host,
                attachment,
                reply,
            } => core.transcribe(&host, attachment, reply),
            Cmd::Transcribed {
                host,
                id,
                text,
                error,
            } => {
                // NOTE: an answer from another machine than the one asked is not one
                if let Some((asked, reply)) = core.transcribe_waits.remove(&id) {
                    if asked == host {
                        let _ = reply.send(match (text, error) {
                            (Some(text), None) => Ok(text),
                            (_, error) => Err(error.unwrap_or_else(|| "no words came back".into())),
                        });
                    } else {
                        core.transcribe_waits.insert(id, (asked, reply));
                    }
                }
            }
            Cmd::Wake { host, reply } => core.wake_machine(&host, reply),
            Cmd::WakeSent { host, reply } => {
                info!("magic packets sent for {host}");
                if let Some(status) = core.hosts.get_mut(&host) {
                    status.power = Some(Power::Waking { since: now_ms() });
                }
                core.save_host(&host);
                core.hosts_changed();
                let _ = reply.send(core.host_status(&host));
            }
            Cmd::ForgetHost { host, reply } => {
                let _ = reply.send(core.forget_host(&host));
            }
            Cmd::HostSkills { host, reply } => {
                let _ = reply.send(core.skills.get(&host).cloned().unwrap_or_default());
            }
            Cmd::SyncStatus { host, status } => {
                core.sync.insert(host, status);
            }
            Cmd::SyncHosts(reply) => {
                let _ = reply.send(core.sync_hosts());
            }
            Cmd::Holder {
                host,
                session,
                reply,
            } => {
                let _ = reply.send(core.holder(&host, &session).map(|(h, _)| h.to_owned()));
            }
            Cmd::SyncResolved {
                host,
                id,
                error,
                copy,
            } => {
                let store = core.store.clone();
                tokio::spawn(async move {
                    let done = store
                        .exec(move |conn| {
                            crate::sync::conflicts::resolved(
                                conn,
                                &host,
                                id,
                                error.as_deref(),
                                copy.as_deref(),
                                now_ms(),
                            )
                        })
                        .await;
                    if let Err(e) = done.and_then(|r| r) {
                        warn!("recording a conflict resolution: {e:#}");
                    }
                });
            }
            Cmd::SendTo { host, msg, reply } => {
                let result = if core.links.contains_key(&host) {
                    core.tell(&host, *msg);
                    Ok(())
                } else {
                    Err(format!("{host} is not connected"))
                };
                let _ = reply.send(result);
            }
            Cmd::SyncResync { host, reply } => {
                let _ = reply.send(core.sync_resync(&host));
            }
            Cmd::Locate { host, who, reply } => {
                let _ = reply.send(core.locate(&host, &who).map(|c| Located {
                    workspace: c.workspace,
                    project: c.project,
                    session: c.session,
                }));
            }
            Cmd::HostDirs(reply) => {
                let mut hosts: Vec<(String, Dirs)> = core
                    .links
                    .keys()
                    .map(|h| (h.clone(), core.dirs.get(h).cloned().unwrap_or_default()))
                    .collect();
                hosts.sort();
                let _ = reply.send(hosts);
            }
            Cmd::WorkspaceReport {
                host,
                status,
                units,
                full,
            } => core.workspace_report(&host, status, units, full),
            Cmd::WorkspaceSeen { host, units } => core.workspace_seen(&host, units),
            Cmd::WorkspacePushed { unit, host, bytes } => {
                core.workspace_pushed(&unit, &host, bytes)
            }
            Cmd::WorkspaceTransfer {
                host,
                unit,
                kind,
                bytes_in,
                bytes_out,
                ms,
                ok,
            } => core.workspace_transfer(&host, &unit, &kind, bytes_in, bytes_out, ms, ok),
            Cmd::WorkspaceHeld {
                host,
                unit,
                action,
                commit,
                reply,
            } => core.workspace_held(host, unit, action, commit, reply),
            Cmd::WorkspaceHeldDone { host, unit, error } => {
                if let Some(ws) = &mut core.workspace
                    && let Some(reply) = ws.held_waits.remove(&(host, unit))
                {
                    let _ = reply.send(error.map_or(Ok(()), Err));
                }
            }
            Cmd::CollectorRtt { host, conn, ms } => {
                if core.links.get(&host).is_some_and(|l| l.conn == conn)
                    && let Some(status) = core.hosts.get_mut(&host)
                {
                    status.rtt_ms = Some(ms);
                }
            }
            Cmd::WorkspaceMoved {
                unit,
                host,
                version,
            } => {
                let others: Vec<String> =
                    core.links.keys().filter(|h| **h != host).cloned().collect();
                for other in others {
                    core.tell(
                        &other,
                        ToCollector::WorkspaceChanged {
                            unit: unit.clone(),
                            host: host.clone(),
                            version,
                        },
                    );
                }
            }
            Cmd::WorkspaceSetupChanged => core.workspace_setup_changed(),
            Cmd::WorkspaceResolved { host, id, error } => {
                let store = core.store.clone();
                tokio::spawn(async move {
                    let done = store
                        .exec(move |conn| {
                            conflicts::resolved(conn, &host, id, error.as_deref(), now_ms())
                        })
                        .await;
                    if let Err(e) = done.and_then(|r| r) {
                        warn!("recording a workspace conflict resolution: {e:#}");
                    }
                });
            }
            Cmd::WorkspaceState(reply) => {
                let _ = reply.send(core.workspace_state());
            }
            Cmd::WorkspaceStarting { host, config } => {
                if core
                    .workspace
                    .as_ref()
                    .is_some_and(|ws| ws.setup.version == 0)
                {
                    info!("workspace: taking {host}'s starting configuration");
                    let (store, cmds) = (core.store.clone(), core.cmds.clone());
                    tokio::spawn(async move {
                        let saved = store
                            .exec(move |conn| -> Result<bool> {
                                let (_, version) = setup::load_config(conn)?;
                                if version != 0 {
                                    return Ok(false);
                                }
                                setup::save_config(conn, &config, now_ms())?;
                                Ok(true)
                            })
                            .await;
                        match saved {
                            Ok(Ok(true)) => {
                                let _ = cmds.send(Cmd::WorkspaceSetupChanged).await;
                            }
                            Ok(Ok(false)) => {}
                            Ok(Err(e)) => warn!("keeping the starting configuration: {e:#}"),
                            Err(_) => {}
                        }
                    });
                }
            }
        }
    }
}

/// The project a session's hooks ask for at its start.
pub(super) struct AskedProject {
    pub session: String,
    pub project: String,
    /// The conversation is a new one, not an older one that goes on.
    pub fresh: bool,
}

/// The session and the project its hooks ask for at its start (`claude
/// --project`); a compaction or `/clear` also fires SessionStart, and must
/// not undo a change made since.
fn start_project(env: &Envelope) -> Option<AskedProject> {
    let p = &env.payload;
    let start = p["hook_event_name"] == "SessionStart"
        && matches!(p["source"].as_str(), Some("startup" | "resume"));
    let session = p["session_id"].as_str().filter(|_| start)?;
    Some(AskedProject {
        session: session.to_owned(),
        project: env.project.clone()?,
        fresh: p["source"] == "startup",
    })
}
