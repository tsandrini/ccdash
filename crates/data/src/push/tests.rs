use super::*;
use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};

/// RFC 8291 appendix A, from the shared secret on.
#[test]
fn matches_the_rfc_8291_example() {
    let ua_public = decode(
        "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
    )
    .unwrap();
    let as_public = decode(
        "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
    )
    .unwrap();
    let auth = decode("BTBZMqHH6r4Tts7J_aSIgg").unwrap();
    let salt: [u8; 16] = decode("DGv6ra1nlYgDCS1FRnbzlw")
        .unwrap()
        .try_into()
        .unwrap();
    let shared = decode("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs").unwrap();
    let body = encrypt_with(
        &shared,
        &salt,
        &as_public,
        &ua_public,
        &auth,
        b"When I grow up, I want to be a watermelon",
    )
    .unwrap();
    assert_eq!(
        B64.encode(&body),
        "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
    );
}

/// Encrypts for a fresh browser-side key and decrypts as the browser
/// would, so the ECDH half of [`encrypt`] is covered too.
#[test]
fn round_trips_with_an_ephemeral_recipient() {
    let rng = SystemRandom::new();
    let ua_private = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).unwrap();
    let ua_public = ua_private.compute_public_key().unwrap();
    let mut auth = [0u8; 16];
    rng.fill(&mut auth).unwrap();
    let body = encrypt(ua_public.as_ref(), &auth, b"{\"type\":\"show\"}", &rng).unwrap();

    let (header, record) = body.split_at(21 + 65);
    let salt: [u8; 16] = header[..16].try_into().unwrap();
    assert_eq!(&header[16..20], &RECORD_SIZE.to_be_bytes());
    assert_eq!(header[20], 65);
    let as_public = &header[21..];
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, as_public);
    let shared = agreement::agree_ephemeral(ua_private, &peer, |s| s.to_vec()).unwrap();
    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(ua_public.as_ref());
    key_info.extend_from_slice(as_public);
    let ikm = expand(
        &hkdf::Salt::new(hkdf::HKDF_SHA256, &auth).extract(&shared),
        &key_info,
        32,
    )
    .unwrap();
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, &salt).extract(&ikm);
    let cek = expand(&prk, b"Content-Encoding: aes128gcm\0", 16).unwrap();
    let nonce = expand(&prk, b"Content-Encoding: nonce\0", 12).unwrap();
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek).unwrap());
    let mut record = record.to_vec();
    let plain = key
        .open_in_place(
            aead::Nonce::try_assume_unique_for_key(&nonce).unwrap(),
            aead::Aad::empty(),
            &mut record,
        )
        .unwrap();
    assert_eq!(plain, b"{\"type\":\"show\"}\x02");

    let big = vec![b'x'; MAX_PLAINTEXT + 1];
    assert!(encrypt(ua_public.as_ref(), &auth, &big, &rng).is_err());
}

#[test]
fn vapid_tokens_verify_with_the_public_key() {
    let dir = std::env::temp_dir().join(format!("ccdash-push-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vapid.p8");
    let keys = Keys::load_or_create(&path).unwrap();
    let again = Keys::load_or_create(&path).unwrap();
    assert_eq!(keys.public_key(), again.public_key());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert_eq!(decode(&keys.public_key()).unwrap().len(), 65);

    let header = keys
        .authorization(
            "https://push.example.org/send/abc?x=1",
            "mailto:me@example.org",
            1_700_000_000,
        )
        .unwrap();
    let (t, k) = header
        .strip_prefix("vapid t=")
        .unwrap()
        .split_once(", k=")
        .unwrap();
    assert_eq!(k, keys.public_key());
    let [h, c, s] = t.split('.').collect::<Vec<_>>()[..] else {
        panic!("{t}")
    };
    let claims: Value = serde_json::from_slice(&decode(c).unwrap()).unwrap();
    assert_eq!(
        claims,
        json!({"aud": "https://push.example.org", "exp": 1_700_043_200, "sub": "mailto:me@example.org"})
    );
    let public = UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, decode(k).unwrap());
    public
        .verify(format!("{h}.{c}").as_bytes(), &decode(s).unwrap())
        .unwrap();
    assert!(
        keys.authorization("http://plain.example.org/x", "x", 0)
            .is_err()
    );
    assert_eq!(
        origin("http://127.0.0.1:7870/push/1").unwrap(),
        "http://127.0.0.1:7870"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Serves one canned status and returns the raw request.
fn capture(status: &'static str) -> (String, std::thread::JoinHandle<(String, Vec<u8>)>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/push/one", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut conn, _) = listener.accept().unwrap();
        conn.set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .unwrap();
        let mut got = Vec::new();
        let mut buf = vec![0u8; 8192];
        while let Ok(n) = conn.read(&mut buf) {
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
            let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") else {
                continue;
            };
            let head = String::from_utf8_lossy(&got[..end]).to_ascii_lowercase();
            let len = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if got.len() >= end + 4 + len {
                let body = got[end + 4..].to_vec();
                got.truncate(end);
                conn.write_all(
                    format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                        .as_bytes(),
                )
                .unwrap();
                return (String::from_utf8_lossy(&got).into_owned(), body);
            }
        }
        panic!("no request")
    });
    (url, handle)
}

#[tokio::test]
async fn sends_signed_encrypted_messages_and_drops_gone_subscriptions() {
    let dir = std::env::temp_dir().join(format!("ccdash-push-send-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    let keys = Keys::load_or_create(&dir.join("vapid.p8")).unwrap();
    let cfg = config::Push {
        subject: Some("mailto:me@example.org".into()),
        ttl_secs: 60,
        ..config::Push::default()
    };
    let (_private, private) = watch::channel(Private::default());
    let push = Push::new(
        keys,
        store.clone(),
        &cfg,
        "http://hub",
        private,
        Workspaces::configured(&[]),
    );
    let (url, server) = capture("201 Created");
    let sub = Subscribe {
        endpoint: url,
        keys: SubscribeKeys {
            p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".into(),
            auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
        },
        desk: None,
    };
    store
        .exec({
            let sub = sub.clone();
            move |conn| subscribe(conn, &sub, Some("Chrome"), None, 1).map(drop)
        })
        .await
        .unwrap()
        .unwrap();
    let payload = json!({"type": "show", "tag": "ask-1"});
    let results = push
        .send_all(&payload, true, &topic("ask-1"))
        .await
        .unwrap();
    assert_eq!(results[0].1, Outcome::Sent);
    let (head, body) = server.join().unwrap();
    assert!(head.starts_with("POST /push/one HTTP/1.1"), "{head}");
    let header = |name: &str| -> String {
        head.lines()
            .find_map(|l| {
                l.to_ascii_lowercase()
                    .strip_prefix(&format!("{name}:"))
                    .map(|_| l)
            })
            .map(|l| l.split_once(':').unwrap().1.trim().to_owned())
            .unwrap_or_default()
    };
    assert_eq!(header("content-encoding"), "aes128gcm");
    assert_eq!(header("ttl"), "60");
    assert_eq!(header("urgency"), "high");
    assert_eq!(header("topic"), topic("ask-1"));
    assert!(header("authorization").starts_with("vapid t="));
    // header, record: plaintext + delimiter + tag
    assert_eq!(body.len(), 21 + 65 + payload.to_string().len() + 1 + 16);
    assert_eq!(&body[16..20], &RECORD_SIZE.to_be_bytes());
    let listed = subscriptions(&store.reader().unwrap()).unwrap();
    assert!(listed[0].last_success_at.is_some());

    let (url, server) = capture("410 Gone");
    store
        .exec(move |conn| {
            conn.execute("UPDATE push_subscriptions SET endpoint = ?1", [url])
                .map(drop)
        })
        .await
        .unwrap()
        .unwrap();
    let results = push
        .send_all(
            &json!({"type": "close", "tag": "ask-1"}),
            false,
            &topic("ask-1"),
        )
        .await
        .unwrap();
    assert_eq!(results[0].1, Outcome::Dropped { status: 410 });
    server.join().unwrap();
    assert!(subscriptions(&store.reader().unwrap()).unwrap().is_empty());
    drop(store);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_message_goes_to_no_subscription_of_a_dead_token() {
    use crate::{permissions::Grant, tokens};
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn.execute_batch(tokens::SCHEMA).unwrap();
    let sub = |endpoint: &str| {
        Subscribe {
        endpoint: endpoint.into(),
        keys: SubscribeKeys {
            p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".into(),
            auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
        },
        desk: None,
    }
    };
    let (device, _) = tokens::mint(&conn, "Phone", &Grant::OWNER, 1_000).unwrap();
    tokens::touch(&conn, device.id, None, 1_500).unwrap();
    let (key, _) = tokens::mint_key(&conn, "Key", &Grant::OWNER, Some(5_000), 1_000).unwrap();
    subscribe(&conn, &sub("https://p/shared"), None, None, 2_000).unwrap();
    subscribe(
        &conn,
        &sub("https://p/device"),
        None,
        Some(device.id),
        2_000,
    )
    .unwrap();
    subscribe(&conn, &sub("https://p/key"), None, Some(key.id), 2_000).unwrap();
    let to = |now: i64| -> Vec<String> {
        devices(&conn, &[], &Private::default(), now)
            .unwrap()
            .into_iter()
            .map(|(s, _)| s.endpoint)
            .collect()
    };
    assert_eq!(
        to(4_999),
        ["https://p/shared", "https://p/device", "https://p/key"]
    );
    // the key's expiry passed: nothing more goes to it, the row is still listed
    assert_eq!(to(5_000), ["https://p/shared", "https://p/device"]);
    assert_eq!(subscriptions(&conn).unwrap().len(), 3);
    conn.execute(
        "UPDATE ui_tokens SET revoked_at = 6000 WHERE id = ?1",
        [device.id],
    )
    .unwrap();
    assert_eq!(to(6_000), ["https://p/shared"]);
}

const P256DH: &str =
    "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";

fn subscription(endpoint: &str) -> Subscribe {
    Subscribe {
        endpoint: endpoint.into(),
        keys: SubscribeKeys {
            p256dh: P256DH.into(),
            auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
        },
        desk: None,
    }
}

/// A prompt's note about a session of `place`, with the buttons of a
/// permission prompt.
fn prompt(place: Option<(&str, Option<&str>)>, private: bool) -> Note {
    use crate::notify::{Button, Content};
    let button = |label: &str, action: &str| Button {
        label: label.into(),
        action: action.into(),
    };
    Note {
        seq: "ask-a1".into(),
        opened_at: 5,
        focused: false,
        place: place.map(|(ws, p)| (ws.to_owned(), p.map(str::to_owned))),
        private,
        content: Content {
            title: "web: allow Bash?".into(),
            body: "cargo test".into(),
            session: "s1".into(),
            url: "http://hub/sessions/s1".into(),
            secret: Some("5ec7e7".into()),
            buttons: vec![button("Allow", "allow"), button("Deny", "deny")],
            more: false,
            urgent: true,
            category: Category::Permission,
        },
    }
}

#[test]
fn a_note_is_its_device_s_own() {
    use crate::permissions::Preset;

    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn.execute_batch(tokens::SCHEMA).unwrap();
    let known = ["acme".to_owned(), "personal".to_owned()];
    let private = Private::listed(&[("acme", "payroll")]);
    let names = |list: &[&str]| -> Vec<String> { list.iter().map(|n| (*n).to_owned()).collect() };
    let mut made = 0;
    let mut device = |grant: Grant, limit: Option<&[&str]>, shows: bool| {
        made += 1;
        let limit = limit.map(names);
        let terms = tokens::Terms {
            grant: &grant,
            workspaces: limit.as_deref(),
        };
        let (token, _) = tokens::mint_key(&conn, "Phone", terms, None, 1_000).unwrap();
        tokens::set_show_private(&conn, token.id, shows).unwrap();
        let endpoint = format!("https://p/{made}");
        let sub = subscribe(&conn, &subscription(&endpoint), None, Some(token.id), 2_000).unwrap();
        let device = device_of(&conn, &sub, &known, &private, 3_000)
            .unwrap()
            .unwrap();
        (sub, device)
    };
    let observer = Grant::Preset(Preset::Observer);
    let (owner_sub, owner) = device(Grant::OWNER, None, true);
    let (held_sub, held) = device(Grant::OWNER, Some(&["personal"]), true);
    let (_, stale) = device(Grant::OWNER, Some(&["gone"]), true);
    let (watch_sub, watcher) = device(observer.clone(), Some(&["acme"]), false);
    let (_, reader) = device(Grant::Preset(Preset::ReadOnly), None, true);
    let (_, blind) = device(
        Grant::of([Permission::PushManage, Permission::NotesRead]),
        None,
        true,
    );

    let acme = prompt(Some(("acme", Some("web"))), false);
    let secret = prompt(Some(("acme", Some("payroll"))), true);
    let nowhere = prompt(None, false);
    // what each is told of a prompt in acme, in a private project of it, and in no workspace
    let told = |d: &Device| [d.told(&acme), d.told(&secret), d.told(&nowhere)];
    assert_eq!(told(&owner), [Told::Full, Told::Full, Told::Full]);
    assert_eq!(told(&held), [Told::Nothing, Told::Nothing, Told::Nothing]);
    assert_eq!(told(&stale), [Told::Nothing, Told::Nothing, Told::Nothing]);
    assert_eq!(told(&watcher), [Told::Full, Told::Plain, Told::Nothing]);
    // no `push:manage`, no `sessions:read`: no notice of a session at all
    assert_eq!(told(&reader), [Told::Nothing, Told::Nothing, Told::Nothing]);
    assert_eq!(told(&blind), [Told::Nothing, Told::Nothing, Told::Nothing]);
    // a workspace sync's notice goes by `workspace:read`
    let mut unit = acme.clone();
    unit.content.category = Category::WsHeld;
    assert_eq!(blind.told(&unit), Told::Nothing);
    assert_eq!(watcher.told(&unit), Told::Full);
    assert_eq!(held.told(&unit), Told::Nothing);
    // the hub's configured token: all of it, a private project in plain
    let shared = subscribe(&conn, &subscription("https://p/shared"), None, None, 2_000).unwrap();
    let bootstrap = device_of(&conn, &shared, &known, &private, 3_000)
        .unwrap()
        .unwrap();
    assert_eq!(told(&bootstrap), [Told::Full, Told::Plain, Told::Full]);
    assert!(bootstrap.grant.holds(Permission::SessionsAnswer));
    // what a request of the same token would see of the session
    assert!(held.sees(Some("personal"), None) && !held.sees(Some("acme"), Some("web")));
    assert!(!held.sees(None, None) && owner.sees(None, None));
    assert!(watcher.sees(Some("acme"), Some("web")));
    assert!(
        !watcher.sees(Some("acme"), Some("payroll")),
        "it does not show them"
    );

    // the payload: the owner's with its buttons and its own key, the observer's without
    let full = shaped(&acme, &owner_sub, &owner).unwrap().unwrap();
    assert_eq!(
        (&full["type"], &full["tag"], &full["at"], &full["session"]),
        (&json!("show"), &json!("ask-a1"), &json!(5), &json!("s1"))
    );
    assert_eq!(
        full["buttons"][0],
        json!({ "label": "Allow", "action": "allow" })
    );
    assert_eq!(full["key"], json!(act_key("5ec7e7", &owner_sub)));
    assert!(
        !full.to_string().contains("5ec7e7"),
        "never the prompt's own secret"
    );
    let seen = shaped(&acme, &watch_sub, &watcher).unwrap().unwrap();
    assert_eq!(
        (&seen["title"], &seen["body"]),
        (&full["title"], &full["body"])
    );
    assert_eq!((&seen["buttons"], seen.get("key")), (&json!([]), None));
    let plain = shaped(&secret, &watch_sub, &watcher).unwrap().unwrap();
    assert_eq!(
        (
            &plain["title"],
            &plain["body"],
            &plain["session"],
            plain.get("key")
        ),
        (
            &json!("A private session needs you"),
            &json!(""),
            &json!(""),
            None
        )
    );
    assert_eq!(plain["url"], json!("http://hub"));
    assert_eq!(shaped(&acme, &held_sub, &held).unwrap(), None);
}

/// A subscription at `endpoint` as the panel sends it, with its guess of
/// whether the device stands at the desk.
fn guessing(endpoint: &str, desk: Option<bool>) -> Subscribe {
    Subscribe {
        desk,
        ..subscription(endpoint)
    }
}

/// The endpoints the recorder's messages of `kind` (`show`, `close`) went
/// to, in the order they were sent.
fn went(sent: &Recorder, kind: &str) -> Vec<String> {
    let sent = sent.sent().into_iter();
    sent.filter(|m| m.payload["type"] == kind)
        .map(|m| m.endpoint)
        .collect()
}

#[tokio::test]
async fn a_note_goes_to_the_desk_and_to_the_others_each_at_its_time_and_once() {
    use crate::{fsx::Scratch, notify::Sink};

    let dir = Scratch::new("ccdash-push-stages");
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    let (_private, private) = watch::channel(Private::default());
    let (push, sent) = Push::recording(&dir, store.clone(), private, Workspaces::configured(&[]));
    store
        .exec(|conn| {
            subscribe(conn, &guessing("https://p/desk", Some(true)), None, None, 1)?;
            subscribe(
                conn,
                &guessing("https://p/phone", Some(false)),
                None,
                None,
                1,
            )?;
            // one from before the panel said where it stands: not at the desk
            subscribe(conn, &guessing("https://p/older", None), None, None, 1)?;
            // at the desk, with permission prompts unticked
            subscribe(
                conn,
                &guessing("https://p/quiet", Some(true)),
                None,
                None,
                1,
            )?;
            set_categories(conn, "https://p/quiet", Some(&["turn".to_owned()]))
        })
        .await
        .unwrap()
        .unwrap();
    let note = prompt(None, false);

    push.publish(&note, Audience::Desk).await.unwrap();
    assert_eq!(went(&sent, "show"), ["https://p/desk"]);
    // answered here, the others' wait never passes: the `close` goes where the note went
    push.delete(&note.seq).await.unwrap();
    assert_eq!(went(&sent, "close"), ["https://p/desk"]);
    assert_eq!(went(&sent, "show").len(), 1, "nothing to the phone");

    // a second prompt lives through both waits
    let mut second = note.clone();
    second.seq = "ask-a2".into();
    push.publish(&second, Audience::Desk).await.unwrap();
    push.publish(&second, Audience::Away).await.unwrap();
    assert_eq!(
        went(&sent, "show")[1..],
        ["https://p/desk", "https://p/phone", "https://p/older"]
    );
    let shown = sent.sent();
    assert_eq!(shown[2].payload["tag"], json!("ask-a2"));
    assert_eq!(
        shown[2].payload["buttons"], shown[3].payload["buttons"],
        "the same notice at the desk and on the phone"
    );
    // a device that changed sides after it was told is not told again
    store
        .exec(|conn| set_desk(conn, "https://p/phone", true))
        .await
        .unwrap()
        .unwrap();
    push.publish(&second, Audience::Desk).await.unwrap();
    assert_eq!(went(&sent, "show").len(), 4);
    push.delete(&second.seq).await.unwrap();
    assert_eq!(
        went(&sent, "close")[1..],
        ["https://p/desk", "https://p/phone", "https://p/older"]
    );
    // the quiet one hears of the kind it kept, at the desk's time
    let mut turn = note.clone();
    turn.seq = "turn-s1-9".into();
    turn.content.category = Category::Turn;
    push.publish(&turn, Audience::Desk).await.unwrap();
    assert_eq!(
        went(&sent, "show")[4..],
        ["https://p/desk", "https://p/phone", "https://p/quiet"]
    );
}

#[tokio::test]
async fn a_desk_device_the_push_service_no_longer_knows_is_dropped() {
    use crate::{fsx::Scratch, notify::Sink};

    let dir = Scratch::new("ccdash-push-desk-gone");
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    let keys = Keys::load_or_create(&dir.join("vapid.p8")).unwrap();
    let (_private, private) = watch::channel(Private::default());
    let push = Push::new(
        keys,
        store.clone(),
        &config::Push::default(),
        "http://hub",
        private,
        Workspaces::configured(&[]),
    );
    let (gone_url, gone) = capture("410 Gone");
    let (phone_url, phone) = capture("201 Created");
    store
        .exec({
            let (gone_url, phone_url) = (gone_url.clone(), phone_url.clone());
            move |conn| {
                subscribe(conn, &guessing(&gone_url, Some(true)), None, None, 1)?;
                subscribe(conn, &guessing(&phone_url, Some(false)), None, None, 1).map(drop)
            }
        })
        .await
        .unwrap()
        .unwrap();
    let note = prompt(None, false);
    // the desk's turn: its one device is gone, which is no failure of the notifier
    push.publish(&note, Audience::Desk).await.unwrap();
    gone.join().unwrap();
    let left = subscriptions(&store.reader().unwrap()).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].endpoint, phone_url);
    // the others are told at their time all the same
    push.publish(&note, Audience::Away).await.unwrap();
    let (head, _) = phone.join().unwrap();
    assert!(head.starts_with("POST /push/one HTTP/1.1"), "{head}");
    // the `close` goes to the one that is left; its push service is away now: a failure, kept
    let failed = push.delete(&note.seq).await.unwrap_err();
    assert!(
        format!("{failed:#}").contains("unknown device"),
        "{failed:#}"
    );
    let [kept] = subscriptions(&store.reader().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    assert!(kept.last_failure.is_some() && kept.last_success_at.is_some());
}

#[tokio::test]
async fn an_older_database_gets_the_desk_column_and_its_devices_stand_away() {
    use crate::fsx::Scratch;

    let dir = Scratch::new("ccdash-push-older");
    let path = dir.join("t.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE push_subscriptions (
                id INTEGER PRIMARY KEY,
                endpoint TEXT NOT NULL UNIQUE,
                p256dh TEXT NOT NULL,
                auth TEXT NOT NULL,
                user_agent TEXT,
                created_at INTEGER NOT NULL,
                last_success_at INTEGER,
                last_failure_at INTEGER,
                last_failure TEXT,
                token_id INTEGER,
                categories TEXT
            );
            INSERT INTO push_subscriptions (endpoint, p256dh, auth, created_at, categories)
                VALUES ('https://p/old', 'k', 'a', 1, '[\"permission\"]');",
        )
        .unwrap();
    }
    let store = Store::open(&path, Default::default()).unwrap();
    let [old] = subscriptions(&store.reader().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    assert!(!old.desk && old.among(Audience::Away) && !old.among(Audience::Desk));
    assert_eq!(
        old.categories.as_deref(),
        Some(&["permission".to_owned()][..])
    );
    // the panel's next start says where the device stands, and that is taken
    let again = store
        .exec(|conn| subscribe(conn, &guessing("https://p/old", Some(true)), None, None, 9))
        .await
        .unwrap()
        .unwrap();
    assert!(again.desk && again.among(Audience::Desk));
    assert_eq!((again.id, again.created_at), (old.id, 1));
}

#[test]
fn where_a_device_stands_is_guessed_once_and_then_its_own_choice() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    // where the hub has the device after it subscribed with `guess`
    let stands = |endpoint: &str, guess: Option<bool>| -> bool {
        let sub = subscribe(&conn, &guessing(endpoint, guess), None, None, 1).unwrap();
        sub.desk
    };
    let at = "https://p/browser";
    // the guess of the browser that turns push on
    assert!(stands(at, Some(true)));
    // the panel sends its guess again at every start: the answer stays
    assert!(stands(at, Some(false)) && stands(at, None));
    // the device's own choice, which no later guess overwrites
    assert!(set_desk(&conn, at, false).unwrap());
    assert!(!stands(at, Some(true)));
    // its kinds are another matter
    assert!(set_categories(&conn, at, Some(&["turn".to_owned()])).unwrap());
    assert!(set_desk(&conn, at, true).unwrap());
    let [sub] = subscriptions(&conn).unwrap().try_into().unwrap();
    assert!(sub.desk && sub.wants(Category::Turn) && !sub.wants(Category::Permission));
    // what a device sets: one of the two leaves the other as it is
    let prefs = |kinds: Option<Option<&[String]>>, desk: Option<bool>| {
        assert!(set_prefs(&conn, at, kinds, desk).unwrap());
        let [sub] = subscriptions(&conn).unwrap().try_into().unwrap();
        (sub.categories.map(|kinds| kinds.join(",")), sub.desk)
    };
    assert_eq!(prefs(None, Some(false)), (Some("turn".into()), false));
    assert_eq!(prefs(Some(None), None), (None, false), "every kind again");
    let plan = ["plan".to_owned()];
    assert_eq!(
        prefs(Some(Some(&plan)), Some(true)),
        (Some("plan".into()), true)
    );
    assert_eq!(prefs(None, None), (Some("plan".into()), true));
    assert!(!set_prefs(&conn, "https://p/none", Some(None), Some(true)).unwrap());
    // a panel that says nothing (an older one): not at the desk, until one says
    let quiet = "https://p/quiet";
    assert!(!stands(quiet, None) && stands(quiet, Some(true)));
    // turned off and on: asked anew
    assert!(unsubscribe(&conn, at).unwrap());
    assert!(!stands(at, Some(false)));
    assert!(subscribed(&conn, at).unwrap() && !subscribed(&conn, "https://p/none").unwrap());
    assert!(!set_desk(&conn, "https://p/none", true).unwrap());
    // what the browser hands over has no such field: read as no guess
    let plain: Subscribe = serde_json::from_value(json!({
        "endpoint": at,
        "expirationTime": null,
        "keys": { "p256dh": P256DH, "auth": "BTBZMqHH6r4Tts7J_aSIgg" },
    }))
    .unwrap();
    assert_eq!(plain.desk, None);
}

#[test]
fn a_button_s_key_is_one_subscription_s_and_one_prompt_s() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn.execute_batch(tokens::SCHEMA).unwrap();
    let (token, _) = tokens::mint_key(&conn, "Phone", &Grant::OWNER, Some(9_000), 1_000).unwrap();
    let phone = subscribe(
        &conn,
        &subscription("https://p/phone"),
        None,
        Some(token.id),
        2_000,
    )
    .unwrap();
    let tablet = subscribe(&conn, &subscription("https://p/tablet"), None, None, 2_000).unwrap();
    let key = act_key("5ec7e7", &phone);
    assert_eq!(key, format!("{}.{}", phone.id, &key[key.len() - MAC_LEN..]));
    assert_ne!(
        key,
        act_key("5ec7e7", &tablet),
        "another device's is another"
    );
    assert_ne!(key, act_key("0th3r", &phone), "another prompt's is another");
    assert_eq!(Press::parse(&key).map(|(id, _)| id), Some(phone.id));

    let read = |key: &str, now: i64| {
        Press::read(&conn, key, "allow", &[], &Private::default(), now).unwrap()
    };
    let press = read(&key, 3_000).unwrap();
    assert_eq!(
        (press.subscription(), press.action.as_str()),
        (phone.id, "allow")
    );
    assert!(press.fits("5ec7e7") && !press.fits("0th3r") && !press.fits(""));
    // the other device's key on this subscription's id fits nothing
    let swapped = format!("{}.{}", phone.id, &act_key("5ec7e7", &tablet)[2..]);
    assert!(read(&swapped, 3_000).is_none_or(|p| !p.fits("5ec7e7")));

    // what is no key: the prompt's secret itself (a link from before), anything made up
    for none in [
        "5ec7e7",
        "0123456789abcdef0123456789abcdef",
        "",
        ".",
        "1.",
        ".0123456789abcdef0123456789abcdef",
        "x.0123456789abcdef0123456789abcdef",
        "-1.0123456789abcdef0123456789abcdef",
        "1.0123456789abcdef0123456789abcdeg",
        "1.0123456789abcdef",
        "99999999999999999999999.0123456789abcdef0123456789abcdef",
    ] {
        assert_eq!(Press::parse(none), None, "{none:?}");
        assert!(read(none, 3_000).is_none(), "{none:?}");
    }
    // no such subscription; a token past its expiry; a revoked one (its subscription goes)
    assert!(read(&format!("77.{}", &key[key.len() - MAC_LEN..]), 3_000).is_none());
    assert!(read(&key, 9_000).is_none(), "the key's token has ended");
    // the same endpoint under a new row: the id is taken again, the old key fits no more
    tokens::revoke(&conn, token.id, 4_000).unwrap();
    assert!(
        read(&key, 5_000).is_none(),
        "its subscription went with the token"
    );
    conn.execute("DELETE FROM push_subscriptions", []).unwrap();
    let other = subscribe(&conn, &subscription("https://p/other"), None, None, 6_000).unwrap();
    assert_eq!(other.id, phone.id, "the id is used again");
    assert!(!read(&key, 7_000).unwrap().fits("5ec7e7"));
}

#[test]
fn subscriptions_are_validated_stored_and_settled() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let sub = Subscribe {
        endpoint: "https://push.example.org/send/one".into(),
        keys: SubscribeKeys {
            p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4=".into(),
            auth: "BTBZMqHH6r4Tts7J+aSIgg".into(),
        },
        desk: None,
    };
    sub.validate().unwrap();
    let bad = Subscribe {
        endpoint: "http://push.example.org/x".into(),
        ..sub.clone()
    };
    assert!(bad.validate().is_err());
    let bad = Subscribe {
        keys: SubscribeKeys {
            p256dh: "AAAA".into(),
            ..sub.keys.clone()
        },
        desk: None,
        ..sub.clone()
    };
    assert!(bad.validate().is_err());

    let stored = subscribe(&conn, &sub, Some("Chrome"), Some(7), 1_000).unwrap();
    assert_eq!(
        (stored.id, stored.created_at, stored.token_id),
        (1, 1_000, Some(7))
    );
    let again = subscribe(&conn, &sub, Some("Chrome 2"), None, 2_000).unwrap();
    assert_eq!(
        (
            again.id,
            again.created_at,
            again.user_agent.as_deref(),
            again.token_id
        ),
        (1, 1_000, Some("Chrome 2"), None)
    );
    // every kind until the device chooses; the choice survives a re-subscribe
    assert!(again.wants(Category::WsHeld) && again.wants(Category::Turn));
    assert!(set_categories(&conn, &sub.endpoint, Some(&["permission".to_owned()])).unwrap());
    assert!(!set_categories(&conn, "https://push.example.org/none", None).unwrap());
    let chosen = subscribe(&conn, &sub, Some("Chrome 2"), None, 3_000).unwrap();
    assert_eq!(
        chosen.categories.as_deref(),
        Some(&["permission".to_owned()][..])
    );
    assert!(chosen.wants(Category::Permission) && !chosen.wants(Category::Turn));
    assert!(set_categories(&conn, &sub.endpoint, None).unwrap());
    assert!(subscriptions(&conn).unwrap()[0].wants(Category::Turn));
    settle(
        &conn,
        1,
        &Outcome::Failed {
            error: "status 500".into(),
        },
        3_000,
    )
    .unwrap();
    let [s] = subscriptions(&conn).unwrap().try_into().unwrap();
    assert_eq!(
        (s.last_failure_at, s.last_failure.as_deref()),
        (Some(3_000), Some("status 500"))
    );
    settle(&conn, 1, &Outcome::Sent, 4_000).unwrap();
    let [s] = subscriptions(&conn).unwrap().try_into().unwrap();
    assert_eq!((s.last_success_at, s.last_failure), (Some(4_000), None));
    settle(&conn, 1, &Outcome::Dropped { status: 410 }, 5_000).unwrap();
    assert!(subscriptions(&conn).unwrap().is_empty());
    assert!(!unsubscribe(&conn, &sub.endpoint).unwrap());
    subscribe(&conn, &sub, None, None, 6_000).unwrap();
    assert!(unsubscribe(&conn, &sub.endpoint).unwrap());

    assert_eq!(topic("ask-1").len(), 32);
    assert!(
        topic("ask-1")
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
    );
    assert_ne!(topic("ask-1"), topic("ask-2"));
}
