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
    let dir = std::env::temp_dir().join(format!("ccdash-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    let workspaces = Workspaces::configured(&[]);
    let hub = Hub::spawn(
        "hub".into(),
        "http://hub".into(),
        workspaces.clone(),
        store.clone(),
        None,
        0,
        None,
        BTreeMap::new(),
        false,
    );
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
