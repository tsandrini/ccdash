use super::*;
use crate::push;

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn.execute_batch(push::SCHEMA).unwrap();
    conn
}

#[test]
fn labels_are_trimmed_and_bounded() {
    assert_eq!(label("  Phone "), Some("Phone".into()));
    assert_eq!(label(" \n"), None);
    assert_eq!(label(&"x".repeat(100)).unwrap().chars().count(), MAX_LABEL);
}

#[test]
fn tokens_are_minted_claimed_expired_and_revoked() {
    let conn = db();
    let (token, secret) = mint(&conn, "Phone", &Grant::OWNER, 1_000).unwrap();
    assert_eq!(secret.len(), 43);
    assert_eq!(
        (token.kind, token.preset, token.grant()),
        (TokenKind::Device, Some(Preset::Owner), Grant::OWNER)
    );
    assert_eq!(token.expires_at, Some(1_000 + PAIRING_MS));
    assert!(
        !conn
            .query_row("SELECT token_hash FROM ui_tokens", [], |r| r
                .get::<_, String>(0))
            .unwrap()
            .contains(&secret)
    );
    assert_eq!(lookup(&conn, "wrong", 2_000).unwrap(), None);
    assert_eq!(lookup(&conn, &secret, 2_000).unwrap().unwrap().id, token.id);
    // an unclaimed link dies after the hour
    assert_eq!(lookup(&conn, &secret, 1_000 + PAIRING_MS).unwrap(), None);
    assert!(list(&conn, 1_000 + PAIRING_MS).unwrap().is_empty());
    // a claimed one lives on
    touch(&conn, token.id, Some("Firefox"), 2_000).unwrap();
    let seen = lookup(&conn, &secret, 1_000 + 2 * PAIRING_MS)
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            seen.expires_at,
            seen.last_seen_at,
            seen.user_agent.as_deref()
        ),
        (None, Some(2_000), Some("Firefox"))
    );
    let renamed = relabel(&conn, token.id, "Pixel", 3_000).unwrap().unwrap();
    assert_eq!(renamed.label, "Pixel");
    assert_eq!(relabel(&conn, 99, "x", 3_000).unwrap(), None);

    // revoking drops the device's push subscriptions, no one else's
    push::subscribe(&conn, &sub("https://p/1"), None, Some(token.id), 3_000).unwrap();
    push::subscribe(&conn, &sub("https://p/2"), None, None, 3_000).unwrap();
    assert_eq!(revoke(&conn, token.id, 4_000).unwrap(), Some(1));
    assert_eq!(revoke(&conn, token.id, 4_000).unwrap(), None);
    assert_eq!(lookup(&conn, &secret, 4_000).unwrap(), None);
    assert!(list(&conn, 4_000).unwrap().is_empty());
    let left = push::subscriptions(&conn).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].endpoint, "https://p/2");

    // the revoked row and a dead link go after a week
    mint(&conn, "Never opened", &Grant::OWNER, 5_000).unwrap();
    let (kept, secret) = mint(&conn, "Kept", &Grant::OWNER, 5_000).unwrap();
    touch(&conn, kept.id, None, 5_500).unwrap();
    prune(&conn, 5_000 + PAIRING_MS).unwrap();
    assert_eq!(count(&conn), 3);
    prune(&conn, 5_001 + PAIRING_MS + KEEP_DEAD_MS).unwrap();
    assert_eq!(count(&conn), 1);
    assert!(lookup(&conn, &secret, 6_000).unwrap().is_some());
}

fn count(conn: &Connection) -> i64 {
    conn.query_row("SELECT count(*) FROM ui_tokens", [], |r| r.get(0))
        .unwrap()
}

fn sub(endpoint: &str) -> push::Subscribe {
    push::Subscribe {
        endpoint: endpoint.into(),
        keys: push::SubscribeKeys {
            p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".into(),
            auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
        },
        desk: None,
    }
}

#[test]
fn a_key_is_shown_once_kept_as_a_hash_and_lives_until_its_expiry() {
    let conn = db();
    let grant = Grant::Preset(Preset::ReadOnly);
    let (key, secret) = mint_key(&conn, "dev panel", &grant, Some(10_000), 1_000).unwrap();
    assert!(secret.starts_with(KEY_PREFIX) && secret.len() == KEY_PREFIX.len() + 43);
    assert_eq!(
        (key.kind, key.preset, key.expires_at),
        (TokenKind::Key, Some(Preset::ReadOnly), Some(10_000))
    );
    assert_eq!(key.codes, Preset::ReadOnly.codes());
    assert!(!key.unclaimed());
    // only the hash is kept: nothing in the row holds the secret or its random part
    let random = secret.strip_prefix(KEY_PREFIX).unwrap();
    let kept: String = conn
        .query_row(
            "SELECT group_concat(quote(token_hash) || quote(label) || quote(preset)
                    || quote(permissions) || quote(user_agent), ' ') FROM ui_tokens",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(kept.contains(&hash(&secret)));
    assert!(!kept.contains(&secret) && !kept.contains(random));
    assert_eq!(lookup(&conn, random, 2_000).unwrap(), None);

    // a use does not lift a key's expiry, as it lifts a pairing link's
    assert_eq!(lookup(&conn, &secret, 2_000).unwrap().unwrap().id, key.id);
    touch(&conn, key.id, Some("node"), 2_000).unwrap();
    let used = lookup(&conn, &secret, 9_999).unwrap().unwrap();
    assert_eq!(
        (used.expires_at, used.last_seen_at),
        (Some(10_000), Some(2_000))
    );
    assert_eq!(list(&conn, 9_999).unwrap().len(), 1);
    assert_eq!(lookup(&conn, &secret, 10_000).unwrap(), None);
    // it no longer works, and is still listed: as ended
    assert!(list(&conn, 10_000).unwrap()[0].ended);

    // expired, its push subscriptions go at the next pass; the row a week later
    push::subscribe(&conn, &sub("https://p/key"), None, Some(key.id), 3_000).unwrap();
    prune(&conn, 9_999).unwrap();
    assert_eq!(push::subscriptions(&conn).unwrap().len(), 1);
    prune(&conn, 10_000).unwrap();
    assert!(push::subscriptions(&conn).unwrap().is_empty());
    assert_eq!(count(&conn), 1);
    prune(&conn, 10_001 + KEEP_DEAD_MS).unwrap();
    assert_eq!(count(&conn), 0);

    // without an expiry it lives until it is revoked
    let (forever, secret) = mint_key(&conn, "ci", &Grant::OWNER, None, 1_000).unwrap();
    assert_eq!(forever.expires_at, None);
    touch(&conn, forever.id, None, 2_000).unwrap();
    assert!(lookup(&conn, &secret, i64::MAX).unwrap().is_some());
    assert_eq!(revoke(&conn, forever.id, 3_000).unwrap(), Some(0));
    assert_eq!(lookup(&conn, &secret, 3_000).unwrap(), None);
}

#[test]
fn the_list_keeps_an_ended_key_and_drops_a_dead_link() {
    let conn = db();
    let reads = Grant::Preset(Preset::ReadOnly);
    let (key, secret) = mint_key(&conn, "ci", &reads, Some(10_000), 1_000).unwrap();
    let (forever, _) = mint_key(&conn, "cron", &reads, None, 1_000).unwrap();
    let (link, _) = mint(&conn, "Phone", &Grant::OWNER, 1_000).unwrap();
    let (paired, _) = mint(&conn, "Tablet", &Grant::OWNER, 1_000).unwrap();
    touch(&conn, paired.id, None, 2_000).unwrap();
    let listed = |now: i64| -> Vec<(i64, bool)> {
        list(&conn, now)
            .unwrap()
            .iter()
            .map(|t| (t.id, t.ended))
            .collect()
    };

    // before its end the key works, and the link waits to be opened
    let all = [key.id, forever.id, link.id, paired.id];
    assert_eq!(listed(9_999), all.map(|id| (id, false)));
    // at its end the key stays, marked; nothing else is
    assert_eq!(
        listed(10_000),
        [
            (key.id, true),
            (forever.id, false),
            (link.id, false),
            (paired.id, false)
        ]
    );
    assert_eq!(lookup(&conn, &secret, 10_000).unwrap(), None);
    // only the list marks it: the row itself is the key as it was made
    assert!(!kept(&conn, key.id).unwrap().unwrap().ended);
    // a link past its hour is not listed, though its row is kept as long
    let later = 1_000 + PAIRING_MS;
    assert_eq!(
        listed(later),
        [(key.id, true), (forever.id, false), (paired.id, false)]
    );
    assert!(kept(&conn, link.id).unwrap().is_some());

    // renewed, it is listed as working again
    renew(&conn, key.id, Some(later + 5_000)).unwrap().unwrap();
    assert_eq!(listed(later)[0], (key.id, false));
    assert_eq!(listed(later + 5_000)[0], (key.id, true));
    // an ended key is revoked as any other, and then gone from the list
    assert_eq!(revoke(&conn, key.id, later + 6_000).unwrap(), Some(0));
    assert_eq!(
        listed(later + 6_000),
        [(forever.id, false), (paired.id, false)]
    );

    // listed until its row goes, a week after its end
    let (old, _) = mint_key(&conn, "old", &reads, Some(20_000), 1_000).unwrap();
    prune(&conn, 20_000 + KEEP_DEAD_MS).unwrap();
    assert!(listed(20_000 + KEEP_DEAD_MS).contains(&(old.id, true)));
    prune(&conn, 20_001 + KEEP_DEAD_MS).unwrap();
    assert!(!listed(20_001 + KEEP_DEAD_MS).iter().any(|t| t.0 == old.id));
}

#[test]
fn a_grant_is_kept_as_a_preset_or_as_its_own_codes() {
    use Permission::{NotesRead, SessionsRead, SessionsStop};
    let conn = db();
    let own = Grant::of([SessionsStop, SessionsRead, NotesRead]);
    let (token, _) = mint(&conn, "Tablet", &own, 1_000).unwrap();
    assert_eq!(token.preset, None);
    assert_eq!(token.codes, [SessionsRead, SessionsStop, NotesRead]);
    assert_eq!(token.grant(), own);
    let (preset, permissions): (Option<String>, Option<String>) = conn
        .query_row(
            "SELECT preset, permissions FROM ui_tokens WHERE id = ?1",
            [token.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(preset, None);
    assert_eq!(
        permissions.as_deref(),
        Some(r#"["notes:read","sessions:read","sessions:stop"]"#)
    );

    // what this version does not know grants nothing: so a hub from before a preset
    // reads a token that has it (`observer`, to one from before there was one)
    let nothing = Grant::of([]);
    assert_eq!(stored_grant(Some("auditor"), None), nothing);
    assert_eq!(
        stored_grant(Some("observer"), None),
        Grant::Preset(Preset::Observer)
    );
    assert_eq!(stored_grant(None, None), nothing);
    assert_eq!(stored_grant(None, Some("not json")), nothing);
    assert_eq!(
        stored_grant(None, Some(r#"["sessions:read","sessions:fly"]"#)),
        Grant::of([SessionsRead])
    );
    assert_eq!(
        stored_grant(Some("read-only"), Some(r#"["sessions:stop"]"#)),
        Grant::Preset(Preset::ReadOnly)
    );
}

#[test]
fn a_grant_is_changed_and_a_key_renewed() {
    let conn = db();
    let reads = Grant::Preset(Preset::ReadOnly);
    let (key, secret) = mint_key(&conn, "ci", &reads, Some(10_000), 1_000).unwrap();

    // another grant holds from the next lookup on, a preset or a set of its own
    let own = Grant::of([Permission::SessionsRead]);
    let changed = regrant(&conn, key.id, &own, 2_000).unwrap().unwrap();
    assert_eq!((changed.preset, changed.grant()), (None, own.clone()));
    assert_eq!(lookup(&conn, &secret, 2_000).unwrap().unwrap().grant(), own);
    let back = regrant(&conn, key.id, &Grant::OWNER, 2_000)
        .unwrap()
        .unwrap();
    assert_eq!(back.preset, Some(Preset::Owner));
    let permissions: Option<String> = conn
        .query_row("SELECT permissions FROM ui_tokens", [], |r| r.get(0))
        .unwrap();
    assert_eq!(permissions, None);
    // neither a key past its expiry nor a token that is none
    assert_eq!(regrant(&conn, key.id, &own, 10_000).unwrap(), None);
    assert_eq!(regrant(&conn, 99, &own, 2_000).unwrap(), None);

    // renewed: an expired key works again, with a new expiry or none
    assert_eq!(lookup(&conn, &secret, 10_000).unwrap(), None);
    assert!(!kept(&conn, key.id).unwrap().unwrap().live(10_000));
    let renewed = renew(&conn, key.id, Some(20_000)).unwrap().unwrap();
    assert_eq!(renewed.expires_at, Some(20_000));
    assert!(renewed.live(10_000));
    assert!(lookup(&conn, &secret, 10_000).unwrap().is_some());
    let forever = renew(&conn, key.id, None).unwrap().unwrap();
    assert_eq!(forever.expires_at, None);

    // a device's expiry is its pairing hour: not renewed
    let (device, _) = mint(&conn, "Phone", &Grant::OWNER, 1_000).unwrap();
    assert_eq!(renew(&conn, device.id, Some(20_000)).unwrap(), None);
    assert_eq!(
        get(&conn, device.id).unwrap().unwrap().expires_at,
        Some(1_000 + PAIRING_MS)
    );
    // a revoked key stays revoked
    revoke(&conn, key.id, 3_000).unwrap();
    assert_eq!(renew(&conn, key.id, Some(20_000)).unwrap(), None);
    assert_eq!(kept(&conn, key.id).unwrap(), None);
    assert_eq!(lookup(&conn, &secret, 3_000).unwrap(), None);
}

#[test]
fn a_token_sees_every_workspace_or_those_it_is_limited_to() {
    let conn = db();
    let names = |list: &[&str]| -> Vec<String> { list.iter().map(|n| (*n).to_owned()).collect() };
    let (all, _) = mint(&conn, "Phone", &Grant::OWNER, 1_000).unwrap();
    assert_eq!(all.workspaces, None);
    let held = names(&["work", "home", "work"]);
    let terms = Terms {
        grant: &Grant::Preset(Preset::ReadOnly),
        workspaces: Some(&held),
    };
    let (tablet, _) = mint(&conn, "Tablet", terms, 1_000).unwrap();
    assert_eq!(tablet.workspaces, Some(names(&["home", "work"])));
    assert_eq!(tablet.preset, Some(Preset::ReadOnly));
    let (key, secret) = mint_key(&conn, "Key", terms, None, 1_000).unwrap();
    assert_eq!(
        lookup(&conn, &secret, 2_000).unwrap().unwrap().workspaces,
        Some(names(&["home", "work"]))
    );
    assert!(!key.sees_more, "only the list says so");

    // narrowed, then lifted; the grant stays
    let one = limit(&conn, key.id, Some(&names(&["home"])), 2_000)
        .unwrap()
        .unwrap();
    assert_eq!(
        (one.workspaces.clone(), one.preset),
        (Some(names(&["home"])), Some(Preset::ReadOnly))
    );
    let lifted = limit(&conn, key.id, None, 2_000).unwrap().unwrap();
    assert_eq!(lifted.workspaces, None);
    assert_eq!(list(&conn, 2_000).unwrap()[1].workspaces, tablet.workspaces);

    // a revoked token is not limited again, nor one that is none
    revoke(&conn, key.id, 3_000).unwrap();
    assert_eq!(limit(&conn, key.id, Some(&held), 4_000).unwrap(), None);
    assert_eq!(limit(&conn, 99, None, 4_000).unwrap(), None);

    // NOTE: what is no list of names shows nothing, never everything
    for odd in ["nonsense", "{}", "[1]", "\"home\"", ""] {
        conn.execute(
            "UPDATE ui_tokens SET workspaces = ?2 WHERE id = ?1",
            params![tablet.id, odd],
        )
        .unwrap();
        let read = get(&conn, tablet.id).unwrap().unwrap();
        assert_eq!(read.workspaces, Some(Vec::new()), "{odd}");
    }
}

#[test]
fn tokens_from_before_there_were_permissions_are_an_owner_s_devices() {
    let dir = std::env::temp_dir().join(format!("ccdash-tokens-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("old.db");
    {
        // the table as it was, with a paired device and a link not yet opened
        let old = Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE ui_tokens (
                    id INTEGER PRIMARY KEY,
                    token_hash TEXT NOT NULL UNIQUE,
                    label TEXT NOT NULL,
                    user_agent TEXT,
                    created_at INTEGER NOT NULL,
                    last_seen_at INTEGER,
                    expires_at INTEGER,
                    revoked_at INTEGER,
                    show_private INTEGER,
                    reveal_until INTEGER
                );",
        )
        .unwrap();
        old.execute(
            "INSERT INTO ui_tokens (token_hash, label, created_at, last_seen_at, show_private)
                    VALUES (?1, 'Phone', 1000, 2000, 1)",
            [hash("paired")],
        )
        .unwrap();
        old.execute(
            "INSERT INTO ui_tokens (token_hash, label, created_at, expires_at)
                    VALUES (?1, 'Tablet', 1000, ?2)",
            params![hash("waiting"), 1_000 + PAIRING_MS],
        )
        .unwrap();
    }
    let conn = crate::store::open_writer(&path).unwrap();
    for secret in ["paired", "waiting"] {
        let token = lookup(&conn, secret, 2_000).unwrap().unwrap();
        assert_eq!(
            (token.kind, token.preset, token.grant()),
            (TokenKind::Device, Some(Preset::Owner), Grant::OWNER),
            "{secret}"
        );
        assert_eq!(token.codes, Permission::ALL);
        assert_eq!(token.workspaces, None, "{secret} sees every workspace");
    }
    assert!(
        lookup(&conn, "paired", 2_000)
            .unwrap()
            .unwrap()
            .show_private
    );
    // the link is still a pairing link: its first use claims it
    let waiting = lookup(&conn, "waiting", 2_000).unwrap().unwrap();
    assert!(waiting.unclaimed());
    touch(&conn, waiting.id, None, 2_000).unwrap();
    assert_eq!(get(&conn, waiting.id).unwrap().unwrap().expires_at, None);
    // a row an older hub writes into the newer table is an owner's device too
    conn.execute(
        "INSERT INTO ui_tokens (token_hash, label, created_at) VALUES (?1, 'Old hub', 3000)",
        [hash("rolled-back")],
    )
    .unwrap();
    let rolled = lookup(&conn, "rolled-back", 4_000).unwrap().unwrap();
    assert_eq!(
        (rolled.kind, rolled.grant()),
        (TokenKind::Device, Grant::OWNER)
    );
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}
