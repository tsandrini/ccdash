use super::*;

#[test]
fn partial_configs_keep_defaults() {
    let hub: HubConfig = toml::from_str("[http]\nlisten = [\"[::]:9000\"]\n").unwrap();
    assert_eq!(hub.http.listen, vec!["[::]:9000".parse().unwrap()]);
    assert_eq!((hub.store.retention_days, hub.store.text_days), (0, 0));
    let collector: CollectorConfig =
        toml::from_str("[hub]\nurl = \"wss://h/collect\"\n[agents]\ninterval_secs = 9\n").unwrap();
    assert_eq!(collector.hub.url, "wss://h/collect");
    assert_eq!(collector.agents.interval_secs, 9);
    assert_eq!(collector.niri.enable, cfg!(unix));
    assert_eq!(collector.launch.command, ["claude"]);
    // NOTE: no terminal or editor is assumed: Open and Edit stay off until set
    assert!(collector.attach.command.is_empty());
    assert!(collector.edit.command.is_empty());
    assert!(!collector.workspace.enable);
    let off: CollectorConfig = toml::from_str("[launch]\ncommand = []\n").unwrap();
    assert!(off.launch.command.is_empty());
    assert_eq!(off.launch.stop, ["claude", "stop", "{id}"]);
    assert!(!off.sync.enable);
    assert!(off.sync.include.iter().any(|p| p == "history.jsonl"));
    let sync: CollectorConfig = toml::from_str("[sync]\nenable = true\nroot = \"/c\"\n").unwrap();
    assert_eq!(sync.sync_root(), PathBuf::from("/c"));
    assert_eq!(sync.sync.exclude, ["projects/-tmp-*"]);
    let hub: HubConfig = toml::from_str("[store]\npath = \"/s/h.db\"\n").unwrap();
    assert_eq!(hub.sync_dir(), PathBuf::from("/s/claude"));
    let ws: CollectorConfig = toml::from_str(
        "[workspace]\nenable = true\nroot = \"~/PB\"\ninclude = [\"a/*\"]\nsync_ignored = [\".env\", \".devenv/state/pg\"]\n",
    )
    .unwrap();
    assert!(ws.workspace.enable);
    assert!(ws.workspace_root().unwrap().ends_with("PB"));
    let starting = ws.workspace.starting();
    assert_eq!(starting.include, ["a/*"]);
    assert!(starting.always_exclude.contains(&"node_modules".to_owned()));
    assert!(
        starting
            .sync_ignored
            .iter()
            .any(|i| i.pattern == ".devenv/state/pg" && i.quiescent)
    );
    assert!(
        toml::from_str::<HubConfig>("[workspace]\nenable = true\n")
            .unwrap()
            .workspace
            .enable
    );
    assert!(!off.power.suspend);
    #[cfg(unix)]
    assert_eq!(off.power.suspend_command, ["systemctl", "suspend"]);
    #[cfg(windows)]
    assert_eq!(off.power.suspend_command[3], WINDOWS_SUSPEND);
    let power: CollectorConfig = toml::from_str("[power]\nsuspend = true\n").unwrap();
    assert!(power.power.suspend);
    assert!(!power.power.lock);
    #[cfg(unix)]
    assert_eq!(
        power.power.lock_command,
        ["loginctl", "lock-session", "{session}"]
    );
    #[cfg(windows)]
    assert_eq!(
        power.power.lock_command,
        ["rundll32.exe", "user32.dll,LockWorkStation"]
    );
    let wake: HubConfig =
        toml::from_str("[wake.via]\nkrupikbundle = \"192.168.31.136\"\n").unwrap();
    assert_eq!(wake.wake.via["krupikbundle"], "192.168.31.136");
}

#[test]
fn unknown_keys_are_kept_by_name_and_do_not_stop_the_daemon() {
    // a misspelt key, a key in the wrong table, a table of the other daemon
    let hub: HubConfig = parse(
        "host = \"h\"\n[http]\nlisen = []\nretention_days = 3\n[store]\nretention_days = 5\n\
            [agents]\ninterval_secs = 1\n[collect.tokens]\nnavi = \"/t\"\n[wake.via]\nkrup = \"1.2.3.4\"\n",
    )
    .unwrap();
    assert_eq!(hub.unknown, ["agents", "http.lisen", "http.retention_days"]);
    // NOTE: what it does know is read as ever, and a map's keys are data
    assert_eq!(hub.host.as_deref(), Some("h"));
    assert_eq!(hub.store.retention_days, 5);
    assert_eq!(hub.collect.tokens.len(), 1);
    assert_eq!(hub.wake.via["krup"], "1.2.3.4");
    let collector: CollectorConfig =
        parse("[store]\npath = \"x\"\n[hub]\nurl = \"ws://h/collect\"\ntoken = 1\n").unwrap();
    assert_eq!(collector.unknown, ["hub.token", "store"]);
    assert_eq!(collector.hub.url, "ws://h/collect");
    let clean: CollectorConfig = parse("[hub]\nurl = \"ws://h/collect\"\n").unwrap();
    assert!(clean.unknown.is_empty());
    assert!(unknown_warning::<HubConfig>("http.lisen").contains("`http.lisen` in the hub"));
}

#[test]
fn a_value_of_the_wrong_type_is_still_an_error() {
    let wrong = parse::<HubConfig>("[store]\nretention_days = \"soon\"\n").unwrap_err();
    assert!(wrong.to_string().contains("retention_days"), "{wrong}");
    assert!(parse::<CollectorConfig>("[hub]\nurl = 7\n").is_err());
    assert!(parse::<CollectorConfig>("[hub\nurl = 7\n").is_err());
    // NOTE: a table where a value belongs is a type error, not an unknown key
    assert!(parse::<HubConfig>("[http.listen]\nx = 1\n").is_err());
}

#[test]
fn the_check_fails_on_what_the_daemon_only_warns_of() {
    let dir = std::env::temp_dir().join(format!("ccdash-config-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name: &str, text: &str| {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    let good = file("good.toml", "[http]\nlisten = [\"127.0.0.1:1\"]\n");
    assert!(check::<HubConfig>(&good).is_ok());
    let typo = file("typo.toml", "[http]\nlisen = []\n[stor]\npath = \"x\"\n");
    let said = format!("{:#}", check::<HubConfig>(&typo).unwrap_err());
    assert!(
        said.contains("keys the hub does not know: `http.lisen`, `stor`"),
        "{said}"
    );
    // NOTE: the daemon itself starts on the same file
    assert_eq!(load::<HubConfig>(Some(typo)).unwrap().unknown.len(), 2);
    let wrong = file("wrong.toml", "[queue]\nmax_bytes = \"many\"\n");
    let said = format!("{:#}", check::<CollectorConfig>(&wrong).unwrap_err());
    assert!(
        said.contains("parsing") && said.contains("max_bytes"),
        "{said}"
    );
    assert!(load::<CollectorConfig>(Some(wrong)).is_err());
    assert!(check::<CollectorConfig>(&dir.join("missing.toml")).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}
