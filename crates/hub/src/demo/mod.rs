//! `ccdash demo`: a hub on a fictional workspace, for screenshots and for
//! trying the panel without a setup. A fresh database each run holds a week
//! of history written through the hub's own reducer; two stand-in machines
//! keep sessions open while it runs. Nothing in it is real.

mod found;
mod live;
mod script;
mod seed;
mod timeline;
mod transcripts;
mod usage;

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, bail};
use tracing::info;

use crate::{
    config::HubConfig, hub::reports::Reports, store::Store, util::now_ms, workspace::Workspaces,
};

/// The bootstrap token: the demo is fictional and listens on loopback.
const TOKEN: &str = "demo";
/// Names another one, for a demo whose collector does something real: a
/// well-known token on a loopback port is no lock.
const TOKEN_VAR: &str = "CCDASH_DEMO_TOKEN";
/// Marks a directory the demo made, the only kind it ever empties.
const MARKER: &str = ".ccdash-demo";

/// Runs the demo hub in `dir` (made, or emptied when it is the demo's own)
/// on `listen` until a signal. With `collector`, a real collector of that
/// host name may link beside the stand-ins, with the demo's token
/// (`demo`, or what `CCDASH_DEMO_TOKEN` says). With
/// `push`, Web Push is on (its key pair in `dir`): a browser that turns
/// push on is notified of the demo's sessions.
pub fn run(
    dir: Option<PathBuf>,
    listen: SocketAddr,
    collector: Option<&str>,
    push: bool,
) -> Result<()> {
    let dir = dir.unwrap_or_else(|| std::env::temp_dir().join("ccdash-demo"));
    let token = std::env::var(TOKEN_VAR).unwrap_or_else(|_| TOKEN.to_owned());
    fresh(&dir, &token)?;
    let cfg = Arc::new(config(&dir, listen, collector, push)?);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let now = now_ms();
            let dirs: Vec<String> = script::WORKSPACES
                .iter()
                .map(|ws| format!("{}/{ws}", script::ROOT))
                .collect();
            let workspaces = Workspaces::new(&dirs, "");
            let mut limits = timeline::Limits::new(now);
            {
                let store = Store::open(&cfg.store_path(), cfg.store.keep())?;
                let reports = Reports::open(&cfg.reports_dir(), cfg.reports.max_mb)?;
                seed::seed(
                    &store,
                    &reports,
                    &workspaces,
                    &cfg.attachments_dir(),
                    now,
                    &mut limits,
                )
                .await?;
            }
            transcripts::write(&cfg.store_path(), &cfg.sync_dir(), now)?;
            info!("demo history written to {}", cfg.store_path().display());
            println!("ccdash demo: http://{listen}/#token={token}");
            crate::hub::serve(
                cfg.clone(),
                Some(Box::new(move |hub| live::spawn(hub, limits))),
            )
            .await
        })
}

/// Makes `dir`, or empties it when an earlier demo made it.
fn fresh(dir: &Path, token: &str) -> Result<()> {
    if dir.exists() {
        if !dir.join(MARKER).is_file() {
            bail!(
                "{} exists and is not a ccdash demo's: pick another --dir",
                dir.display()
            );
        }
        std::fs::remove_dir_all(dir).with_context(|| format!("emptying {}", dir.display()))?;
    }
    std::fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
    std::fs::write(dir.join(MARKER), "")?;
    std::fs::write(dir.join("token"), token)?;
    Ok(())
}

/// The demo hub's configuration, also left in `dir/hub.toml` to read.
fn config(
    dir: &Path,
    listen: SocketAddr,
    collector: Option<&str>,
    push: bool,
) -> Result<HubConfig> {
    // NOTE: a JSON string is a valid TOML basic string
    let q = |s: String| serde_json::to_string(&s).unwrap_or_default();
    let path = |name: &str| q(dir.join(name).display().to_string());
    let toml = format!(
        "host = \"homelab\"\n\
        [http]\nlisten = [{listen}]\ntoken_file = {token}\npublic_url = {url}\n\
        [store]\npath = {db}\n\
        [push]\nenabled = {push}\nkey_file = {vapid}\n\
        [knowledge]\nreflect = false\n\
        [sync]\ndir = {sync}\n\
        [reports]\ndir = {reports}\n\
        {collect}",
        listen = q(listen.to_string()),
        token = path("token"),
        url = q(format!("http://{listen}")),
        db = path("ccdash.db"),
        vapid = path("vapid.p8"),
        sync = path("claude"),
        reports = path("reports"),
        collect = collector.map_or_else(String::new, |host| format!(
            "[collect.tokens]\n{} = {}\n",
            q(host.to_owned()),
            path("token")
        )),
    );
    std::fs::write(dir.join("hub.toml"), &toml)?;
    toml::from_str(&toml).context("the demo's hub configuration")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_collector_links_with_the_demos_token() {
        let dir = std::env::temp_dir().join(format!("ccdash-demo-config-{}", std::process::id()));
        fresh(&dir, TOKEN).unwrap();
        let listen: SocketAddr = "127.0.0.1:7840".parse().unwrap();
        let alone = config(&dir, listen, None, false).unwrap();
        assert!(alone.collect.tokens.is_empty() && !alone.push.enabled);
        let with = config(&dir, listen, Some("rig-1"), true).unwrap();
        assert_eq!(with.collect.tokens.get("rig-1"), Some(&dir.join("token")));
        // NOTE: the key pair stays in the demo's directory, never the machine's state
        assert!(with.push.enabled && with.push_key_file() == dir.join("vapid.p8"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
