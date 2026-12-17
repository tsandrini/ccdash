use super::*;

const A: &str = "0123456789abcdef01234567";
const B: &str = "89abcdef0123456789abcdef";

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn
}

fn row(id: &str, bytes: u64, created_at: i64, pinned: bool) -> Attachment {
    Attachment {
        id: id.into(),
        name: "a.jpg".into(),
        kind: Kind::Image,
        mime: "image/jpeg".into(),
        bytes,
        sha256: "x".into(),
        session: Some("s".into()),
        workspace: None,
        created_at,
        fetched_at: None,
        pinned,
        expires_at: None,
        url: None,
    }
}

#[test]
fn markers_are_found_and_resolved() {
    let text = format!(
        "look\n{}\n{} and again {}\n[ccdash-attachment nope] [ccdash-attachment ",
        marker(A),
        marker(B),
        marker(A)
    );
    assert_eq!(marked(&text), [A, B]);
    let out = resolve(&text, |id| format!("<{}>", &id[..4]));
    assert_eq!(
        out,
        "look\n<0123>\n<89ab> and again <0123>\n[ccdash-attachment nope] [ccdash-attachment "
    );
    assert_eq!(resolve("plain", |_| unreachable!()), "plain");
    assert!(marked("[ccdash-attachment 0123]").is_empty());
}

#[test]
fn names_stay_one_harmless_component() {
    assert_eq!(safe_name("../../etc/passwd"), "passwd");
    assert_eq!(
        safe_name("C:\\Users\\me\\My photo (1).JPG"),
        "My_photo__1_.JPG"
    );
    assert_eq!(safe_name(".bashrc"), "bashrc");
    assert_eq!(safe_name("deska č. 2.jpg"), "deska_č._2.jpg");
    assert_eq!(safe_name("$(rm -rf ~);`x`"), "__rm_-rf_____x_");
    assert_eq!(safe_name(""), "file");
    let long = format!("{}.jpeg", "a".repeat(300));
    let safe = safe_name(&long);
    assert!(safe.chars().count() <= 120 && safe.ends_with(".jpeg"));
}

#[test]
fn kinds_come_from_the_bytes() {
    assert_eq!(sniff(b"\xff\xd8\xff\xe0rest"), (Kind::Image, "image/jpeg"));
    assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), (Kind::Image, "image/png"));
    assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), (Kind::Image, "image/webp"));
    assert_eq!(sniff(b"RIFF\0\0\0\0WAVEfmt "), (Kind::Audio, "audio/wav"));
    assert_eq!(sniff(b"\0\0\0\x18ftypmp42"), (Kind::Video, "video/mp4"));
    assert_eq!(sniff(b"\0\0\0\x18ftypM4A "), (Kind::Audio, "audio/mp4"));
    assert_eq!(sniff(b"\0\0\0\x18ftypheic"), (Kind::File, "image/heic"));
    assert_eq!(
        sniff(b"\x1a\x45\xdf\xa3....webm....A_OPUS"),
        (Kind::Audio, "audio/webm")
    );
    assert_eq!(
        sniff(b"\x1a\x45\xdf\xa3....webm....V_VP9"),
        (Kind::Video, "video/webm")
    );
    assert_eq!(sniff(b"%PDF-1.7"), (Kind::File, "application/pdf"));
    // NOTE: an SVG or a page is text to the hub, so it is never shown as an image
    assert_eq!(
        sniff(b"<svg onload=alert(1)>"),
        (Kind::File, "text/plain; charset=utf-8")
    );
    assert_eq!(
        sniff(b"\0\x01\x02"),
        (Kind::File, "application/octet-stream")
    );
    assert_eq!(sniff(b""), (Kind::File, "application/octet-stream"));
}

#[test]
fn rows_and_eviction() {
    let conn = db();
    insert(&conn, &row(A, 600, 10, false)).unwrap();
    insert(&conn, &row(B, 600, 20, false)).unwrap();
    let pinned = "ffffffffffffffffffffffff";
    insert(&conn, &row(pinned, 600, 1, true)).unwrap();
    assert_eq!(total_bytes(&conn).unwrap(), 1800);
    assert_eq!(list(&conn, None).unwrap()[0].id, B);
    assert_eq!(list(&conn, Some("other")).unwrap().len(), 0);

    // nothing old, no quota
    assert!(to_evict(&conn, Some(5), 0, 0).unwrap().is_empty());
    // age: the pinned one stays whatever its age
    assert_eq!(to_evict(&conn, Some(15), 0, 0).unwrap(), [A]);
    // quota: oldest unpinned first, only as many as it takes
    assert_eq!(to_evict(&conn, None, 1800, 100).unwrap(), [A]);
    assert_eq!(to_evict(&conn, None, 1000, 0).unwrap(), [A, B]);
    assert!(to_evict(&conn, None, 1800, 0).unwrap().is_empty());

    assert!(set_pinned(&conn, A, true).unwrap());
    assert_eq!(
        to_evict(&conn, Some(15), 0, 0).unwrap(),
        Vec::<String>::new()
    );
    mark_fetched(&conn, A, 99).unwrap();
    let a = get(&conn, A).unwrap().unwrap();
    assert!(a.pinned && a.fetched_at == Some(99));
    assert!(remove(&conn, A).unwrap());
    assert!(!remove(&conn, A).unwrap());
    assert!(get(&conn, A).unwrap().is_none());
}

#[test]
fn delivered_lines_name_the_path() {
    assert_eq!(
        delivered(
            Kind::Image,
            "/home/u/.local/state/ccdash/attachments/x/a.jpg"
        ),
        "[Attached image: /home/u/.local/state/ccdash/attachments/x/a.jpg]"
    );
    assert!(delivered(Kind::Video, "/p").contains("cannot watch"));
    let made = Derived {
        frames: Some(("/s/x/frames".into(), 12, 3.5)),
        transcript: Some("/s/x/transcript.txt".into()),
        notes: vec!["it has no sound".into()],
    };
    assert_eq!(
        derived(A, Kind::Video, &made),
        format!(
            "\n[Frames of {A}: 12 stills, one every 3.5 s from its start to its end, are in \
                /s/x/frames/ as 001.jpg to 012.jpg. Read the ones you need.]\n[Transcript of \
                {A}: what is said in it is in /s/x/transcript.txt]\n[Note on {A}: it has no sound]"
        )
    );
    assert!(derived(A, Kind::Audio, &Derived::default()).contains("no transcript was made"));
    assert_eq!(derived(A, Kind::Image, &Derived::default()), "");
    assert!(undelivered(A, "the hub is unreachable").contains(A));
}
