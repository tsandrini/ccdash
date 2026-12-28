//! `ccdash hub`: the one process that owns the data. Collectors on each
//! workstation report over `/collect`; the web UI, the API and the
//! notifications are served from here.

pub mod attachments;
pub mod backup;
pub mod chats;
pub mod collect;
pub mod core;
pub mod http;
pub mod import;
mod make;
pub mod manage;
pub mod projects;
pub mod removals;
pub mod reports;
pub mod routes;
mod web;
pub mod workspaces;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result};
use ccdash_data::hub::workspaces as rows;
use tokio::{
    net::TcpListener,
    sync::{mpsc, watch},
};
use tracing::{info, warn};

use crate::{
    config::{self, HubConfig},
    hub::core::{Cmd, Hub, Notes},
    machine::Sampler,
    notify::{self, Composer, Delays},
    push,
    store::Store,
    util::now_ms,
    workspace::Workspaces,
};

const TICK: Duration = Duration::from_secs(15);
const MACHINE_EVERY: Duration = Duration::from_secs(30);
/// The lifecycle pass: once after start-up, then daily.
const REFLECT_FIRST: Duration = Duration::from_secs(120);
const REFLECT_EVERY: Duration = Duration::from_secs(24 * 3600);

pub fn run(cfg: HubConfig) -> Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(serve(Arc::new(cfg), None))
}

/// What `ccdash demo` runs next to its hub: stand-in machines in the place
/// of this machine's numbers.
pub type Demo = Box<dyn FnOnce(Hub) + Send>;

/// The workspaces the store has. `named`, those of the configuration file,
/// become rows once, on a hub from before they were kept in the store.
async fn stored_workspaces(store: &Store, named: &[String]) -> Result<Workspaces> {
    let dirs = named.to_vec();
    let (made, kept, unclaimed) = store
        .exec(move |conn| -> Result<_> {
            let machines: Vec<_> = crate::store::hosts(conn)?
                .into_iter()
                .map(|host| (host.name, host.place))
                .collect();
            let made = rows::migrate(conn, &dirs, &machines, now_ms())?;
            Ok((made, rows::kept(conn)?, rows::unclaimed(conn)?))
        })
        .await??;
    if let Some(made) = made.filter(|made| !made.is_empty()) {
        info!(
            "the configuration file's workspaces are the hub's own now, managed in the panel: {}",
            made.join(", ")
        );
    }
    if !unclaimed.is_empty() {
        warn!(
            "there are notes of workspaces the hub does not have: {}. New workspace in the panel \
            with that name brings them back; so does the list this hub's configuration had \
            (`[workspaces] dirs`), put back for one start",
            unclaimed.join(", ")
        );
    }
    if !named.is_empty() {
        warn!(
            "`[workspaces] dirs` is no longer read (NixOS: `services.ccdash-hub.workspaces`, \
            `settings.workspaces.dirs`): workspaces are managed in the panel; remove it"
        );
    }
    let all = Workspaces::default();
    all.set(&kept);
    if all.names().is_empty() {
        info!("no workspaces yet: the panel makes one (Workspaces › New workspace)");
    }
    Ok(all)
}

/// Runs the hub until a signal.
pub async fn serve(cfg: Arc<HubConfig>, demo: Option<Demo>) -> Result<()> {
    let host = cfg.host();
    for key in &cfg.unknown {
        warn!("{}", config::unknown_warning::<HubConfig>(key));
    }
    let store = Store::open(&cfg.store_path(), cfg.store.keep())?;
    let workspaces = stored_workspaces(&store, &cfg.workspaces.dirs).await?;
    // What moved out of the file into the shared settings is taken over once.
    let (notify_file, knowledge_file) = (cfg.notify.clone(), cfg.knowledge.clone());
    let attachments_file = cfg.attachments.clone();
    let taken = store
        .exec(move |conn| {
            crate::settings::seed_from_file(
                conn,
                &notify_file,
                &knowledge_file,
                &attachments_file,
                now_ms(),
            )
        })
        .await??;
    for key in taken {
        info!(
            "{key}: its value in the configuration file is a shared setting now, changed in \
            the panel; the file's key is no longer read"
        );
    }
    let token = Arc::new(http::load_token(&cfg)?);
    let public_url = cfg.public_url();
    let push_keys = cfg
        .push
        .enabled
        .then(|| push::Keys::load_or_create(&cfg.push_key_file()))
        .transpose()
        .context("web push")?;
    // NOTE: what notifies and after how long are shared settings: the core sets both
    // from them at its start and whenever one changes
    let delays = Delays::new(
        cfg.notify.delay_secs,
        cfg.notify.delay_secs,
        cfg.notify.focused_delay_secs,
    );
    let (notes, due) = match &push_keys {
        Some(_) => {
            let web_url = cfg
                .notify
                .web_url
                .clone()
                .unwrap_or_else(|| public_url.clone());
            let (tx, rx) = watch::channel(Vec::new());
            info!("web push on, linking to {web_url}");
            let notes = Notes {
                composer: Composer::new(web_url, now_ms()),
                delays: delays.clone(),
                tx,
            };
            (Some(notes), Some(rx))
        }
        None => (None, None),
    };
    // NOTE: worktrees travel without the workspace too, through the same repositories
    let repos = if cfg.workspace.enable || cfg.worktrees.sync {
        let root = cfg.sync_dir().join("workspace");
        let travels = crate::workspace::hub::Travels {
            units: cfg.workspace.enable,
            worktrees: cfg.worktrees.sync,
        };
        let repos = Arc::new(
            crate::workspace::hub::Repos::open(&root, travels).context("workspace repositories")?,
        );
        info!("keeping the workspace repositories in {}", root.display());
        Some(repos)
    } else {
        None
    };
    let hub = Hub::spawn(
        host.clone(),
        public_url.clone(),
        workspaces.clone(),
        store.clone(),
        notes,
        cfg.store.tool_output_bytes,
        repos.clone(),
        cfg.wake.via.clone(),
        cfg.attachments.enable,
    );
    if !cfg.unknown.is_empty() {
        hub.send(Cmd::HubUnknownKeys(cfg.unknown.clone())).await?;
    }
    // NOTE: after the hub: a notice goes by what each device's token sees, which takes the
    // hub's private projects and its workspaces
    let push = push_keys.map(|keys| {
        push::Push::new(
            keys,
            store.clone(),
            &cfg.push,
            &public_url,
            hub.private_changes(),
            workspaces.clone(),
        )
    });
    if let (Some(push), Some(due)) = (&push, due) {
        tokio::spawn(notify::run(delays, due, push.clone()));
    }
    let git = repos.map(|repos| crate::workspace::hub::GitState {
        repos,
        cmds: hub.sender(),
    });
    let web_dir = cfg.web_dir();
    if web_dir.join("index.html").is_file() {
        info!("serving the panel from {}", web_dir.display());
    } else {
        warn!(
            "{} has no index.html: the panel will not load (build web/ or set http.web_dir)",
            web_dir.display()
        );
    }
    let sync = crate::sync::hub::Mirror::open(store.clone(), &cfg.sync_dir(), hub.clone())?;
    info!(
        "keeping Claude Code's state in {}",
        cfg.sync_dir().display()
    );
    let reports = Arc::new(
        reports::Reports::open(&cfg.reports_dir(), cfg.reports.max_mb).context("reports")?,
    );
    let attachments = if cfg.attachments.enable {
        let files = Arc::new(
            attachments::Attachments::open(&cfg.attachments_dir(), cfg.attachments.clone())
                .context("attachments")?,
        );
        attachments::spawn_sweep(store.clone(), files.clone());
        info!("keeping attachments in {}", cfg.attachments_dir().display());
        Some(files)
    } else {
        None
    };
    let catalog = crate::catalog::Catalog::open(&cfg.catalog_path(), &cfg.store_path())
        .context("session catalog")?;
    crate::catalog::spawn(
        catalog.clone(),
        cfg.sync_dir(),
        sync.changed.subscribe(),
        crate::replay::Replay::new(
            store.clone(),
            workspaces.clone(),
            cfg.store.tool_output_bytes,
        ),
    );
    info!(
        "keeping the session catalog in {}",
        cfg.catalog_path().display()
    );
    info!("keeping reports in {}", cfg.reports_dir().display());
    tokio::spawn(purge_chats(
        hub.clone(),
        store.clone(),
        sync.clone(),
        catalog.clone(),
        attachments.clone(),
    ));
    let keeper = workspaces::Keeper::new(
        hub.clone(),
        store.clone(),
        workspaces.clone(),
        git.as_ref().is_some_and(|git| git.repos.travels.units),
    );
    tokio::spawn(keeper.watch(hub.subscribe()));
    let terminals = crate::terminal::hub::Terminals::new().context("terminal tickets")?;
    let tokens = collect::Tokens::new(cfg.collect.tokens.clone());
    if cfg.collect.tokens.is_empty() {
        info!("no collector tokens configured: nothing will report");
    }
    for addr in &cfg.http.listen {
        let listener = TcpListener::bind(addr)
            .await
            .with_context(|| format!("binding http {addr}"))?;
        info!("http listening on {addr}");
        tokio::spawn(http::serve(
            listener,
            hub.clone(),
            store.clone(),
            token.clone(),
            workspaces.clone(),
            tokens.clone(),
            public_url.clone(),
            push.clone(),
            web_dir.clone(),
            sync.clone(),
            git.clone(),
            reports.clone(),
            attachments.clone(),
            catalog.clone(),
            terminals.clone(),
        ));
    }
    tokio::spawn(ticker(hub.sender()));
    if let Some(demo) = demo {
        demo(hub.clone());
    } else {
        let mut disks = vec![PathBuf::from("/")];
        disks.extend(cfg.store_path().parent().map(Path::to_path_buf));
        tokio::spawn(machine(Sampler::new(disks), hub.sender()));
    }
    if cfg.knowledge.reflect {
        tokio::spawn(reflector(hub.sender()));
    }
    info!("ccdash hub up on {host}, web UI at {public_url}");

    crate::util::shutdown().await?;
    info!("shutting down");
    Ok(())
}

async fn ticker(tx: mpsc::Sender<Cmd>) {
    let mut ticker = tokio::time::interval(TICK);
    loop {
        ticker.tick().await;
        if tx.send(Cmd::Tick(now_ms())).await.is_err() {
            return;
        }
    }
}

/// Reads the hub's own machine every `MACHINE_EVERY`.
async fn machine(mut sampler: Sampler, tx: mpsc::Sender<Cmd>) {
    let mut ticker = tokio::time::interval(MACHINE_EVERY);
    loop {
        ticker.tick().await;
        let Ok((back, report)) = tokio::task::spawn_blocking(move || {
            let report = sampler.read();
            (sampler, report)
        })
        .await
        else {
            return;
        };
        sampler = back;
        if tx.send(Cmd::HubMachine(Box::new(report))).await.is_err() {
            return;
        }
    }
}

async fn reflector(tx: mpsc::Sender<Cmd>) {
    tokio::time::sleep(REFLECT_FIRST).await;
    loop {
        if tx.send(Cmd::Reflect).await.is_err() {
            return;
        }
        tokio::time::sleep(REFLECT_EVERY).await;
    }
}

/// Deletes what reached the hub of every private chat that ends: synced
/// files and prompt history lines (none, unless one slipped through before
/// its machine knew), the catalog's rows, and its attachments.
async fn purge_chats(
    hub: Hub,
    store: Store,
    sync: crate::sync::hub::Mirror,
    catalog: crate::catalog::Catalog,
    attachments: Option<Arc<attachments::Attachments>>,
) {
    let mut ended = hub.chats_ended();
    loop {
        let id = match ended.recv().await {
            Ok(id) => id,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                warn!("purging private chats: {n} ends missed");
                continue;
            }
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
        };
        if let Err(e) = sync.forget_session(&id).await {
            warn!("purging private chat {id} from the sync: {e:#}");
        }
        let (c, gone) = (catalog.clone(), id.clone());
        match tokio::task::spawn_blocking(move || c.forget(&gone)).await {
            Ok(Err(e)) => warn!("purging private chat {id} from the catalog: {e:#}"),
            Err(e) => warn!("purging private chat {id} from the catalog: {e}"),
            Ok(Ok(_)) => {}
        }
        if let Some(files) = &attachments
            && let Err(e) = files.forget_session(&store, &id).await
        {
            warn!("purging private chat {id}'s attachments: {e:#}");
        }
    }
}
