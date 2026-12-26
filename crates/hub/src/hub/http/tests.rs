use axum::Extension;

use super::*;
use crate::{
    hub::core::Dirs,
    model::{HostModel, LaunchTarget, TargetWorkspace},
    sync::SyncHost,
};

/// `GET /who` on a router behind `auth`: the status and who it saw.
async fn who(addr: std::net::SocketAddr, bearer: Option<String>) -> (u16, String) {
    tokio::task::spawn_blocking(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let mut req = agent.get(format!("http://{addr}/who"));
        if let Some(bearer) = bearer {
            req = req.header("Authorization", &format!("Bearer {bearer}"));
        }
        let res = req.call().unwrap();
        let status = res.status().as_u16();
        (status, res.into_body().read_to_string().unwrap_or_default())
    })
    .await
    .unwrap()
}

#[test]
fn targets_are_noted_projects_with_a_directory_and_the_models_of_the_host() {
    let hosts = vec![
        (
            "navi".to_owned(),
            Dirs::from([
                (
                    "tsandrini".to_owned(),
                    vec!["ccdash".into(), "femtimer".into()],
                ),
                ("meteopress".to_owned(), Vec::new()),
            ]),
        ),
        ("flat".to_owned(), Dirs::new()),
    ];
    let projects = vec![
        ("meteopress".to_owned(), vec!["radar".to_owned()]),
        (
            "tsandrini".to_owned(),
            vec!["ccdash".to_owned(), "tsandrini".to_owned()],
        ),
        ("PesekMudra".to_owned(), vec!["site".to_owned()]),
    ];
    let workspaces = crate::hub::core::tests::recorded(&[
        ("meteopress", &[("navi", "/home/n/PB/meteopress")]),
        ("tsandrini", &[("navi", "/pb/tsandrini")]),
    ]);
    workspaces.place(
        "navi",
        crate::workspace::Place {
            home: None,
            root: Some("/home/n/PB".into()),
        },
    );
    let opus = HostModel {
        value: "opus".into(),
        resolved: Some("claude-opus-5-6".into()),
        label: "Opus 5.6".into(),
        description: "For complex work".into(),
        efforts: vec!["high".into()],
    };
    // NOTE: `away` said what it runs and is not connected any more
    let models = ["navi", "away"].map(|host| (host.to_owned(), vec![opus.clone()]));
    let targets = launch_targets_from(hosts, models.into(), &projects, &workspaces);
    assert_eq!(
        targets[0],
        LaunchTarget {
            host: "navi".into(),
            workspaces: vec![
                TargetWorkspace {
                    name: "meteopress".into(),
                    projects: Vec::new(),
                    dir: Some("/home/n/PB/meteopress".into()),
                },
                TargetWorkspace {
                    name: "tsandrini".into(),
                    projects: vec!["ccdash".into()],
                    dir: Some("/pb/tsandrini".into()),
                },
            ],
            models: vec![opus],
        }
    );
    assert_eq!(targets.len(), 2);
    assert!(targets[1].workspaces.is_empty());
    assert!(targets[1].models.is_empty(), "flat never said");
}

#[tokio::test]
async fn bearers_are_the_bootstrap_token_or_a_live_device() {
    let dir = std::env::temp_dir().join(format!("ccdash-auth-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    let guard = Guard {
        bootstrap: Arc::new("boot".into()),
        store: store.clone(),
    };
    let app = Router::new()
        .route(
            "/who",
            get(|Extension(who): Extension<Auth>| async move { format!("{who:?}") }),
        )
        .layer(middleware::from_fn_with_state(guard, auth));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (device, secret) = store
        .exec(|conn| tokens::mint(conn, "Phone", &Grant::OWNER, now_ms()))
        .await
        .unwrap()
        .unwrap();

    assert_eq!(who(addr, None).await.0, 401);
    assert_eq!(who(addr, Some("nope".into())).await.0, 401);
    assert_eq!(
        who(addr, Some("boot".into())).await,
        (200, "Bootstrap".into())
    );
    assert_eq!(
        who(addr, Some(secret.clone())).await,
        (200, format!("Device({})", device.id))
    );
    // the first use claimed the pairing link
    let mut claimed = None;
    for _ in 0..100 {
        let token = tokens::get(&store.reader().unwrap(), device.id)
            .unwrap()
            .unwrap();
        if token.expires_at.is_none() {
            claimed = Some(token);
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let claimed = claimed.expect("claimed");
    assert!(claimed.last_seen_at.is_some());
    assert!(claimed.user_agent.is_some());

    // revoked: out at the next request, the bootstrap token unaffected
    let id = device.id;
    store
        .exec(move |conn| tokens::revoke(conn, id, now_ms()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(who(addr, Some(secret)).await.0, 401);
    assert_eq!(who(addr, Some("boot".into())).await.0, 200);

    // an unopened link dies after its hour
    let (late, secret) = store
        .exec(|conn| {
            tokens::mint(
                conn,
                "Lost",
                &Grant::OWNER,
                now_ms() - tokens::PAIRING_MS - 1,
            )
        })
        .await
        .unwrap()
        .unwrap();
    assert!(late.expires_at.is_some());
    assert_eq!(who(addr, Some(secret)).await.0, 401);
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_open_session_moves_before_the_hub_has_its_transcript() {
    let host = |host: &str, connected, syncs: bool| SyncHost {
        host: host.into(),
        connected,
        status: syncs.then(Default::default),
    };
    let hosts = [
        host("navi", true, true),
        host("krupik", true, true),
        host("flat", false, true),
        host("pi", true, false),
    ];
    assert_eq!(fetches(&hosts, "krupik", Some("navi")), Some(true));
    // no one sends it: what the hub holds decides
    assert_eq!(fetches(&hosts, "krupik", None), None);
    assert_eq!(fetches(&hosts, "krupik", Some("flat")), None);
    assert_eq!(fetches(&hosts, "krupik", Some("pi")), None);
    // a machine that cannot fetch
    assert_eq!(fetches(&hosts, "flat", Some("navi")), Some(false));
    assert_eq!(fetches(&hosts, "pi", Some("navi")), Some(false));
}
