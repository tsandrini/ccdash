use super::*;

const BODY: &str = "<p class=\"lead\">Hi</p>\n<h2>Findings &amp; more</h2><p>a</p>\n<h3>Detail</h3>\n<h2 id=\"own\">Kept</h2>\n<h2>Findings &amp; more</h2>";

#[test]
fn the_chrome_wraps_the_body_and_headings_get_ids() {
    let html = build(
        &Meta {
            title: "A <b>report</b>",
            date: "2026-11-04",
        },
        BODY,
    );
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.contains("<title>A &lt;b&gt;report&lt;/b&gt;</title>"));
    assert!(html.contains("<h2 id=\"findings-more\">Findings &amp; more</h2>"));
    assert!(html.contains("<h3 id=\"detail\">Detail</h3>"));
    assert!(html.contains("<h2 id=\"own\">Kept</h2>"));
    assert!(html.contains("<h2 id=\"findings-more-2\">Findings &amp; more</h2>"));
    assert!(html.contains(GENERATOR));
    assert!(!html.contains("{{"));
    assert_eq!(title_of(&html).as_deref(), Some("A <b>report</b>"));
    assert_eq!(
        sections(&html),
        ["Findings & more", "Kept", "Findings & more"]
    );
    assert!(is_html(html.as_bytes()));
    assert!(!is_html(b"# not html"));
    assert!(check(&html).is_empty(), "{:?}", check(&html));
}

#[test]
fn a_built_report_unwraps_to_what_built_it() {
    let meta = Meta {
        title: "A <b>report</b> & more",
        date: "2026-11-04",
    };
    let body = concat!(
        "<p class=\"lead\">Hi</p>\n<h2>One</h2><p>a</p>\n",
        "<pre><code>&lt;article&gt;&lt;/article&gt;</code></pre>\n",
        "<article class=\"inner\"><h3>Nested</h3></article>\n"
    );
    let html = build(&meta, body);
    let un = unwrap(&html).unwrap();
    assert_eq!(un.title, meta.title);
    assert_eq!(un.date, meta.date);
    assert!(
        un.body
            .contains("<article class=\"inner\"><h3 id=\"nested\">Nested</h3></article>")
    );
    // the round trip is stable: rebuilt, the report is the same file
    assert_eq!(
        build(
            &Meta {
                title: &un.title,
                date: &un.date
            },
            &un.body
        ),
        html
    );
    assert!(unwrap("<!doctype html><html><head><title>x</title></head><body><article>y</article></body></html>").is_none());
}

#[test]
fn fetched_resources_are_refused_and_embedded_ones_pass() {
    let bad = build(
        &Meta::default(),
        concat!(
            "<h2>x</h2><script src=\"https://cdn.example/x.js\"></script>",
            "<img src=\"pic.png\"><link rel=stylesheet href='//f.example/a.css'>",
            "<style>body{background:url(\"https://x/y.png\")}</style><iframe src=\"a\"></iframe>"
        ),
    );
    let problems: Vec<String> = check(&bad)
        .into_iter()
        .filter(|p| p.fatal)
        .map(|p| p.text)
        .collect();
    assert_eq!(problems.len(), 5, "{problems:?}");
    assert!(problems.iter().any(|p| p.contains("cdn.example/x.js")));
    assert!(problems.iter().any(|p| p.contains("pic.png")));
    assert!(problems.iter().any(|p| p.contains("<iframe>")));
    assert!(problems.iter().any(|p| p.contains("url(")));
    let good = build(
        &Meta::default(),
        concat!(
            "<h2>x</h2><img src=\"data:image/png;base64,AAAA\" alt=\"\"><svg><use href=\"#icon\"/></svg>",
            "<script>const url = 'https://example.org'; fetch(url)</script><a href=\"https://example.org\">link</a>"
        ),
    );
    assert!(check(&good).iter().all(|p| !p.fatal), "{:?}", check(&good));
    let empty = check(&build(&Meta::default(), "<p>nothing</p>"));
    assert_eq!(empty.len(), 1);
    assert!(!empty[0].fatal);
}

#[test]
fn older_files_are_found_and_sized_up_for_an_import() {
    let dir = std::env::temp_dir().join(format!("ccdash-report-scan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("node_modules")).unwrap();
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("node_modules/x.html"), "<html></html>").unwrap();
    std::fs::write(dir.join("notes.md"), "# md").unwrap();
    std::fs::write(
        dir.join("sub/good.html"),
        build(
            &Meta {
                title: "Good report",
                date: "2026-10-01",
            },
            "<h2>A</h2><h2>B</h2>",
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("bad.html"),
        "<!doctype html><html><head><title>Bad</title></head><body><script src=\"https://x/y.js\"></script></body></html>",
    )
    .unwrap();
    std::fs::write(dir.join("plain.html"), "not html at all").unwrap();
    let files = find_html(std::slice::from_ref(&dir)).unwrap();
    let names: Vec<String> = files
        .iter()
        .map(|f| {
            f.strip_prefix(&dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    assert_eq!(names, ["bad.html", "plain.html", "sub/good.html"]);
    let good = inspect(&dir.join("sub/good.html")).unwrap().unwrap();
    assert_eq!(good.title, "Good report");
    assert!(good.slug.starts_with("good-report-20"), "{}", good.slug);
    std::fs::write(
        dir.join("sub/dated.html"),
        build(
            &Meta {
                title: "Dated 2026-11-02",
                date: "2026-11-02",
            },
            "<h2>A</h2>",
        ),
    )
    .unwrap();
    let dated = inspect(&dir.join("sub/dated.html")).unwrap().unwrap();
    assert_eq!(dated.slug, "dated-2026-11-02");
    assert!(good.problems.is_empty());
    assert!(good.body.contains("- A\n- B\n"));
    assert_eq!(good.date.len(), 10);
    let bad = inspect(&dir.join("bad.html")).unwrap().unwrap();
    assert_eq!(bad.title, "Bad");
    assert_eq!(bad.problems.len(), 1);
    assert!(inspect(&dir.join("plain.html")).unwrap().is_none());
    assert!(find_html(&[dir.join("missing")]).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn attributes_are_read_loosely() {
    assert_eq!(attr_value(" src=\"a b\">", "src"), Some("a b"));
    assert_eq!(attr_value(" data-src=\"x\" src=y>", "src"), Some("y"));
    assert_eq!(attr_value(" srcset=\"x\">", "src"), None);
    assert_eq!(tag_opens("<h2>a</h2><h20>b</h20><h2 id=x>", "h2").len(), 2);
}
