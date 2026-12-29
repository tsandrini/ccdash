use super::*;

const A: &str = "0123456789abcdef01234567";
const B: &str = "89abcdef0123456789abcdef";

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

#[test]
fn a_picture_has_one_id_per_session() {
    let id = picture_id("s1", b"bytes");
    assert!(valid_id(&id));
    assert_eq!(id, picture_id("s1", b"bytes"));
    assert_ne!(id, picture_id("s2", b"bytes"));
    assert_ne!(picture_id("a", b"bc"), picture_id("ab", b"c"));
    let payload = serde_json::json!({ PICTURES_KEY: [
        {"id": id, "name": "a.png", "width": 2, "height": 1},
        {"id": "../x", "name": "b.png"}, {"name": "c.png"}, 4] });
    let named = pictures(&payload);
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].width, Some(2));
    assert!(pictures(&serde_json::json!({})).is_empty());
}
