use std::collections::{BTreeMap, BTreeSet, HashSet};

use axum::http::Method;

use super::{super::routes::call, *};
use crate::{
    hub::core::Cmd,
    model::{Snapshot, Update},
    permissions::Preset,
    push,
    tokens::TokenKind,
    visibility::{Private, Sight},
};

/// A hub with nothing in it, served on loopback behind the bootstrap
/// token `boot`: its address, its store and its directory.
async fn hub(name: &str) -> (std::net::SocketAddr, Store, PathBuf) {
    let (addr, store, dir, _) = hub_with(name).await;
    (addr, store, dir)
}

/// The same, and the hub itself, for a test that reports to it as a
/// machine would; this one keeps attachments.
async fn hub_with(name: &str) -> (std::net::SocketAddr, Store, PathBuf, Hub) {
    hub_around(name, core_of).await
}

/// The core of a hub with nothing in it.
fn core_of(workspaces: Workspaces, store: Store) -> Hub {
    Hub::spawn(
        "hub".into(),
        "http://hub".into(),
        workspaces,
        store,
        None,
        0,
        None,
        BTreeMap::new(),
        false,
    )
}

/// The same around the core `core` makes.
async fn hub_around(
    name: &str,
    core: impl FnOnce(Workspaces, Store) -> Hub,
) -> (std::net::SocketAddr, Store, PathBuf, Hub) {
    let dir = std::env::temp_dir().join(format!("ccdash-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    let workspaces = Workspaces::configured(&[]);
    let hub = core(workspaces.clone(), store.clone());
    let sync = sync::hub::Mirror::open(store.clone(), &dir.join("sync"), hub.clone()).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let files = attachments::Attachments::open(&dir.join("attachments"), Default::default());
    tokio::spawn(serve(
        listener,
        hub.clone(),
        store.clone(),
        Arc::new("boot".into()),
        workspaces,
        Tokens::new(BTreeMap::new()),
        "http://hub".into(),
        None,
        dir.join("web"),
        sync,
        None,
        Arc::new(reports::Reports::open(&dir.join("reports"), 1).unwrap()),
        Some(Arc::new(files.unwrap())),
        Catalog::open(&dir.join("catalog.db"), &dir.join("t.db")).unwrap(),
        crate::terminal::hub::Terminals::new().unwrap(),
    ));
    (addr, store, dir, hub)
}

/// A key of `grant`, as the store mints it: its secret.
async fn key(store: &Store, grant: Grant) -> String {
    store
        .exec(move |conn| tokens::mint_key(conn, "test", &grant, None, now_ms()))
        .await
        .unwrap()
        .unwrap()
        .1
}

/// A registered path with something in the place of each parameter.
fn filled(path: &str) -> String {
    let segments: Vec<&str> = path
        .split('/')
        .map(|segment| match segment {
            "{id}" => "0",
            s if s.starts_with("{*") => "a/b",
            s if s.starts_with('{') => "x",
            s => s,
        })
        .collect();
    format!("/api/v1{}", segments.join("/"))
}

#[test]
fn every_route_names_its_code_and_every_code_has_a_route() {
    let (_, table) = routes().finish();
    let mut seen = BTreeSet::new();
    for route in &table {
        assert!(
            seen.insert((route.method.as_str(), route.path)),
            "{} {} twice",
            route.method,
            route.path
        );
    }
    // only what the caller itself is, and ending its own token, needs no code
    let open: Vec<_> = table
        .iter()
        .filter(|r| r.needs.is_none())
        .map(|r| (r.method.as_str(), r.path))
        .collect();
    assert_eq!(open, [("GET", "/me"), ("DELETE", "/me")]);
    let used: BTreeSet<Permission> = table.iter().filter_map(|r| r.needs).collect();
    for permission in Permission::ALL {
        assert!(used.contains(permission), "no route needs {permission}");
    }
    // what a reading code opens changes nothing: a GET, or one of the
    // three that take their question as a body
    let reading: BTreeSet<&str> = table
        .iter()
        .filter(|r| r.method != Method::GET && r.needs.is_some_and(Permission::reads))
        .map(|r| r.path)
        .collect();
    assert_eq!(
        reading,
        BTreeSet::from([
            "/notes/export",
            "/reports/{workspace}/{slug}/view",
            "/workspace/config/preview",
        ])
    );
}

#[tokio::test]
async fn the_whole_table_is_refused_or_passed_by_the_token_s_codes() {
    let (addr, store, dir) = hub("table").await;
    let reader = key(&store, Grant::Preset(Preset::ReadOnly)).await;
    let owner = key(&store, Grant::OWNER).await;
    let (_, table) = routes().finish();
    assert!(table.len() > 90, "{} routes", table.len());
    let (mut refused, mut passed) = (0, 0);
    for route in &table {
        let path = filled(route.path);
        let what = format!("{} {path}", route.method);
        assert_eq!(
            call(addr, &route.method, &path, None, None).await.0,
            401,
            "{what} without a token"
        );
        // NOTE: `DELETE /me` would end the keys this walk goes on with: it has a test of its own
        if route.needs.is_none() && route.method != Method::GET {
            continue;
        }
        let (status, body) = call(addr, &route.method, &path, Some(&reader), None).await;
        match route.needs.filter(|p| !Preset::ReadOnly.holds(*p)) {
            Some(lacking) => {
                // NOTE: only the check answers in this shape: the handler was not reached
                assert_eq!(status, 403, "{what} with a read-only key");
                assert_eq!(
                    body,
                    json!({
                        "message": format!("this key may not do that: missing {lacking}"),
                        "required": [lacking],
                        "missing": [lacking],
                    }),
                    "{what}"
                );
                refused += 1;
            }
            None => {
                assert!(
                    status != 401 && status != 403,
                    "{what} with a read-only key: {status}"
                );
                passed += 1;
            }
        }
        for bearer in [owner.as_str(), "boot"] {
            let status = call(addr, &route.method, &path, Some(bearer), None).await.0;
            assert!(
                status != 401 && status != 403,
                "{what} with an owner's token: {status}"
            );
        }
    }
    // both kinds were met: the table is not all of one
    assert!(
        refused > 30 && passed > 30,
        "{refused} refused, {passed} passed"
    );
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_token_says_what_it_is_and_grants_only_what_it_holds() {
    let (addr, store, dir) = hub("grants").await;
    let post = |bearer: &str, body: Value| {
        let bearer = bearer.to_owned();
        async move {
            call(
                addr,
                &Method::POST,
                "/api/v1/tokens",
                Some(&bearer),
                Some(body),
            )
            .await
        }
    };
    let me = |bearer: &str| {
        let bearer = bearer.to_owned();
        async move {
            call(addr, &Method::GET, "/api/v1/me", Some(&bearer), None)
                .await
                .1
        }
    };

    // the bootstrap token is an owner; so is a device paired as before
    let boot = me("boot").await;
    assert_eq!(
        (&boot["kind"], &boot["preset"], &boot["id"]),
        (&json!("bootstrap"), &json!("owner"), &Value::Null)
    );
    assert_eq!(
        boot["codes"].as_array().unwrap().len(),
        Permission::ALL.len()
    );
    let (status, paired) = post("boot", json!({ "label": "Phone" })).await;
    assert_eq!(status, 200);
    assert_eq!(
        (&paired["token"]["kind"], &paired["token"]["preset"]),
        (&json!("device"), &json!("owner"))
    );
    assert!(paired["url"].as_str().unwrap().contains("#token="));
    assert!(paired.get("secret").is_none());

    // a key: its secret once, no link, and afterwards only what it is
    let (status, minted) = post(
        "boot",
        json!({ "label": "dev panel", "kind": "key", "preset": "read-only", "expires_in_days": 30 }),
    )
    .await;
    assert_eq!(status, 200);
    let secret = minted["secret"].as_str().unwrap().to_owned();
    assert!(secret.starts_with(tokens::KEY_PREFIX));
    assert!(minted.get("url").is_none() && minted.get("svg").is_none());
    let expires = minted["token"]["expires_at"].as_i64().unwrap();
    assert!((expires - now_ms() - 30 * DAY_MS).abs() < 60_000);
    let mine = me(&secret).await;
    assert_eq!(
        (&mine["kind"], &mine["preset"], &mine["label"]),
        (&json!("key"), &json!("read-only"), &json!("dev panel"))
    );
    assert_eq!(mine["expires_at"], expires);
    assert_eq!(mine["codes"], json!(Preset::ReadOnly.codes()));
    let (status, listed) = call(addr, &Method::GET, "/api/v1/tokens", Some(&secret), None).await;
    assert_eq!(status, 200);
    assert!(!listed.to_string().contains(&secret));
    let row = listed["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["label"] == "dev panel")
        .unwrap();
    assert_eq!(
        (&row["kind"], &row["preset"], &row["current"]),
        (&json!("key"), &json!("read-only"), &json!(true))
    );
    assert_eq!(row["codes"], mine["codes"]);
    // the key still has its expiry after it was used
    let id = row["id"].as_i64().unwrap();
    let kept = tokens::get(&store.reader().unwrap(), id).unwrap().unwrap();
    assert_eq!(
        (kept.kind, kept.expires_at),
        (TokenKind::Key, Some(expires))
    );

    // a read-only key makes no tokens at all
    let (status, body) = post(&secret, json!({ "label": "More" })).await;
    assert_eq!(status, 403);
    assert_eq!(body["missing"], json!(["devices:manage"]));

    // a set of its own hands out what is in it, and no more
    let (status, minted) = post(
        "boot",
        json!({ "label": "Tablet", "kind": "key", "codes": ["devices:manage", "sessions:read"] }),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(minted["token"]["preset"], Value::Null);
    assert_eq!(
        minted["token"]["codes"],
        json!(["sessions:read", "devices:manage"])
    );
    let limited = minted["secret"].as_str().unwrap().to_owned();
    let (status, _) = post(
        &limited,
        json!({ "label": "Reader", "kind": "key", "codes": ["sessions:read"] }),
    )
    .await;
    assert_eq!(status, 200);
    let (status, body) = post(
        &limited,
        json!({ "label": "Writer", "kind": "key", "codes": ["sessions:read", "sessions:reply"] }),
    )
    .await;
    assert_eq!(status, 403);
    assert_eq!(
        body,
        json!({
            "message": "this key may not grant that: missing sessions:reply",
            "required": ["sessions:read", "sessions:reply"],
            "missing": ["sessions:reply"],
        })
    );
    // a preset only with every one of its codes; the default is the owner's
    for body in [
        json!({ "label": "Reads", "preset": "read-only" }),
        json!({ "label": "All", "preset": "owner" }),
        json!({ "label": "All" }),
    ] {
        let (status, refused) = post(&limited, body.clone()).await;
        assert_eq!(status, 403, "{body}");
        assert!(!refused["missing"].as_array().unwrap().is_empty());
    }
    let count = || {
        tokens::list(&store.reader().unwrap(), now_ms())
            .unwrap()
            .len()
    };
    assert_eq!(count(), 4);

    // what is no kind, preset, code or life is refused with the reason
    for (body, why) in [
        (json!({ "label": "x", "preset": "root" }), "unknown preset"),
        (
            json!({ "label": "x", "codes": ["sessions:fly"] }),
            "unknown permission",
        ),
        (json!({ "label": "x", "codes": [] }), "at least one"),
        (
            json!({ "label": "x", "preset": "owner", "codes": ["sessions:read"] }),
            "not both",
        ),
        (json!({ "label": "x", "kind": "robot" }), "unknown kind"),
        (json!({ "label": "x", "expires_in_days": 7 }), "only a key"),
        (
            json!({ "label": "x", "kind": "key", "expires_in_days": 0 }),
            "1 to",
        ),
        (json!({ "label": " ", "kind": "key" }), "label is empty"),
    ] {
        let (status, answer) = post("boot", body.clone()).await;
        assert_eq!(status, 422, "{body}");
        assert!(
            answer["error"].as_str().unwrap().contains(why),
            "{body}: {answer}"
        );
    }
    // NOTE: a misspelt field must not fall back to an owner's token
    let (status, _) = post("boot", json!({ "label": "x", "permissions": [] })).await;
    assert_eq!(status, 422);
    assert_eq!(count(), 4);
    // nor does a change pass with a field that is none: nothing is renamed, nothing granted
    let path = format!("/api/v1/tokens/{}", mine["id"]);
    for body in [
        json!({ "label": "y", "permissions": ["sessions:stop"] }),
        json!({ "label": "y", "preset": "root" }),
        json!({ "label": "y", "preset": "owner", "codes": ["sessions:read"] }),
        json!({ "label": "y", "codes": [] }),
        json!({ "label": " ", "preset": "owner" }),
        json!({}),
    ] {
        let (status, _) = call(
            addr,
            &Method::PATCH,
            &path,
            Some("boot"),
            Some(body.clone()),
        )
        .await;
        assert_eq!(status, 422, "{body}");
    }
    let mine = me(&secret).await;
    assert_eq!(
        (&mine["label"], &mine["preset"]),
        (&json!("dev panel"), &json!("read-only"))
    );
    let renamed = json!({ "label": "y" });
    let (status, _) = call(addr, &Method::PATCH, &path, Some("boot"), Some(renamed)).await;
    assert_eq!((status, &me(&secret).await["label"]), (200, &json!("y")));
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `method path` under `/api/v1/tokens` as `bearer`, with `body`.
async fn tokens_call(
    addr: std::net::SocketAddr,
    method: Method,
    path: &str,
    bearer: &str,
    body: Option<Value>,
) -> (u16, Value) {
    let path = format!("/api/v1/tokens{path}");
    call(addr, &method, &path, Some(bearer), body).await
}

/// A key of `codes` made through the API by the hub's own token: its
/// id and its secret.
async fn key_of(addr: std::net::SocketAddr, label: &str, grant: Value) -> (i64, String) {
    let mut body = json!({ "label": label, "kind": "key" });
    body.as_object_mut()
        .unwrap()
        .extend(grant.as_object().unwrap().clone());
    let (status, minted) = tokens_call(addr, Method::POST, "", "boot", Some(body)).await;
    assert_eq!(status, 200, "{label}: {minted}");
    (
        minted["token"]["id"].as_i64().unwrap(),
        minted["secret"].as_str().unwrap().to_owned(),
    )
}

#[tokio::test]
async fn a_token_changes_and_revokes_only_what_it_could_have_made() {
    let (addr, store, dir) = hub("reach").await;
    let me = |bearer: &str| {
        let bearer = bearer.to_owned();
        async move {
            call(addr, &Method::GET, "/api/v1/me", Some(&bearer), None)
                .await
                .1
        }
    };
    let codes = json!({ "codes": ["devices:manage", "sessions:read"] });
    let (limited_id, limited) = key_of(addr, "Limited", codes).await;
    let (reader_id, reader) = key_of(addr, "Reader", json!({ "codes": ["sessions:read"] })).await;
    let (owner_id, owner) = key_of(addr, "Owner", json!({ "preset": "owner" })).await;
    let (stopper_id, _) = key_of(addr, "Stopper", json!({ "codes": ["sessions:stop"] })).await;
    let at = |id: i64| format!("/{id}");

    // it raises neither its own grant nor another's above what it holds
    for (id, grant) in [
        (limited_id, json!({ "preset": "owner" })),
        (limited_id, json!({ "preset": "read-only" })),
        (
            limited_id,
            json!({ "codes": ["devices:manage", "sessions:read", "sessions:reply"] }),
        ),
        (
            reader_id,
            json!({ "codes": ["sessions:read", "sessions:stop"] }),
        ),
        (reader_id, json!({ "preset": "owner" })),
    ] {
        let (status, body) =
            tokens_call(addr, Method::PATCH, &at(id), &limited, Some(grant.clone())).await;
        assert_eq!(status, 403, "{id} {grant}: {body}");
        assert!(
            body["message"]
                .as_str()
                .unwrap()
                .starts_with("this key may not grant that: missing "),
            "{body}"
        );
        assert!(!body["missing"].as_array().unwrap().is_empty());
    }
    let (status, body) = tokens_call(
        addr,
        Method::PATCH,
        &at(reader_id),
        &limited,
        Some(json!({ "codes": ["sessions:read", "sessions:stop"] })),
    )
    .await;
    assert_eq!((status, &body["missing"]), (403, &json!(["sessions:stop"])));
    assert_eq!(
        me(&limited).await["codes"],
        json!(["sessions:read", "devices:manage"])
    );
    assert_eq!(me(&reader).await["codes"], json!(["sessions:read"]));

    // a token that holds more is neither renamed, regranted, renewed nor revoked
    for id in [owner_id, stopper_id] {
        for (method, path, body) in [
            (Method::PATCH, at(id), Some(json!({ "label": "Mine now" }))),
            (
                Method::PATCH,
                at(id),
                Some(json!({ "codes": ["sessions:read"] })),
            ),
            (Method::POST, format!("/{id}/renew"), Some(json!({}))),
            (Method::DELETE, at(id), None),
        ] {
            let (status, refused) = tokens_call(addr, method.clone(), &path, &limited, body).await;
            assert_eq!(status, 403, "{method} {path}: {refused}");
            assert!(
                refused["message"]
                    .as_str()
                    .unwrap()
                    .contains("a token that holds more: missing "),
                "{refused}"
            );
        }
    }
    let (status, refused) =
        tokens_call(addr, Method::DELETE, &at(stopper_id), &limited, None).await;
    assert_eq!(
        (status, refused),
        (
            403,
            json!({
                "message": "this key may not revoke a token that holds more: missing sessions:stop",
                "required": ["sessions:stop"],
                "missing": ["sessions:stop"],
            })
        )
    );
    let mine = me(&owner).await;
    assert_eq!(
        (&mine["label"], &mine["preset"]),
        (&json!("Owner"), &json!("owner"))
    );

    // what it could have made, it renames, regrants, renews and revokes
    let (status, changed) = tokens_call(
        addr,
        Method::PATCH,
        &at(reader_id),
        &limited,
        Some(json!({ "label": "Looker", "codes": ["sessions:read"] })),
    )
    .await;
    assert_eq!(status, 200, "{changed}");
    assert_eq!(
        (&changed["token"]["label"], &changed["token"]["codes"]),
        (&json!("Looker"), &json!(["sessions:read"]))
    );
    let (status, renewed) = tokens_call(
        addr,
        Method::POST,
        &format!("/{reader_id}/renew"),
        &limited,
        Some(json!({ "expires_in_days": 7 })),
    )
    .await;
    assert_eq!(status, 200, "{renewed}");
    let expires = renewed["token"]["expires_at"].as_i64().unwrap();
    assert!((expires - now_ms() - 7 * DAY_MS).abs() < 60_000);
    assert_eq!(me(&reader).await["expires_at"], expires);
    // the owner gives more; the token says so at its next request
    let (status, _) = tokens_call(
        addr,
        Method::PATCH,
        &at(reader_id),
        "boot",
        Some(json!({ "preset": "read-only" })),
    )
    .await;
    assert_eq!(status, 200);
    let mine = me(&reader).await;
    assert_eq!(
        (&mine["preset"], &mine["codes"]),
        (&json!("read-only"), &json!(Preset::ReadOnly.codes()))
    );
    // now it holds more than the limited key: out of its reach
    let (status, _) = tokens_call(addr, Method::DELETE, &at(reader_id), &limited, None).await;
    assert_eq!(status, 403);

    // a token lowers its own grant, and then has what it kept
    let (status, _) = tokens_call(
        addr,
        Method::PATCH,
        &at(limited_id),
        &limited,
        Some(json!({ "codes": ["devices:manage"] })),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(me(&limited).await["codes"], json!(["devices:manage"]));
    let (status, _) = call(addr, &Method::GET, "/api/v1/snapshot", Some(&limited), None).await;
    assert_eq!(status, 403);
    let (status, _) = tokens_call(
        addr,
        Method::PATCH,
        &at(limited_id),
        &limited,
        Some(json!({ "codes": ["devices:manage", "sessions:read"] })),
    )
    .await;
    assert_eq!(status, 403);

    // a key lives 1 to 3650 days or until revoked; a device's token is not renewed
    let renew = |id: i64, body: Value| async move {
        tokens_call(
            addr,
            Method::POST,
            &format!("/{id}/renew"),
            "boot",
            Some(body),
        )
        .await
    };
    for days in [0, 3651, 99999] {
        let (status, refused) = renew(owner_id, json!({ "expires_in_days": days })).await;
        assert_eq!(status, 422, "{days}");
        assert!(
            refused["error"]
                .as_str()
                .unwrap()
                .contains("1 to 3650 days"),
            "{refused}"
        );
    }
    let (status, _) = renew(owner_id, json!({ "days": 7 })).await;
    assert_eq!(status, 422);
    assert_eq!(me(&owner).await["expires_at"], Value::Null);
    let (status, renewed) = renew(owner_id, json!({ "expires_in_days": 3650 })).await;
    assert_eq!(status, 200);
    assert!(renewed["token"]["expires_at"].as_i64().unwrap() > now_ms() + 3649 * DAY_MS);
    let (status, renewed) = renew(owner_id, json!({})).await;
    assert_eq!(
        (status, &renewed["token"]["expires_at"]),
        (200, &Value::Null)
    );
    let (status, paired) = tokens_call(
        addr,
        Method::POST,
        "",
        "boot",
        Some(json!({ "label": "Phone" })),
    )
    .await;
    assert_eq!(status, 200);
    let phone = paired["token"]["id"].as_i64().unwrap();
    let (status, refused) = renew(phone, json!({ "expires_in_days": 7 })).await;
    assert_eq!(status, 422);
    assert!(refused["error"].as_str().unwrap().contains("only a key"));
    assert_eq!(paired["token"]["expires_at"], {
        let kept = tokens::get(&store.reader().unwrap(), phone)
            .unwrap()
            .unwrap();
        json!(kept.expires_at)
    });

    // an expired key is renewed, and not otherwise changed; a revoked one is gone
    let (expired_id, expired) = key_of(addr, "Ran out", json!({ "preset": "read-only" })).await;
    let expire = || async {
        store
            .exec(move |conn| tokens::renew(conn, expired_id, Some(now_ms() - 1)))
            .await
            .unwrap()
            .unwrap();
    };
    // what the list says of a token: none when it is not listed
    let ended = |id: i64| async move {
        let (status, list) = tokens_call(addr, Method::GET, "", "boot", None).await;
        assert_eq!(status, 200);
        let tokens = list["tokens"].as_array().unwrap();
        let token = tokens.iter().find(|t| t["id"] == id)?;
        Some(token["ended"].as_bool().unwrap())
    };
    assert_eq!(ended(expired_id).await, Some(false));
    expire().await;
    let get_me = |bearer: String| async move {
        call(addr, &Method::GET, "/api/v1/me", Some(&bearer), None)
            .await
            .0
    };
    assert_eq!(get_me(expired.clone()).await, 401);
    // the list keeps it, marked as ended; a link past its hour is not listed
    assert_eq!(ended(expired_id).await, Some(true));
    assert_eq!(ended(owner_id).await, Some(false));
    let dead = store
        .exec(|conn| {
            let made = now_ms() - tokens::PAIRING_MS - 1;
            tokens::mint(conn, "Never opened", &Grant::OWNER, made)
        })
        .await
        .unwrap()
        .unwrap()
        .0;
    assert_eq!(ended(dead.id).await, None);
    assert_eq!(ended(phone).await, Some(false));
    let (status, _) = tokens_call(
        addr,
        Method::PATCH,
        &at(expired_id),
        "boot",
        Some(json!({ "label": "x" })),
    )
    .await;
    assert_eq!(status, 404);
    let (status, renewed) = renew(expired_id, json!({ "expires_in_days": 1 })).await;
    assert_eq!((status, &renewed["token"]["ended"]), (200, &json!(false)));
    assert_eq!(get_me(expired.clone()).await, 200);
    assert_eq!(ended(expired_id).await, Some(false));
    // ended once more, it is revoked from the list as any other
    expire().await;
    assert_eq!(ended(expired_id).await, Some(true));
    let (status, _) = tokens_call(addr, Method::DELETE, &at(expired_id), "boot", None).await;
    assert_eq!(status, 200);
    assert_eq!(ended(expired_id).await, None);
    assert_eq!(get_me(expired).await, 401);
    for (method, path, body) in [
        (Method::PATCH, at(expired_id), Some(json!({ "label": "x" }))),
        (
            Method::POST,
            format!("/{expired_id}/renew"),
            Some(json!({})),
        ),
        (Method::DELETE, at(expired_id), None),
        (Method::DELETE, at(9999), None),
    ] {
        let (status, _) = tokens_call(addr, method.clone(), &path, "boot", body).await;
        assert_eq!(status, 404, "{method} {path}");
    }
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn any_live_token_ends_itself_and_no_other() {
    let (addr, store, dir) = hub("end").await;
    let status = |method: Method, path: &'static str, bearer: String| async move {
        call(addr, &method, path, Some(&bearer), None).await.0
    };
    // a token that may do next to nothing still signs itself out
    let (_, stopper) = key_of(addr, "Stopper", json!({ "codes": ["sessions:stop"] })).await;
    let (reader_id, reader) = key_of(addr, "Reader", json!({ "preset": "read-only" })).await;
    let (_, other) = key_of(addr, "Other", json!({ "preset": "read-only" })).await;
    store
        .exec(move |conn| {
            let sub = push::Subscribe {
                endpoint: "https://p/reader".into(),
                keys: push::SubscribeKeys {
                    p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".into(),
                    auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
                },
                desk: None,
            };
            push::subscribe(conn, &sub, None, Some(reader_id), now_ms())
        })
        .await
        .unwrap()
        .unwrap();
    for secret in [&stopper, &reader] {
        assert_eq!(status(Method::GET, "/api/v1/me", secret.clone()).await, 200);
    }
    let (code, ended) = call(addr, &Method::DELETE, "/api/v1/me", Some(&reader), None).await;
    assert_eq!(
        (code, ended),
        (200, json!({ "revoked": true, "subscriptions": 1 }))
    );
    assert_eq!(
        status(Method::DELETE, "/api/v1/me", stopper.clone()).await,
        200
    );
    for secret in [&stopper, &reader] {
        assert_eq!(status(Method::GET, "/api/v1/me", secret.clone()).await, 401);
        assert_eq!(
            status(Method::DELETE, "/api/v1/me", secret.clone()).await,
            401
        );
    }
    // no one else went, and the hub's own token is not ended this way
    assert_eq!(status(Method::GET, "/api/v1/me", other).await, 200);
    assert_eq!(
        status(Method::DELETE, "/api/v1/me", "boot".into()).await,
        409
    );
    assert_eq!(status(Method::GET, "/api/v1/me", "boot".into()).await, 200);
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn the_lists_name_a_session_only_to_a_token_that_reads_sessions() {
    let (addr, store, dir, hub) = hub_with("lists").await;
    hub.send(Cmd::Worktrees {
        host: "desk".into(),
        worktrees: vec![crate::worktrees::Worktree {
            workspace: "w".into(),
            project: Some("app".into()),
            name: "fix".into(),
            path: "/w/app/.claude/worktrees/fix".into(),
            branch: Some("fix".into()),
            head: "0123abcd".into(),
            base: Some("main".into()),
            ahead: Some(1),
            behind: Some(0),
            changed: 1,
            untracked: 0,
            size: None,
            changed_at: 7,
            missing: false,
            locked: false,
            made_by: Some("s1".into()),
            made_at: Some(5),
            tried: false,
        }],
    })
    .await
    .unwrap();
    hub.send(Cmd::Terminals {
        host: "desk".into(),
        shells: vec![crate::terminal::Shell {
            id: "abcdef012345".into(),
            cwd: "/w/app".into(),
            command: "fish".into(),
            title: None,
            session: Some("s1".into()),
            created_at: 5,
            attached: false,
        }],
    })
    .await
    .unwrap();
    let id = "0123456789abcdef01234567";
    store
        .exec(move |conn| {
            crate::attachments::insert(
                conn,
                &crate::attachments::Attachment {
                    id: id.into(),
                    name: "shot.png".into(),
                    kind: crate::attachments::Kind::Image,
                    mime: "image/png".into(),
                    bytes: 3,
                    sha256: "00".into(),
                    session: Some("s1".into()),
                    workspace: Some("w".into()),
                    created_at: now_ms(),
                    fetched_at: None,
                    pinned: false,
                    source: crate::attachments::Source::Panel,
                    caption: None,
                    metadata: Default::default(),
                    expires_at: None,
                    url: None,
                },
            )
        })
        .await
        .unwrap()
        .unwrap();

    let lists = |codes: Value| async move {
        let (_, key) = key_of(addr, "Lists", json!({ "codes": codes })).await;
        let get = |path: String| {
            let key = key.clone();
            async move {
                let (status, body) = call(addr, &Method::GET, &path, Some(&key), None).await;
                assert_eq!(status, 200, "{path}: {body}");
                body
            }
        };
        let worktrees = get("/api/v1/worktrees".into()).await;
        let shells = get("/api/v1/terminals".into()).await;
        let files = get("/api/v1/attachments".into()).await;
        let file = get(format!("/api/v1/attachments/{id}")).await;
        let pinned = call(
            addr,
            &Method::PATCH,
            &format!("/api/v1/attachments/{id}"),
            Some(&key),
            Some(json!({ "pinned": true })),
        )
        .await;
        assert_eq!(pinned.0, 200);
        // the rest of each row is there either way
        assert_eq!(worktrees["hosts"][0]["worktrees"][0]["name"], "fix");
        assert_eq!(shells["hosts"][0]["shells"][0]["command"], "fish");
        assert!(file["attachment"]["url"].is_string());
        [
            worktrees["hosts"][0]["worktrees"][0]["made_by"].clone(),
            shells["hosts"][0]["shells"][0]["session"].clone(),
            files["attachments"][0]["session"].clone(),
            file["attachment"]["session"].clone(),
            pinned.1["attachment"]["session"].clone(),
        ]
    };
    let own = [
        "worktrees:read",
        "shells:read",
        "attachments:read",
        "attachments:write",
    ];
    assert_eq!(lists(json!(own)).await, [(); 5].map(|()| Value::Null));
    let with_sessions: Vec<&str> = own.into_iter().chain(["sessions:read"]).collect();
    assert_eq!(
        lists(json!(with_sessions)).await,
        [(); 5].map(|()| json!("s1"))
    );
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A viewer that sees every project and holds `codes`.
fn viewer(codes: &[Permission]) -> Seen {
    Seen {
        sight: Sight::everything(),
        private: Private::default(),
        shows: false,
        until: None,
        grant: Grant::of(codes.iter().copied()),
    }
}

/// `update` is sent to a token that reads sessions only when it also
/// holds `code`.
fn needs(update: Update, code: Permission) {
    use Permission::SessionsRead;
    let mut hidden = Told::default();
    let kind = serde_json::to_value(&update).unwrap()["type"].clone();
    let alone = viewer(&[SessionsRead]);
    assert!(
        alone.update(update.clone(), &mut hidden).is_none(),
        "{kind} without {code}"
    );
    // no other reading code stands in for it
    let others: Vec<Permission> = Preset::ReadOnly
        .codes()
        .into_iter()
        .filter(|p| *p != code)
        .collect();
    assert!(
        viewer(&others)
            .update(update.clone(), &mut hidden)
            .is_none(),
        "{kind} with every reading code but {code}"
    );
    let sent = viewer(&[SessionsRead, code]).update(update, &mut hidden);
    assert_eq!(
        sent.map(|u| serde_json::to_value(&u).unwrap()["type"].clone()),
        Some(kind)
    );
}

/// One test per kind of update that belongs to another code than the
/// stream's own.
macro_rules! an_update_needs_its_code {
    ($($name:ident: $update:expr => $code:ident;)*) => {
        $(
            #[test]
            fn $name() {
                needs($update, Permission::$code);
            }
        )*
    };
}

an_update_needs_its_code! {
    notes_reach_only_a_token_that_reads_notes:
        Update::Notes { workspace: "acme".into() } => NotesRead;
    worktrees_reach_only_a_token_that_reads_worktrees:
        Update::Worktrees { host: "desk".into() } => WorktreesRead;
    shells_reach_only_a_token_that_reads_shells:
        Update::Terminals { host: "desk".into() } => ShellsRead;
    settings_reach_only_a_token_that_reads_settings:
        Update::Settings => SettingsRead;
    the_harness_reaches_only_a_token_that_reads_it:
        Update::Harness { scope: crate::harness::Scope::Everywhere } => HarnessRead;
    limits_reach_only_a_token_that_reads_analytics:
        Update::RateLimits { rate_limits: Default::default() } => AnalyticsRead;
}

fn draft(key: &str) -> crate::model::Draft {
    crate::model::Draft {
        key: key.into(),
        text: "half a prompt".into(),
        updated_at: 1,
        editing: None,
        notice: None,
    }
}

#[test]
fn drafts_reach_only_a_token_that_may_reply() {
    use Permission::{SessionsRead, SessionsReply};
    let mut hidden = Told::default();
    let update = || Update::Draft {
        draft: draft("start"),
    };
    for reader in [viewer(&[SessionsRead]), viewer(&Preset::ReadOnly.codes())] {
        assert!(reader.update(update(), &mut hidden).is_none());
    }
    assert!(
        viewer(&[SessionsRead, SessionsReply])
            .update(update(), &mut hidden)
            .is_some()
    );
}

#[test]
fn what_the_stream_is_for_reaches_a_token_that_reads_sessions_alone() {
    let alone = viewer(&[Permission::SessionsRead]);
    // a removal is told of a session the stream showed
    let mut hidden = Told {
        shown: HashSet::from(["s1".to_owned()]),
        hidden: HashSet::new(),
    };
    let launch = crate::model::Launch {
        id: "l1".into(),
        host: "desk".into(),
        workspace: "acme".into(),
        project: None,
        resume: None,
        at: 1,
        state: crate::model::LaunchState::Pending,
    };
    for update in [
        Update::Removed {
            host: "desk".into(),
            id: "s1".into(),
        },
        Update::Hosts { hosts: Vec::new() },
        Update::Launch { launch },
    ] {
        let kind = serde_json::to_value(&update).unwrap()["type"].clone();
        assert!(alone.update(update, &mut hidden).is_some(), "{kind}");
    }
}

#[test]
fn a_snapshot_leaves_out_what_belongs_to_a_code_the_token_lacks() {
    use Permission::{AnalyticsRead, SessionsRead, SessionsReply};
    let snapshot = || Snapshot {
        host: "hub".into(),
        now: 1,
        workspaces: vec!["acme".into()],
        hosts: Vec::new(),
        sessions: Vec::new(),
        rate_limits: Some(Default::default()),
        hub: None,
        drafts: vec![draft("start"), draft("session:s1")],
    };
    let (alone, _) = viewer(&[SessionsRead]).snapshot(snapshot());
    assert_eq!((alone.rate_limits, alone.drafts.len()), (None, 0));
    assert_eq!(alone.workspaces, ["acme"]);
    let (reads, _) = viewer(&Preset::ReadOnly.codes()).snapshot(snapshot());
    assert!(reads.rate_limits.is_some() && reads.drafts.is_empty());
    let (writes, _) = viewer(&[SessionsRead, SessionsReply]).snapshot(snapshot());
    assert!(writes.rate_limits.is_none() && writes.drafts.len() == 2);
    let (both, _) = viewer(&[SessionsRead, SessionsReply, AnalyticsRead]).snapshot(snapshot());
    assert!(both.rate_limits.is_some() && both.drafts.len() == 2);
}

/// What `bearer`'s stream sends until it ends or `wait` is over: the
/// events as (name, data), and whether the hub ended it.
async fn stream_of(
    addr: std::net::SocketAddr,
    bearer: &str,
    wait: Duration,
) -> (Vec<(String, Value)>, bool) {
    use std::io::Read;

    let (url, bearer) = (format!("http://{addr}/api/v1/stream"), bearer.to_owned());
    tokio::task::spawn_blocking(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(wait))
            .build()
            .into();
        let response = agent
            .get(url)
            .header("Authorization", format!("Bearer {bearer}"))
            .call()
            .unwrap();
        assert_eq!(response.status().as_u16(), 200);
        let mut reader = response.into_body().into_reader();
        let (mut text, mut piece) = (Vec::new(), [0u8; 4096]);
        // NOTE: a read that runs into the timeout is the stream still open
        let ended = loop {
            match reader.read(&mut piece) {
                Ok(0) => break true,
                Ok(n) => text.extend_from_slice(&piece[..n]),
                Err(_) => break false,
            }
        };
        let events = String::from_utf8_lossy(&text)
            .split("\n\n")
            .filter_map(|event| {
                let line = |name: &str| {
                    event
                        .lines()
                        .find_map(|l| l.strip_prefix(name))
                        .map(str::trim)
                };
                Some((
                    line("event:")?.to_owned(),
                    serde_json::from_str(line("data:")?).unwrap_or_default(),
                ))
            })
            .collect();
        (events, ended)
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn a_stream_carries_only_what_its_token_s_codes_cover() {
    let (addr, store, dir) = hub("stream").await;
    let (_, alone) = key_of(addr, "Alone", json!({ "codes": ["sessions:read"] })).await;
    let (_, reads) = key_of(addr, "Reads", json!({ "preset": "read-only" })).await;
    let put = |path: &'static str, body: Value| async move {
        let (status, answer) = call(addr, &Method::PUT, path, Some("boot"), Some(body)).await;
        assert_eq!(status, 200, "{path}: {answer}");
    };
    put("/api/v1/drafts/start", json!({ "text": "before" })).await;

    let wait = Duration::from_millis(1500);
    let streams = [alone.as_str(), reads.as_str(), "boot"].map(|bearer| {
        let bearer = bearer.to_owned();
        tokio::spawn(async move { stream_of(addr, &bearer, wait).await })
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    put("/api/v1/settings/composer.vim", json!({ "value": "on" })).await;
    put("/api/v1/drafts/start", json!({ "text": "after" })).await;

    let mut seen = Vec::new();
    for stream in streams {
        let (events, ended) = stream.await.unwrap();
        assert!(!ended, "a stream ended by itself");
        let (first, snapshot) = &events[0];
        assert_eq!(first, "snapshot");
        let kinds: Vec<String> = events[1..]
            .iter()
            .filter(|(name, _)| name == "update")
            .map(|(_, update)| update["type"].as_str().unwrap().to_owned())
            .collect();
        seen.push((snapshot["drafts"].as_array().unwrap().len(), kinds));
    }
    let has = |kinds: &[String], kind: &str| kinds.iter().any(|k| k == kind);
    // sessions:read alone: neither the draft there was, nor either update
    let (drafts, kinds) = &seen[0];
    assert_eq!(*drafts, 0);
    assert!(!has(kinds, "settings") && !has(kinds, "draft"), "{kinds:?}");
    // every reading code: the settings' word, still no draft
    let (drafts, kinds) = &seen[1];
    assert_eq!(*drafts, 0);
    assert!(has(kinds, "settings") && !has(kinds, "draft"), "{kinds:?}");
    // an owner: all of it, as before
    let (drafts, kinds) = &seen[2];
    assert_eq!(*drafts, 1);
    assert!(has(kinds, "settings") && has(kinds, "draft"), "{kinds:?}");
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_stream_ends_when_its_token_s_grant_or_life_changes() {
    let (addr, store, dir) = hub("regrant").await;
    let wait = Duration::from_secs(20);
    let open = |bearer: &str| {
        let bearer = bearer.to_owned();
        tokio::spawn(async move {
            let started = std::time::Instant::now();
            let (events, ended) = stream_of(addr, &bearer, wait).await;
            (events.len(), ended, started.elapsed())
        })
    };
    let (regranted_id, regranted) =
        key_of(addr, "Regranted", json!({ "preset": "read-only" })).await;
    let (renamed_id, renamed) = key_of(addr, "Renamed", json!({ "preset": "read-only" })).await;
    let (renewed_id, renewed) = key_of(addr, "Renewed", json!({ "preset": "read-only" })).await;
    let (_, ending) = key_of(addr, "Ending", json!({ "preset": "read-only" })).await;
    let streams = [&regranted, &renewed, &ending].map(|bearer| open(bearer));
    let kept = tokio::spawn({
        let renamed = renamed.clone();
        async move {
            stream_of(addr, &renamed, Duration::from_millis(2500))
                .await
                .1
        }
    });
    tokio::time::sleep(Duration::from_millis(500)).await;

    let (status, _) = tokens_call(
        addr,
        Method::PATCH,
        &format!("/{regranted_id}"),
        "boot",
        Some(json!({ "codes": ["sessions:read"] })),
    )
    .await;
    assert_eq!(status, 200);
    let (status, _) = tokens_call(
        addr,
        Method::PATCH,
        &format!("/{renamed_id}"),
        "boot",
        Some(json!({ "label": "Another name" })),
    )
    .await;
    assert_eq!(status, 200);
    let (status, _) = tokens_call(
        addr,
        Method::POST,
        &format!("/{renewed_id}/renew"),
        "boot",
        Some(json!({ "expires_in_days": 1 })),
    )
    .await;
    assert_eq!(status, 200);
    let (status, _) = call(addr, &Method::DELETE, "/api/v1/me", Some(&ending), None).await;
    assert_eq!(status, 200);

    for (stream, what) in streams.into_iter().zip(["regranted", "renewed", "ended"]) {
        let (events, ended, took) = stream.await.unwrap();
        assert!(events >= 1, "{what}: no snapshot");
        assert!(ended && took < Duration::from_secs(10), "{what}: {took:?}");
    }
    // a new name is no reason to end a stream
    assert!(!kept.await.unwrap());
    // the regranted key comes back with what it holds now
    let (events, _) = stream_of(addr, &regranted, Duration::from_millis(300)).await;
    assert_eq!(events[0].0, "snapshot");
    let (status, _) = call(addr, &Method::GET, "/api/v1/tokens", Some(&regranted), None).await;
    assert_eq!(status, 403);
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `method path` under `/api/v1/harness` as `bearer`, with `body`.
async fn harness_call(
    addr: std::net::SocketAddr,
    method: Method,
    path: &str,
    bearer: &str,
    body: Option<Value>,
) -> (u16, Value) {
    let path = format!("/api/v1/harness{path}");
    call(addr, &method, &path, Some(bearer), body).await
}

/// The 403 of a key that lacks `code`, as the check before a handler
/// answers it.
fn lacking(code: &str) -> Value {
    json!({
        "message": format!("this key may not do that: missing {code}"),
        "required": [code],
        "missing": [code],
    })
}

#[tokio::test]
async fn the_harness_is_read_proposed_and_decided_each_by_its_code() {
    use Method as M;

    let (addr, store, dir) = hub("harness").await;
    let codes = |codes: &[&str]| json!({ "codes": codes });
    let (_, blind) = key_of(addr, "Blind", codes(&["sessions:read"])).await;
    let (_, reads) = key_of(addr, "Reads", codes(&["sessions:read", "harness:read"])).await;
    let (writer, writes) = key_of(addr, "Writes", codes(&["harness:read", "harness:write"])).await;
    let (_, proposes) = key_of(addr, "Proposes", codes(&["harness:write"])).await;
    let (_, names) = key_of(addr, "Names", codes(&["harness:read", "devices:read"])).await;
    let (publisher, publishes) = key_of(
        addr,
        "Publishes",
        codes(&["harness:read", "harness:publish"]),
    )
    .await;
    let commits = |text: &str| json!([{ "path": "commits.md", "content": text }]);
    let new = json!({
        "kind": "instruction",
        "scope": { "at": "everywhere" },
        "name": "commits",
        "files": commits("Write them short.\n"),
        "note": "first",
    });

    // harness:read: the list and an entry
    for path in ["", "/1", "?removed=1", "/machines"] {
        let answer = harness_call(addr, M::GET, path, &blind, None).await;
        assert_eq!(answer, (403, lacking("harness:read")), "{path}");
    }
    let answer = harness_call(addr, M::GET, "", &reads, None).await;
    assert_eq!(answer, (200, json!({ "entries": [] })));

    // harness:write: a new entry, a draft, a restore, a draft taken back; reading and deciding
    // are not it
    let draft = json!({ "base": 1, "files": commits("Shorter.\n") });
    for bearer in [&reads, &publishes] {
        for (path, body) in [
            ("", Some(new.clone())),
            ("/1/versions", Some(draft.clone())),
            ("/1/versions/1/restore", None),
            ("/1/versions/1/withdraw", None),
        ] {
            let answer = harness_call(addr, M::POST, path, bearer, body).await;
            assert_eq!(answer, (403, lacking("harness:write")), "{path}");
        }
    }
    let (status, made) = harness_call(addr, M::POST, "", &writes, Some(new.clone())).await;
    assert_eq!(status, 200, "{made}");
    assert_eq!(made["warnings"], json!([]));
    assert_eq!(made["entry"]["published"], Value::Null);
    // the entry carries the draft that waits, as the version is answered
    assert_eq!(made["entry"]["drafts"], json!([made["version"]]));
    let id = made["entry"]["id"].as_i64().unwrap();
    let version = &made["version"];
    assert_eq!(
        (&version["version"], &version["state"]),
        (&json!(1), &json!("draft"))
    );
    // made with the token of that id; its label is the devices' to tell, and this key reads none
    let token =
        |id: i64, label: Option<&str>| json!({ "kind": "panel", "detail": label, "token": id });
    assert_eq!(version["origin"], token(writer, None));
    assert_eq!(version["note"], "first");
    assert_eq!(version["applies"], json!({ "when": "always" }));
    let (status, again) = harness_call(addr, M::POST, "", &writes, Some(new)).await;
    assert_eq!(status, 409, "{again}");

    // harness:publish: publish, reject and remove; reading and proposing are not it
    for bearer in [&reads, &writes] {
        for (method, path, body) in [
            (
                M::POST,
                format!("/{id}/versions/1/publish"),
                Some(json!({})),
            ),
            (M::POST, format!("/{id}/versions/1/reject"), None),
            (M::DELETE, format!("/{id}"), None),
        ] {
            let answer = harness_call(addr, method, &path, bearer, body).await;
            assert_eq!(answer, (403, lacking("harness:publish")), "{path}");
        }
    }
    let publish = |version: u32, body: Value| {
        let (path, bearer) = (
            format!("/{id}/versions/{version}/publish"),
            publishes.clone(),
        );
        async move { harness_call(addr, M::POST, &path, &bearer, Some(body)).await }
    };
    let (status, published) = publish(1, json!({})).await;
    assert_eq!(status, 200, "{published}");
    assert_eq!(published["version"]["state"], "published");
    assert_eq!(published["version"]["decided_by"], token(publisher, None));
    assert_eq!(published["entry"]["published"]["version"], 1);
    assert_eq!(published["entry"]["drafts"], json!([]));

    // two drafts on version 1: the second to be published is stale, and told what is published
    let path = format!("/{id}/versions");
    for text in ["Shorter.\n", "Imperative.\n"] {
        let body = json!({ "base": 1, "files": commits(text) });
        let (status, drafted) = harness_call(addr, M::POST, &path, &writes, Some(body)).await;
        assert_eq!(status, 200, "{drafted}");
        assert_eq!(drafted["version"]["base"], 1);
    }
    assert_eq!(publish(2, json!({})).await.0, 200);
    let (status, stale) = publish(3, json!({})).await;
    assert_eq!(status, 409);
    assert_eq!(stale["published"], 2);
    assert!(
        stale["error"]
            .as_str()
            .unwrap()
            .contains("version 2 is published now"),
        "{stale}"
    );
    assert_eq!(stale.get("removed_at"), None, "{stale}");
    assert_eq!(publish(3, json!({ "over": 1 })).await.0, 409);
    let (status, over) = publish(3, json!({ "over": 2 })).await;
    assert_eq!(status, 200, "{over}");
    // a version that is no draft: 409 too, with no version to publish over
    let (status, twice) = publish(3, json!({})).await;
    assert_eq!(status, 409);
    assert_eq!(twice.get("published"), None, "{twice}");
    assert_eq!(publish(3, json!({ "after": 2 })).await.0, 422);

    // an entry in full: the published version's files, or those of the one asked for
    let (status, view) = harness_call(addr, M::GET, &format!("/{id}"), &reads, None).await;
    assert_eq!(status, 200);
    assert_eq!(view["shown"], 3);
    assert_eq!(
        view["files"],
        json!([{
            "path": "commits.md",
            "content": "Imperative.\n",
            "encoding": "text",
            "executable": false,
            "digest": crate::harness::digest(b"Imperative.\n"),
        }])
    );
    // a file may come back as it was answered, digest and all
    let body = json!({ "base": 3, "files": view["files"], "note": "sent back" });
    let (status, same) = harness_call(
        addr,
        M::POST,
        &format!("/{id}/versions"),
        &writes,
        Some(body),
    )
    .await;
    assert_eq!(status, 200, "{same}");
    let path = format!("/{id}/versions/4/withdraw");
    // a draft is its maker's to take back: not another writer's, whatever else that one may
    let (status, another) = harness_call(addr, M::POST, &path, &proposes, None).await;
    assert_eq!(status, 409, "{another}");
    assert!(
        another["error"]
            .as_str()
            .unwrap()
            .contains("another's draft"),
        "{another}"
    );
    let (status, another) = harness_call(addr, M::POST, &path, "boot", None).await;
    assert_eq!(status, 409, "{another}");
    let (status, withdrawn) = harness_call(addr, M::POST, &path, &writes, None).await;
    assert_eq!(status, 200, "{withdrawn}");
    assert_eq!(
        (
            &withdrawn["version"]["state"],
            &withdrawn["version"]["decided_by"]
        ),
        (&json!("withdrawn"), &token(writer, None))
    );
    assert_eq!(withdrawn["entry"]["drafts"], json!([]));
    assert_eq!(
        harness_call(addr, M::POST, &path, &writes, None).await.0,
        409
    );
    let (_, view) = harness_call(addr, M::GET, &format!("/{id}"), &reads, None).await;
    let states: Vec<&str> = view["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["withdrawn", "published", "replaced", "replaced"]);
    // what happened to it, the newest first: the third was published over another than it was
    // made from
    let log = view["log"].as_array().unwrap();
    let happened: Vec<(&str, i64)> = log
        .iter()
        .map(|e| (e["what"].as_str().unwrap(), e["version"].as_i64().unwrap()))
        .collect();
    assert_eq!(
        happened,
        [
            ("withdrawn", 4),
            ("draft", 4),
            ("published", 3),
            ("published", 2),
            ("draft", 3),
            ("draft", 2),
            ("published", 1),
            ("made", 1)
        ]
    );
    assert_eq!(
        log[2],
        json!({
            "at": log[2]["at"], "what": "published", "version": 3, "from": null,
            "replaced": 2, "over": true, "back": false, "found": null,
            "by": token(publisher, None),
        })
    );
    assert_eq!(
        (&log[3]["replaced"], &log[3]["over"]),
        (&json!(1), &json!(false))
    );

    // who it was by name: for a key that reads the devices, and for none that does not
    let labels = |answer: &Value| -> (bool, bool) {
        let text = answer.to_string();
        (text.contains("\"Writes\""), text.contains("\"Publishes\""))
    };
    assert_eq!(labels(&view), (false, false));
    let (_, list) = harness_call(addr, M::GET, "", &reads, None).await;
    assert_eq!(labels(&list), (false, false));
    assert_eq!(
        list["entries"][0]["published"]["decided_by"],
        token(publisher, None)
    );
    let (status, named) = harness_call(addr, M::GET, &format!("/{id}"), &names, None).await;
    assert_eq!(status, 200);
    assert_eq!(labels(&named), (true, true));
    assert_eq!(named["log"][0]["by"], token(writer, Some("Writes")));
    assert_eq!(
        named["entry"]["published"]["decided_by"],
        token(publisher, Some("Publishes"))
    );
    assert_eq!(
        named["versions"][0]["origin"],
        token(writer, Some("Writes"))
    );
    let (_, list) = harness_call(addr, M::GET, "", &names, None).await;
    assert_eq!(labels(&list), (true, true));
    // but for the labels, both are answered the same
    let mut hidden = named.clone();
    for pointer in [
        "/entry/published",
        "/versions/0",
        "/versions/1",
        "/versions/2",
        "/versions/3",
    ] {
        for who in ["origin", "decided_by"] {
            hidden.pointer_mut(pointer).unwrap()[who]["detail"] = Value::Null;
        }
    }
    for event in hidden["log"].as_array_mut().unwrap() {
        event["by"]["detail"] = Value::Null;
    }
    assert_eq!(hidden, view);
    let first = format!("/{id}?version=1");
    let (_, view) = harness_call(addr, M::GET, &first, &reads, None).await;
    assert_eq!(view["files"][0]["content"], "Write them short.\n");

    // an earlier version back as a draft, and turned down
    let path = format!("/{id}/versions/1/restore");
    let (status, restored) = harness_call(addr, M::POST, &path, &writes, None).await;
    assert_eq!(status, 200, "{restored}");
    let version = &restored["version"];
    assert_eq!(
        (&version["version"], &version["base"], &version["note"]),
        (&json!(5), &json!(3), &json!("restored from version 1"))
    );
    // with a note of its caller's, when the body has one
    let body = json!({ "note": "as it first was" });
    let (status, noted) = harness_call(addr, M::POST, &path, &writes, Some(body)).await;
    assert_eq!(status, 200, "{noted}");
    assert_eq!(
        (&noted["version"]["version"], &noted["version"]["note"]),
        (&json!(6), &json!("as it first was"))
    );
    let body = json!({ "notes": "x" });
    assert_eq!(
        harness_call(addr, M::POST, &path, &writes, Some(body))
            .await
            .0,
        422
    );
    let body = json!({ "note": "two\nlines" });
    assert_eq!(
        harness_call(addr, M::POST, &path, &writes, Some(body))
            .await
            .0,
        422
    );
    let path = format!("/{id}/versions/5/reject");
    let (status, rejected) = harness_call(addr, M::POST, &path, &publishes, None).await;
    assert_eq!(status, 200, "{rejected}");
    assert_eq!(rejected["version"]["state"], "rejected");
    assert_eq!(
        harness_call(addr, M::POST, &path, &publishes, None).await.0,
        409
    );

    // what is not there, and what breaks a rule
    for (method, path, body) in [
        (M::GET, "/999".to_owned(), None),
        (M::GET, format!("/{id}?version=9"), None),
        (
            M::POST,
            format!("/{id}/versions/9/publish"),
            Some(json!({})),
        ),
        (M::POST, "/999/versions/1/reject".to_owned(), None),
        (M::DELETE, "/999".to_owned(), None),
    ] {
        let bearer = if method == M::GET { &reads } else { &publishes };
        let (status, answer) = harness_call(addr, method, &path, bearer, body).await;
        assert_eq!(status, 404, "{path}: {answer}");
    }
    let skill = |name: &str, files: Value| json!({ "kind": "skill", "scope": { "at": "everywhere" }, "name": name, "files": files });
    let skill_file = |text: &str| json!({ "path": "SKILL.md", "content": text });
    for (body, why) in [
        (
            skill("Release", json!([skill_file("# Release\n")])),
            "is no name",
        ),
        (skill("release", json!([])), "at least one file"),
        (
            skill("release", json!([skill_file("---\nname: other\n---\n")])),
            "`name:`",
        ),
        (
            skill(
                "release",
                json!([
                    skill_file("# Release\n"),
                    { "path": "logo.png", "content": "not base64!", "encoding": "base64" },
                ]),
            ),
            "is not base64",
        ),
    ] {
        let (status, answer) = harness_call(addr, M::POST, "", &writes, Some(body)).await;
        assert_eq!(status, 422, "{answer}");
        assert!(answer["error"].as_str().unwrap().contains(why), "{answer}");
    }
    let mut unknown = skill("release", json!([skill_file("# Release\n")]));
    unknown["origin"] = json!({ "kind": "builtin", "detail": "" });
    assert_eq!(
        harness_call(addr, M::POST, "", &writes, Some(unknown))
            .await
            .0,
        422
    );
    // a workspace the hub does not have
    let mut elsewhere = skill("release", json!([skill_file("# Release\n")]));
    elsewhere["scope"] = json!({ "at": "workspace", "workspace": "acme" });
    let answer = harness_call(addr, M::POST, "", &writes, Some(elsewhere)).await;
    assert_eq!(
        answer,
        (400, json!({ "error": "unknown workspace \"acme\"" }))
    );

    // a skill is taken with what is worth a word; its files may be bytes, past a body's 2 MiB
    let piece = {
        use base64::{Engine, engine::general_purpose::STANDARD};
        STANDARD.encode(vec![0xffu8; crate::harness::MAX_FILE_BYTES])
    };
    let binary = |n: usize| -> Value {
        let mut files = vec![skill_file("# Release\n\n1. Tag.\n")];
        files.extend((0..n).map(|i| {
            json!({
                "path": format!("assets/{i}.bin"),
                "content": piece,
                "encoding": "base64",
                "executable": i == 0,
            })
        }));
        Value::Array(files)
    };
    assert!(piece.len() * 3 > 2 * 1024 * 1024);
    let (status, taken) = harness_call(
        addr,
        M::POST,
        "",
        &writes,
        Some(skill("release", binary(3))),
    )
    .await;
    assert_eq!(status, 200, "{}", taken["error"]);
    let warnings = taken["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].as_str().unwrap().contains("no `description:`"));
    assert_eq!(taken["version"]["files"], 4);
    let release = taken["entry"]["id"].as_i64().unwrap();
    let (_, view) = harness_call(addr, M::GET, &format!("/{release}"), &reads, None).await;
    let file = &view["files"][1];
    assert_eq!(
        (&file["path"], &file["encoding"], &file["executable"]),
        (&json!("assets/0.bin"), &json!("base64"), &json!(true))
    );
    assert_eq!(file["content"].as_str().unwrap(), piece);
    // more than a version may weigh
    let (status, heavy) =
        harness_call(addr, M::POST, "", &writes, Some(skill("heavy", binary(4)))).await;
    assert_eq!(status, 422, "{}", heavy["error"]);

    // removed, with the sixth version still waiting: its history is read, and the list has it
    // for as long as a draft waits
    let path = format!("/{id}");
    let (status, removed) = harness_call(addr, M::DELETE, &path, &publishes, None).await;
    assert_eq!(status, 200, "{removed}");
    assert_eq!(removed["removed_by"], token(publisher, None));
    assert_eq!(
        harness_call(addr, M::DELETE, &path, &publishes, None)
            .await
            .0,
        409
    );
    let names = |list: &Value| -> Vec<String> {
        list["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let (_, list) = harness_call(addr, M::GET, "", &reads, None).await;
    assert_eq!(names(&list), ["commits", "release"]);
    assert_eq!(list["entries"][0]["removed_at"], removed["removed_at"]);
    assert_eq!(harness_call(addr, M::GET, &path, &reads, None).await.0, 200);
    // the draft was made before the removal: publishing it says when that was, and goes
    // through only when told that the entry is to be back
    let (status, gone) = publish(6, json!({})).await;
    assert_eq!(status, 409);
    assert_eq!(gone["removed_at"], removed["removed_at"]);
    assert_eq!(gone.get("published"), None, "{gone}");
    assert!(
        gone["error"]
            .as_str()
            .unwrap()
            .contains("`commits` was removed on"),
        "{gone}"
    );
    assert_eq!(publish(6, json!({ "over": 3 })).await.0, 409);
    let (status, back) = publish(6, json!({ "back": true })).await;
    assert_eq!(status, 200, "{back}");
    assert_eq!(back["entry"]["removed_at"], Value::Null);
    let (_, view) = harness_call(addr, M::GET, &path, &reads, None).await;
    let log = &view["log"];
    assert_eq!(
        (&log[0]["what"], &log[0]["back"], &log[1]["what"]),
        (&json!("published"), &json!(true), &json!("removed"))
    );
    // removed again, with nothing waiting: out of the list unless asked for
    let (status, _) = harness_call(addr, M::DELETE, &path, &publishes, None).await;
    assert_eq!(status, 200);
    let (_, list) = harness_call(addr, M::GET, "", &reads, None).await;
    assert_eq!(names(&list), ["release"]);
    let (_, list) = harness_call(addr, M::GET, "?removed=1", &reads, None).await;
    assert_eq!(names(&list), ["commits", "release"]);

    // an entry keeps so many drafts waiting: one more is refused, with what to do
    let many = json!({
        "kind": "instruction",
        "scope": { "at": "everywhere" },
        "name": "many",
        "files": [{ "path": "many.md", "content": "x\n" }],
    });
    let (status, made) = harness_call(addr, M::POST, "", &writes, Some(many.clone())).await;
    assert_eq!(status, 200, "{made}");
    let path = format!("/{}/versions", made["entry"]["id"]);
    let draft = json!({ "files": many["files"] });
    for n in 1..crate::harness::MAX_DRAFTS {
        let answer = harness_call(addr, M::POST, &path, &writes, Some(draft.clone())).await;
        assert_eq!(answer.0, 200, "{n}: {}", answer.1);
    }
    let (status, full) = harness_call(addr, M::POST, &path, &writes, Some(draft)).await;
    assert_eq!(status, 409, "{full}");
    assert_eq!(
        full,
        json!({ "error": "`many` has 20 drafts waiting, and an entry keeps no more: \
            some have to be published, rejected or withdrawn first" })
    );
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_write_to_the_harness_that_the_core_cannot_be_told_of_is_answered_as_landed() {
    // NOTE: a core on a runtime that is gone: every command to it fails
    let deaf = |workspaces, store| {
        let gone = move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async { core_of(workspaces, store) })
        };
        std::thread::spawn(gone).join().unwrap()
    };
    let (addr, store, dir, hub) = hub_around("harness-deaf", deaf).await;
    let change = crate::harness::Change {
        scope: crate::harness::Scope::Everywhere,
        machines: false,
        decided: None,
    };
    assert!(hub.harness_changed(change).await.is_err());

    let new = json!({
        "kind": "instruction",
        "scope": { "at": "everywhere" },
        "name": "commits",
        "files": [{ "path": "commits.md", "content": "Write them short.\n" }],
    });
    let (status, made) = harness_call(addr, Method::POST, "", "boot", Some(new)).await;
    assert_eq!(status, 200, "{made}");
    let id = made["entry"]["id"].as_i64().unwrap();
    let path = format!("/{id}/versions/1/publish");
    let (status, published) = harness_call(addr, Method::POST, &path, "boot", None).await;
    assert_eq!(status, 200, "{published}");
    let (status, removed) =
        harness_call(addr, Method::DELETE, &format!("/{id}"), "boot", None).await;
    assert_eq!(status, 200, "{removed}");
    // each of them is in the store
    let (status, list) = harness_call(addr, Method::GET, "?removed=1", "boot", None).await;
    assert_eq!(status, 200);
    let entry = &list["entries"][0];
    assert_eq!(entry["published"]["version"], 1);
    assert_eq!(entry["removed_at"], removed["removed_at"]);
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_change_to_the_harness_is_told_to_the_streams_that_read_it_and_names_no_entry() {
    let (addr, store, dir) = hub("harness-stream").await;
    let (_, blind) = key_of(addr, "Blind", json!({ "codes": ["sessions:read"] })).await;
    let (_, reads) = key_of(
        addr,
        "Reads",
        json!({ "codes": ["sessions:read", "harness:read"] }),
    )
    .await;
    let wait = Duration::from_millis(1500);
    let streams = [blind.as_str(), reads.as_str(), "boot"].map(|bearer| {
        let bearer = bearer.to_owned();
        tokio::spawn(async move { stream_of(addr, &bearer, wait).await })
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    let post = |path: String, body: Option<Value>| async move {
        let (status, answer) = harness_call(addr, Method::POST, &path, "boot", body).await;
        assert_eq!(status, 200, "{path}: {answer}");
        answer
    };
    let files = json!([{ "path": "zqmarker.md", "content": "zqcontent\n" }]);
    let made = post(
        String::new(),
        Some(json!({
            "kind": "instruction",
            "scope": { "at": "everywhere" },
            "name": "zqmarker",
            "files": files,
            "note": "zqnote",
        })),
    )
    .await;
    // the hub's own token is named as what it is, and has no id
    assert_eq!(
        made["version"]["origin"],
        json!({ "kind": "panel", "detail": "the hub's token", "token": null })
    );
    let id = made["entry"]["id"].as_i64().unwrap();
    // NOTE: a publish with nothing to say needs no body
    post(format!("/{id}/versions/1/publish"), None).await;
    post(
        format!("/{id}/versions"),
        Some(json!({ "base": 1, "files": files })),
    )
    .await;
    post(format!("/{id}/versions/2/reject"), None).await;
    post(format!("/{id}/versions/1/restore"), None).await;
    post(format!("/{id}/versions/3/withdraw"), None).await;
    let (status, _) = harness_call(addr, Method::DELETE, &format!("/{id}"), "boot", None).await;
    assert_eq!(status, 200);
    // a refused write changes nothing, and tells nothing
    let (status, _) = harness_call(addr, Method::DELETE, &format!("/{id}"), "boot", None).await;
    assert_eq!(status, 409);

    let mut told = Vec::new();
    for stream in streams {
        let (events, ended) = stream.await.unwrap();
        assert!(!ended, "a stream ended by itself");
        let updates: Vec<Value> = events
            .into_iter()
            .filter(|(name, update)| name == "update" && update["type"] == "harness")
            .map(|(_, update)| update)
            .collect();
        told.push(updates);
    }
    assert!(told[0].is_empty(), "{:?}", told[0]);
    for updates in &told[1..] {
        // one for each write: where it applies, and nothing of the entry
        assert_eq!(updates.len(), 7, "{updates:?}");
        for update in updates {
            assert_eq!(
                update,
                &json!({ "type": "harness", "scope": { "at": "everywhere" } })
            );
        }
    }
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

/// One file of text a machine found at `path` in its Claude directory.
fn found_text(kind: crate::harness::FoundKind, path: &str, files: &[(&str, &str)]) -> Value {
    let files: Vec<Value> = files
        .iter()
        .map(|(path, content)| json!({ "path": path, "content": content }))
        .collect();
    json!({ "place": {}, "kind": kind, "path": path, "files": files })
}

/// The scopes of the harness the panels were told to read again since the
/// last look, once the core has done what it was sent.
async fn told(
    hub: &Hub,
    updates: &mut tokio::sync::broadcast::Receiver<Update>,
) -> Vec<crate::harness::Scope> {
    hub.snapshot().await.unwrap();
    let mut scopes = Vec::new();
    while let Ok(update) = updates.try_recv() {
        if let Update::Harness { scope } = update {
            scopes.push(scope);
        }
    }
    scopes
}

/// Reports `items` as the machine `desk`, the way its collector's message
/// reaches the core, and waits until the list answers `paths`.
async fn desk_found(
    addr: std::net::SocketAddr,
    hub: &Hub,
    walk: u64,
    items: Value,
    paths: &[&str],
) {
    let cmd = Cmd::HarnessFound {
        host: "desk".into(),
        walk,
        part: 0,
        last: true,
        items: serde_json::from_value(items).unwrap(),
    };
    hub.send(cmd).await.unwrap();
    for _ in 0..500 {
        let (_, list) = harness_call(addr, Method::GET, "/found", "boot", None).await;
        let found = list["found"].as_array().unwrap();
        let listed: Vec<&str> = found
            .iter()
            .map(|item| item["path"].as_str().unwrap())
            .collect();
        // NOTE: each of the test's reports gives its first item's text another length
        if listed == paths && found[0]["copies"][0]["bytes"].as_u64() == Some(walk) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the report {walk} was not kept");
}

#[tokio::test]
async fn what_the_machines_found_is_read_imported_and_published_each_by_its_code() {
    use Method as M;

    use crate::harness::FoundKind;

    let (addr, store, dir, hub) = hub_with("harness-found").await;
    let codes = |codes: &[&str]| json!({ "codes": codes });
    let (_, blind) = key_of(addr, "Blind", codes(&["sessions:read"])).await;
    let (_, reads) = key_of(addr, "Reads", codes(&["harness:read"])).await;
    let (writer, writes) = key_of(addr, "Writes", codes(&["harness:read", "harness:write"])).await;
    let (_, proposes) = key_of(addr, "Proposes", codes(&["harness:write"])).await;
    let (_, names) = key_of(addr, "Names", codes(&["harness:read", "devices:read"])).await;
    let (publisher, publishes) = key_of(
        addr,
        "Publishes",
        codes(&["harness:read", "harness:write", "harness:publish"]),
    )
    .await;
    let skill = "---\nname: release\ndescription: Cut a release.\n---\n\n# Release\n";
    let report = |walk: usize, script: &str| {
        let mut huge = found_text(FoundKind::Skill, "skills/huge", &[]);
        huge["problem"] = json!("70 files: a version has at most 64");
        huge["count"] = json!(70);
        huge["bytes"] = json!(4096);
        let mut git = found_text(
            FoundKind::File,
            "CLAUDE.md",
            &[("CLAUDE.md", &"x".repeat(walk))],
        );
        git["link"] = json!("/nix/store/abc-claude/CLAUDE.md");
        let release = [("SKILL.md", skill), ("scripts/tag.sh", script)];
        json!([
            git,
            found_text(
                FoundKind::Rule,
                "rules/git.md",
                &[("git.md", "Small commits.\n")]
            ),
            huge,
            found_text(FoundKind::Skill, "skills/release", &release),
        ])
    };
    let paths = ["CLAUDE.md", "rules/git.md", "skills/huge", "skills/release"];
    desk_found(addr, &hub, 1, report(1, "#!/bin/sh\n"), &paths).await;

    // harness:read: what was found, and one copy of it
    for bearer in [&blind, &proposes] {
        for path in ["/found", "/found/1"] {
            let answer = harness_call(addr, M::GET, path, bearer, None).await;
            assert_eq!(answer, (403, lacking("harness:read")), "{path}");
        }
    }
    let (status, list) = harness_call(addr, M::GET, "/found", &reads, None).await;
    assert_eq!(status, 200, "{list}");
    let found = list["found"].as_array().unwrap();
    let id = |path: &str| -> i64 {
        let item = found.iter().find(|item| item["path"] == path).unwrap();
        item["copies"][0]["id"].as_i64().unwrap()
    };
    let (file, git, huge, release) = (
        id("CLAUDE.md"),
        id("rules/git.md"),
        id("skills/huge"),
        id("skills/release"),
    );
    let seen_at = &found[1]["copies"][0]["seen_at"];
    assert_eq!(
        found[1],
        json!({
            "scope": "everywhere", "workspace": null, "project": null,
            "kind": "rule", "path": "rules/git.md", "name": "git",
            "copies": [{
                "id": git, "machines": ["desk"], "seen_at": seen_at, "link": null,
                "problem": null, "files": 1, "bytes": 15, "lines": 1,
                "applies": { "when": "always" }, "frontmatter": false,
                "standing": { "is": "absent" },
            }],
        })
    );
    assert_eq!(
        found[0]["name"],
        Value::Null,
        "a file has no name of its own"
    );
    assert_eq!(
        found[0]["copies"][0]["link"],
        "/nix/store/abc-claude/CLAUDE.md"
    );
    assert_eq!(
        found[2]["copies"][0]["problem"],
        "70 files: a version has at most 64"
    );
    assert_eq!(
        found[2]["copies"][0]["applies"],
        json!({ "when": "unread" })
    );
    let opens: Vec<&Value> = found
        .iter()
        .map(|item| &item["copies"][0]["frontmatter"])
        .collect();
    assert_eq!(opens, [false, false, false, true], "the skill alone");
    let (status, view) = harness_call(addr, M::GET, &format!("/found/{git}"), &reads, None).await;
    assert_eq!(status, 200, "{view}");
    assert_eq!(
        (&view["found"], &view["copy"]),
        (&found[1], &found[1]["copies"][0])
    );
    assert_eq!(
        (&view["files"], &view["warnings"]),
        (
            &json!([{
                "path": "git.md", "content": "Small commits.\n", "encoding": "text",
                "executable": false, "digest": crate::harness::digest(b"Small commits.\n"),
            }]),
            &json!([])
        )
    );
    let answer = harness_call(addr, M::GET, "/found/987654", &reads, None).await;
    assert_eq!(answer, (404, json!({ "error": "no such found item" })));

    // harness:write: an import makes drafts; with `publish` it takes harness:publish too
    let import = |bearer: &str, body: Value| {
        let bearer = bearer.to_owned();
        async move { harness_call(addr, M::POST, "/found/import", &bearer, Some(body)).await }
    };
    let everywhere = [crate::harness::Scope::Everywhere];
    let mut updates = hub.subscribe();
    let answer = import(&reads, json!({ "items": [{ "found": git }] })).await;
    assert_eq!(answer, (403, lacking("harness:write")));
    let (status, refused) = import(
        &writes,
        json!({ "items": [{ "found": git }], "publish": true }),
    )
    .await;
    assert_eq!(status, 403, "{refused}");
    assert_eq!(
        refused,
        json!({
            "message": "this key may not publish what it imports: missing harness:publish",
            "required": ["harness:write", "harness:publish"],
            "missing": ["harness:publish"],
        })
    );
    let entries = || async {
        harness_call(addr, M::GET, "?removed=1", "boot", None)
            .await
            .1
    };
    assert_eq!(
        entries().await,
        json!({ "entries": [] }),
        "a refused import makes nothing"
    );
    assert_eq!(told(&hub, &mut updates).await, [], "and tells nothing");
    let body = json!({ "items": [{ "found": git }, { "found": huge }, { "found": 987_654 }, { "found": file }] });
    let (status, done) = import(&writes, body).await;
    assert_eq!(status, 200, "{done}");
    let entry = done["results"][0]["entry"].as_i64().unwrap();
    assert_eq!(
        done,
        json!({ "results": [
            { "found": git, "entry": entry, "version": 1, "published": false },
            { "found": huge, "refused": {
                "status": 422,
                "why": "it was not read on its machine: 70 files: a version has at most 64",
            } },
            { "found": 987_654, "refused": { "status": 404, "why": "no such found item" } },
            { "found": file, "refused": {
                "status": 422,
                "why": "`CLAUDE.md` needs a name to be kept under: lower-case letters, digits, \
                    `.`, `_` and `-`",
            } },
        ] })
    );
    // the panels are told once of the scope in which something was made
    assert_eq!(told(&hub, &mut updates).await, everywhere);
    // the draft is the caller's, and says where it came from; the log says both
    let token =
        |id: i64, label: Option<&str>| json!({ "kind": "panel", "detail": label, "token": id });
    let from = json!({
        "machines": ["desk"], "scope": "everywhere", "workspace": null, "project": null,
        "kind": "rule", "path": "rules/git.md",
        "digest": crate::harness::found_digest(&[crate::harness::File::text(
            "git.md",
            "Small commits.\n",
        )]),
    });
    let (_, made) = harness_call(addr, M::GET, &format!("/{entry}"), &reads, None).await;
    let draft = &made["versions"][0];
    assert_eq!(
        (&draft["state"], &draft["base"]),
        (&json!("draft"), &Value::Null)
    );
    assert_eq!(draft["origin"], token(writer, None));
    assert_eq!(draft["note"], "imported from desk: rules/git.md");
    assert_eq!(draft["found"], from);
    assert_eq!(
        made["log"],
        json!([{
            "at": made["log"][0]["at"], "what": "made", "version": 1, "from": null,
            "replaced": null, "over": false, "back": false, "found": from,
            "by": token(writer, None),
        }])
    );
    // who it was by name: only for a key that reads the devices
    let (_, named) = harness_call(addr, M::GET, &format!("/{entry}"), &names, None).await;
    assert_eq!(named["log"][0]["by"], token(writer, Some("Writes")));
    assert_eq!(named["log"][0]["found"], from);
    // it waits now: a second import makes no second draft
    let (_, list) = harness_call(addr, M::GET, "/found", &reads, None).await;
    assert_eq!(
        list["found"][1]["copies"][0]["standing"],
        json!({ "is": "waiting", "entry": entry, "name": "git", "version": 1 })
    );
    let (_, again) = import(&writes, json!({ "items": [{ "found": git }] })).await;
    assert_eq!(again["results"][0]["refused"]["status"], 409, "{again}");
    assert_eq!(again["results"][0].get("entry"), None, "{again}");
    assert_eq!(
        told(&hub, &mut updates).await,
        [],
        "an import that made nothing tells nothing"
    );

    // with both codes: made and published in one request, two deeds of the one token
    let body = json!({ "items": [{ "found": release }], "publish": true, "note": "the desk's" });
    let (status, done) = import(&publishes, body).await;
    assert_eq!(status, 200, "{done}");
    let skill_entry = done["results"][0]["entry"].as_i64().unwrap();
    assert_eq!(
        done["results"],
        json!([{ "found": release, "entry": skill_entry, "version": 1, "published": true }])
    );
    let (_, shown) = harness_call(addr, M::GET, &format!("/{skill_entry}"), &reads, None).await;
    assert_eq!(shown["entry"]["kind"], "skill");
    assert_eq!(shown["entry"]["published"]["note"], "the desk's");
    let deeds: Vec<(&Value, &Value)> = shown["log"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| (&event["what"], &event["by"]))
        .collect();
    let by = token(publisher, None);
    assert_eq!(deeds, [(&json!("published"), &by), (&json!("made"), &by)]);
    assert_eq!(told(&hub, &mut updates).await, everywhere);

    // the disk moves on: published at once only over the version the caller saw
    desk_found(addr, &hub, 2, report(2, "#!/bin/sh\nset -e\n"), &paths).await;
    let (_, list) = harness_call(addr, M::GET, "/found", &reads, None).await;
    let changed = &list["found"][3]["copies"][0];
    assert_eq!(
        changed["standing"],
        json!({ "is": "differs", "entry": skill_entry, "name": "release", "version": 1 })
    );
    let changed = changed["id"].as_i64().unwrap();
    assert_ne!(changed, release, "another content is another copy");
    let gone = harness_call(addr, M::GET, &format!("/found/{release}"), &reads, None).await;
    assert_eq!(gone.0, 404, "the copy no machine has any more");
    let (_, unseen) = import(
        &publishes,
        json!({ "items": [{ "found": changed }], "publish": true }),
    )
    .await;
    assert_eq!(
        unseen["results"][0]["refused"],
        json!({
            "status": 409, "published": 1,
            "why": "version 1 of `release` is published: name it as `over` to replace it",
        })
    );
    assert_eq!(unseen["results"][0].get("entry"), None, "{unseen}");
    let body = json!({ "items": [{ "found": changed, "over": 1 }], "publish": true });
    let (_, over) = import(&publishes, body).await;
    assert_eq!(
        over["results"],
        json!([{ "found": changed, "entry": skill_entry, "version": 2, "published": true }])
    );

    // a body with a field of its own, and more items than a machine reports, are refused
    let (status, _) = import(&writes, json!({ "items": [], "force": true })).await;
    assert_eq!(status, 422);
    let many: Vec<Value> = (0..401).map(|n| json!({ "found": n })).collect();
    let (status, refused) = import(&writes, json!({ "items": many })).await;
    assert_eq!(status, 422, "{refused}");
    drop((store, hub));
    let _ = std::fs::remove_dir_all(&dir);
}
