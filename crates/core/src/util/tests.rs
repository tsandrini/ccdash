use super::*;

#[cfg(unix)]
#[tokio::test]
async fn a_command_is_told_its_input_however_much_and_whether_it_reads() {
    let limit = std::time::Duration::from_secs(20);
    // NOTE: more than either pipe holds, so writing waits for reading
    let input = vec![b'x'; 1 << 20];
    let mut cat = tokio::process::Command::new("cat");
    let out = answer_within(&mut cat, &input, limit)
        .await
        .unwrap()
        .unwrap();
    assert!(out.status.success());
    assert!(out.stdout == input, "{} bytes back", out.stdout.len());

    let mut deaf = tokio::process::Command::new("true");
    let out = answer_within(&mut deaf, &input, limit).await.unwrap();
    assert!(out.unwrap().status.success());

    // stdin is closed when there is nothing to say
    let mut cat = tokio::process::Command::new("cat");
    let out = output_within(&mut cat, limit).await.unwrap().unwrap();
    assert!(out.stdout.is_empty());

    let mut slow = tokio::process::Command::new("sleep");
    let soon = std::time::Duration::from_millis(50);
    let out = answer_within(slow.arg("20"), b"now", soon).await;
    assert!(out.is_none(), "timed out");
}

#[cfg(windows)]
#[tokio::test]
async fn a_timed_out_batch_file_ends_with_what_it_started() {
    let dir = std::env::temp_dir().join(format!("ccdash-within-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let shim = dir.join("slow.cmd");
    // NOTE: cmd.exe runs the shim and waits for ping, as for npm's claude.cmd and node
    std::fs::write(&shim, "@ping -n 33 127.0.0.3 >NUL\r\n").unwrap();
    let mut command = tokio::process::Command::new(&shim);
    let out = output_within(&mut command, std::time::Duration::from_millis(500)).await;
    assert!(out.is_none(), "timed out");
    let pinging = || {
        crate::win::processes()
            .into_iter()
            .any(|p| crate::win::command_line(p.pid).is_some_and(|line| line.contains("127.0.0.3")))
    };
    let mut gone = false;
    for _ in 0..50 {
        if !pinging() {
            gone = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    }
    assert!(gone, "ping outlived the timeout");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rfc3339_timestamps() {
    assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(
        parse_rfc3339("2026-10-15T00:59:59.823512+00:00"),
        Some(1_792_025_999_823)
    );
    assert_eq!(
        parse_rfc3339("2026-10-15T02:59:59+02:00"),
        Some(1_792_025_999_000)
    );
    assert_eq!(
        parse_rfc3339("2024-02-29T12:00:00.5Z"),
        Some(1_709_208_000_500)
    );
    assert_eq!(parse_rfc3339("yesterday"), None);
}

#[test]
fn tail_respects_char_boundaries() {
    assert_eq!(tail("short", 10), "short");
    let cut = tail("příliš žluťoučký kůň", 10);
    assert!(cut.len() <= 10);
    assert!(cut.starts_with('…') && cut.ends_with("kůň"));
}

#[test]
fn web_urls_bracket_ipv6() {
    assert_eq!(
        web_url(&base_url("10.0.0.2", 7837), "t"),
        "http://10.0.0.2:7837/#token=t"
    );
    assert_eq!(
        web_url(&base_url("fd00::2", 7837), "t"),
        "http://[fd00::2]:7837/#token=t"
    );
    assert_eq!(
        web_url("https://x.example/", "t"),
        "https://x.example/#token=t"
    );
    assert!(qr_svg("http://x/#token=t").unwrap().starts_with("<?xml"));
}

#[test]
fn truncate_respects_char_boundaries() {
    assert_eq!(truncate("short", 10), "short");
    let cut = truncate("příliš žluťoučký kůň", 10);
    assert!(cut.len() <= 10);
    assert!(cut.ends_with('…'));
}

#[test]
fn env_references_expand() {
    let env = |name: &str| (name == "XDG_RUNTIME_DIR").then(|| "/run/user/1".to_owned());
    assert_eq!(
        expand_with("${XDG_RUNTIME_DIR}/agenix/t", env),
        "/run/user/1/agenix/t"
    );
    assert_eq!(expand_with("$XDG_RUNTIME_DIR/t", env), "/run/user/1/t");
    assert_eq!(expand_with("/a/$NOPE/${NOPE}/b", env), "/a/$NOPE/${NOPE}/b");
    assert_eq!(expand_with("/cost$", env), "/cost$");
    assert_eq!(expand_with("/x/${broken", env), "/x/${broken");
}
