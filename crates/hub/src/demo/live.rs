//! The demo's machines while its hub runs: two stand-in collectors with the
//! sessions open now, the numbers of their machines and the hub's, all
//! made up. They speak to the hub through its own commands, as a link would.

use std::collections::BTreeMap;

use tokio::sync::mpsc;

use super::{
    script::{DIRECTORIES, HOME, LIVE, MODELS, Now, PROJECTS, REMOVED, REQUESTS, ROOT, TREE},
    timeline::{self, Built, Limits, POLL_MS},
};
use crate::{
    actions::EFFORTS,
    completion::{Listed, Pick},
    hub::core::{Cmd, Dirs, Hub, Input},
    machine::{Battery, Cpu, Disk, MachineReport, Memory, Nic},
    model::{HostFeatures, HostModel, ScopedLimit},
    projects::{ProjectFacts, ProjectOp},
    protocol::{Call, ToCollector, Who},
    util::now_ms,
    wire::Source,
    workspace::Place,
};

const HOSTS: &[&str] = &["desk", "laptop"];
const GIB: u64 = 1 << 30;
const MACHINES_EVERY_MS: u64 = 30_000;

/// What a stand-in machine has in its directory `dir` for the typed `name`:
/// each project of `dirs` holds the files of [`TREE`], and there is nothing
/// beside them; none for a directory that leads to no file.
fn listed(dirs: &Dirs, dir: &str, name: &str) -> Option<Listed> {
    let at = format!("{}/", dir.trim_end_matches('/'));
    let mut names = BTreeMap::new();
    for (workspace, projects) in dirs {
        for (project, file) in projects
            .iter()
            .flat_map(|p| TREE.iter().map(move |f| (p, f)))
        {
            let path = format!("{ROOT}/{workspace}/{project}/{file}");
            if let Some(rest) = path.strip_prefix(&at) {
                let (name, below) = rest.split_once('/').unwrap_or((rest, ""));
                names.insert(name.to_owned(), !below.is_empty());
            }
        }
    }
    if names.is_empty() {
        return None;
    }
    let mut pick = Pick::new(name);
    for (name, dir) in names {
        if pick.wants(&name) {
            pick.add(name, dir);
        }
    }
    let (entries, more) = pick.done();
    Some(Listed {
        real: dir.to_owned(),
        entries,
        more,
    })
}

/// What a stand-in machine answers about its projects' directories: it
/// has those of `dirs`, makes the one it is asked to make (and reports it),
/// and deletes or moves none; and what is in them, for a path being typed.
/// The rest of what a machine is asked (launches, answers) goes nowhere.
async fn stand_in(
    tx: mpsc::Sender<Cmd>,
    host: &'static str,
    mut dirs: Dirs,
    mut rx: mpsc::Receiver<ToCollector>,
) {
    while let Some(msg) = rx.recv().await {
        let (id, workspace, name, op) = match msg {
            ToCollector::ProjectAsk {
                id,
                workspace,
                name,
                op,
            } => (id, workspace, name, op),
            ToCollector::PathAsk { id, dir, name } => {
                let answer = Cmd::PathAnswer {
                    host: host.to_owned(),
                    id,
                    listed: listed(&dirs, &dir, &name),
                    error: None,
                };
                if tx.send(answer).await.is_err() {
                    return;
                }
                continue;
            }
            _ => continue,
        };
        let has = dirs.get(&workspace).is_some_and(|d| d.contains(&name));
        let dir = format!("{ROOT}/{workspace}/{name}");
        let (facts, done, error) = match op {
            ProjectOp::Inspect => {
                let facts = ProjectFacts {
                    exists: has,
                    git: has,
                    ..ProjectFacts::default()
                };
                (Some(facts), None, None)
            }
            ProjectOp::Create if has => (None, None, Some(format!("{dir} exists already"))),
            ProjectOp::Create => {
                dirs.entry(workspace).or_default().push(name);
                let report = Cmd::Dirs {
                    host: host.to_owned(),
                    dirs: dirs.clone(),
                };
                if tx.send(report).await.is_err() {
                    return;
                }
                let made = format!("{dir} made, with an empty git repository");
                (None, Some(made), None)
            }
            ProjectOp::Delete { .. } | ProjectOp::Rename { .. } => {
                let stays = "a stand-in machine of the demo: its directories stay as they are";
                (None, None, Some(stays.to_owned()))
            }
        };
        let answer = Cmd::ProjectAnswer {
            host: host.to_owned(),
            id,
            facts,
            done,
            error,
        };
        if tx.send(answer).await.is_err() {
            return;
        }
    }
}

/// Starts the stand-ins on `hub`; `limits` goes on from the seeded week.
pub fn spawn(hub: Hub, limits: Limits) {
    tokio::spawn(async move {
        if let Err(e) = run(hub, limits).await {
            tracing::warn!("demo machines: {e:#}");
        }
    });
}

async fn run(hub: Hub, mut limits: Limits) -> anyhow::Result<()> {
    let tx = hub.sender();
    let now = now_ms();
    for (conn, host) in HOSTS.iter().enumerate() {
        let (link, rx) = mpsc::channel(256);
        // NOTE: the projects, the removed one's directory, and what is no project yet
        let mut dirs: Dirs = BTreeMap::new();
        let removed: &[(&str, &[&str])] = &[(REMOVED.0, &[REMOVED.1])];
        for (ws, names) in PROJECTS.iter().chain(DIRECTORIES).chain(removed) {
            dirs.entry((*ws).to_owned())
                .or_default()
                .extend(names.iter().map(|p| (*p).to_owned()));
        }
        tokio::spawn(stand_in(tx.clone(), host, dirs.clone(), rx));
        tx.send(Cmd::CollectorOpen {
            protocol: crate::protocol::VERSION,
            unknown_keys: Vec::new(),
            host: (*host).to_owned(),
            conn: 1_000 + conn as u64,
            terminals: vec!["com.mitchellh.ghostty".into()],
            features: HostFeatures {
                edit: true,
                attach: true,
                launch: true,
                channel: true,
                sync: false,
                workspace: false,
                attachments: true,
                transcribe: false,
                worktrees: false,
                terminal: false,
            },
            place: Place {
                home: Some(HOME.into()),
                root: None,
            },
            addr: None,
            tx: link,
        })
        .await?;
        tx.send(Cmd::Dirs {
            host: (*host).to_owned(),
            dirs,
        })
        .await?;
    }
    for (host, models) in MODELS {
        let models = models
            .iter()
            .map(|&(value, resolved, label, description, effort)| HostModel {
                value: value.to_owned(),
                resolved: Some(resolved.to_owned()),
                label: label.to_owned(),
                description: description.to_owned(),
                efforts: EFFORTS
                    .iter()
                    .filter(|_| effort)
                    .map(|level| (*level).to_owned())
                    .collect(),
            })
            .collect();
        tx.send(Cmd::Models {
            host: (*host).to_owned(),
            models,
        })
        .await?;
    }

    let mut open: Vec<(&'static super::script::Session, Built)> = Vec::new();
    for (n, live) in LIVE.iter().enumerate() {
        let s = &live.session;
        let mut built = timeline::build(s, 0, Some(&live.now));
        let lag = match live.now {
            Now::Working => 25_000,
            Now::Asking => 70_000,
            Now::Done => 4 * 60_000,
        };
        let by = now - lag - built.end;
        timeline::shift(&mut built, by);
        if matches!(live.now, Now::Working) {
            let shell = built.busy.iter().any(|&(_, z, sh)| sh && z >= built.end);
            built.busy.push((built.end, i64::MAX, shell));
        }
        // NOTE: a process for the session, with the ccdash channel open, so the panel replies
        let pid = 41_000 + n as u32;
        let mut shown = std::mem::take(&mut built.shown).into_iter().peekable();
        for mut env in built.envelopes.drain(..) {
            while let Some((ts, data)) = shown.next_if(|(ts, _)| *ts <= env.ts) {
                tx.send(Cmd::ChatEvent {
                    host: s.host.to_owned(),
                    event: timeline::shown(s.id, ts, data),
                })
                .await?;
            }
            if env.source == Source::Statusline {
                limits.fill(&mut env);
            }
            env.pid = Some(pid);
            tx.send(Cmd::Input(s.host.to_owned(), Input::Envelope(env)))
                .await?;
        }
        tx.send(Cmd::ChannelOpen {
            host: s.host.to_owned(),
            pid,
        })
        .await?;
        if let Some(mut ask) = built.ask.take() {
            ask.pid = Some(pid);
            tx.send(Cmd::Ask {
                host: s.host.to_owned(),
                id: format!("demo-ask-{n}"),
                envelope: Box::new(ask),
            })
            .await?;
        }
        open.push((s, built));
    }
    // NOTE: sessions wait for the owner's word: on a directory that is no project, on a new one
    for (n, &(session, project, why)) in REQUESTS.iter().enumerate() {
        let Some(live) = LIVE.iter().find(|live| live.session.id == session) else {
            continue;
        };
        tx.send(Cmd::Call {
            host: live.session.host.to_owned(),
            id: 9_000 + n as u64,
            call: Call::ProjectRequest {
                who: Who {
                    session: Some(session.to_owned()),
                    pid: None,
                    cwd: None,
                },
                project: project.to_owned(),
                why: Some(why.to_owned()),
            },
        })
        .await?;
    }
    let (_, (week_pct, week_resets)) = limits.spend(now, 0.0);
    for host in HOSTS {
        tx.send(Cmd::Input(
            (*host).to_owned(),
            Input::Usage(
                vec![ScopedLimit {
                    label: "Fable".into(),
                    used_pct: super::usage::fable(week_pct),
                    resets_at: week_resets,
                    severity: "normal".into(),
                    read_at: now,
                }],
                now,
            ),
        ))
        .await?;
    }

    let mut polls = tokio::time::interval(std::time::Duration::from_millis(POLL_MS as u64));
    let mut machines = tokio::time::interval(std::time::Duration::from_millis(MACHINES_EVERY_MS));
    loop {
        tokio::select! {
            _ = polls.tick() => {
                let now = now_ms();
                for host in HOSTS {
                    let here = open
                        .iter()
                        .filter(|(s, _)| s.host == *host)
                        .map(|(s, b)| timeline::poll(s, b, now))
                        .collect();
                    tx.send(Cmd::Input((*host).to_owned(), Input::Procs(here, now))).await?;
                }
            }
            _ = machines.tick() => {
                let now = now_ms();
                for host in HOSTS {
                    tx.send(Cmd::Machine {
                        host: (*host).to_owned(),
                        report: Box::new(machine(host, now)),
                    })
                    .await?;
                }
                tx.send(Cmd::HubMachine(Box::new(machine("homelab", now)))).await?;
            }
        }
    }
}

/// A made-up machine's numbers at `now`, moving a little between reads.
fn machine(host: &str, now: i64) -> MachineReport {
    let wobble = ((now / 30_000) % 7) as f64;
    let (cores, mem_total, mem_used, disk_total, disk_used, up_days, battery, nic) = match host {
        "desk" => (
            16,
            64 * GIB,
            21 * GIB,
            2_000 * GIB,
            1_140 * GIB,
            4,
            None,
            ("enp5s0", "02:00:5e:10:00:01", "192.168.1.20/24", true),
        ),
        "laptop" => (
            8,
            32 * GIB,
            12 * GIB,
            1_000 * GIB,
            610 * GIB,
            1,
            Some(Battery {
                pct: 64.0,
                status: "Discharging".into(),
                ac: Some(false),
            }),
            ("wlp1s0", "02:00:5e:10:00:02", "192.168.1.31/24", false),
        ),
        _ => (
            4,
            16 * GIB,
            5 * GIB,
            500 * GIB,
            212 * GIB,
            23,
            None,
            ("eno1", "02:00:5e:10:00:03", "192.168.1.2/24", true),
        ),
    };
    MachineReport {
        at: now,
        boot_at: now - up_days * 86_400_000 - 3 * 3_600_000,
        slept_ms: if host == "laptop" { 9 * 3_600_000 } else { 0 },
        resumed_at: None,
        os: Some("NixOS 26.05".into()),
        kernel: "6.18.9".into(),
        reboot_pending: Some(false),
        cpu: Cpu {
            cores,
            usage_pct: Some(14.0 + 3.0 * wobble),
            load: [1.2 + 0.1 * wobble, 1.1, 0.9],
            temp_c: Some(48.0 + wobble),
        },
        memory: Memory {
            total: mem_total,
            used: mem_used + (wobble as u64) * (GIB / 8),
            swap_total: 8 * GIB,
            swap_used: 0,
        },
        disks: vec![Disk {
            path: "/".into(),
            total: disk_total,
            used: disk_used,
            avail: disk_total - disk_used,
        }],
        battery,
        nics: vec![Nic {
            name: nic.0.into(),
            mac: nic.1.into(),
            ipv4: vec![nic.2.into()],
            wake: nic.3,
        }],
        can_suspend: host != "homelab",
        can_lock: host != "homelab",
        locked: (host != "homelab").then_some(false),
    }
}
