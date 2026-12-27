//! The rule every list of the API follows, held over the route table: it
//! is searched, filtered, sorted and paged on the hub and says how many
//! rows match (`crate::list`; `docs/development.md`, "Lists").
//!
//! Every `GET` is in exactly one of the tables below, so a new route
//! fails until it is put into one: [`PAGED`], and then it must behave as
//! every list does, or one of the others with its reason.

use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpStream,
};

use axum::http::Method;

use super::{
    leak_tests::{MINE, World, world},
    *,
};

/// The lists, with what else each takes: `q` a search, `range` a span of
/// time, `order` more than its one order.
const PAGED: &[(&str, &[&str])] = &[
    ("/notes", &["q", "range", "order"]),
    ("/past", &["q", "range", "order"]),
    ("/past/{id}/conversation", &[]),
    ("/progress", &["q", "range", "order"]),
    ("/prompts", &["q"]),
    ("/reports", &["q", "range", "order"]),
    ("/workspace/history/{*unit}", &[]),
];

/// The lists answered whole, each with why it cannot grow without bound
/// or why a page of it would be of no use.
const WHOLE: &[(&str, &str)] = &[
    ("/graph", "the picture of every note is drawn at once"),
    (
        "/harness",
        "the owner's instructions: written by hand, tens",
    ),
    ("/harness/found", "a machine's instruction files: tens"),
    (
        "/harness/machines",
        "how each of those entries stands on each machine",
    ),
    ("/launch-targets", "a menu: the projects of each machine"),
    (
        "/manage/directories/{workspace}",
        "a menu: one workspace's directories",
    ),
    (
        "/manage/project-check",
        "one project on the machines there are",
    ),
    ("/manage/workspaces", "the owner's workspaces: a handful"),
    (
        "/manage/workspaces/{id}/notes",
        "a workspace's notes to keep before it is deleted: all or it misleads",
    ),
    (
        "/manage/projects/{workspace}/{name}/notes",
        "a project's notes to pick from before it is removed: all or it misleads",
    ),
    (
        "/paths",
        "a menu: one directory's names, cut by its machine",
    ),
    (
        "/projects",
        "the board: open issues by project, one progress entry each",
    ),
    ("/settings", "the settings the app has"),
    ("/skills", "a menu: the commands of one place"),
    ("/snapshot", "the live state the stream then changes"),
    ("/sync", "the machines' state, and the conflicts still open"),
    ("/terminals", "the shells open now"),
    ("/tokens", "the owner's devices and keys: tens"),
    ("/workspace", "the units by machine, and the conflicts open"),
    (
        "/worktrees",
        "the worktrees on disk; whether to page them is an open question: \
        ccdash--worktrees-list-leave-it-whole-or-page-it-on-the-hub-open-question",
    ),
];

/// Not lists: one thing by its id, figures over a span, a file, a stream.
const ONE: &[&str] = &[
    "/analytics",
    "/attachments/{id}",
    "/harness/found/{id}",
    "/harness/{id}",
    "/here",
    "/history",
    "/launches/{id}",
    "/limits",
    "/manage/directory",
    "/manage/workspace-check",
    "/manage/projects/{workspace}/{name}",
    "/manage/projects/{workspace}/{name}/bundle",
    "/manage/workspaces/{id}",
    "/me",
    "/notes/{workspace}/{slug}",
    "/past/{id}",
    "/private",
    "/push",
    "/reports/{workspace}/{slug}/file",
    "/sessions/{id}",
    "/sessions/{id}/agents/{agent}",
    "/store",
    "/stream",
    "/sync/stats",
    "/workspace/conflicts/{id}/blob",
    "/workspace/coverage",
    "/workspace/stats",
    "/worktrees/changes",
];

/// Lists still to be paged, each with the issue that says so.
const LATER: &[(&str, &str)] = &[(
    "/attachments",
    "ccdash--files-a-dedicated-redesign-the-list-paged-on-the-hub-like-every-othe",
)];

#[test]
fn every_get_is_paged_or_says_why_not() {
    let mut listed: BTreeMap<&str, usize> = BTreeMap::new();
    let paths = (PAGED.iter().map(|(path, _)| *path))
        .chain(WHOLE.iter().map(|(path, _)| *path))
        .chain(ONE.iter().copied())
        .chain(LATER.iter().map(|(path, _)| *path));
    for path in paths {
        *listed.entry(path).or_default() += 1;
    }
    let (_, table) = routes().finish();
    for route in table.iter().filter(|r| r.method == Method::GET) {
        assert_eq!(
            listed.remove(route.path),
            Some(1),
            "GET {} is in none or in several of PAGED, WHOLE, ONE and LATER. A list is paged on \
            the hub: `ListParams`, `list::page` and an answer of `Page<T>` (docs/development.md, \
            \"Lists\"). One that must be whole says why in WHOLE",
            route.path
        );
    }
    assert!(listed.is_empty(), "no such GET any more: {listed:?}");
    for (path, why) in WHOLE.iter().chain(LATER) {
        assert!(!why.is_empty(), "{path}");
    }
}

/// `path` with a parameter more.
fn and(path: &str, param: &str) -> String {
    let sign = if path.contains('?') { '&' } else { '?' };
    format!("{path}{sign}{param}")
}

impl World {
    /// The owner's answer to a list, which must be one.
    async fn page(&self, path: &str) -> Value {
        let (status, body) = self.get(&self.owner, path).await;
        assert_eq!(status, 200, "GET {path}: {body}");
        serde_json::from_str(&body).unwrap()
    }
}

/// The items, the total, the limit and the offset of an answer.
fn figures(path: &str, page: &Value) -> (usize, u64, u64, u64) {
    let number = |name: &str| {
        page[name]
            .as_u64()
            .unwrap_or_else(|| panic!("GET {path}: no {name} in {page}"))
    };
    let items = page["items"]
        .as_array()
        .unwrap_or_else(|| panic!("GET {path}: no items in {page}"));
    (
        items.len(),
        number("total"),
        number("limit"),
        number("offset"),
    )
}

#[tokio::test]
async fn every_list_pages_and_refuses_alike() {
    let world = world("lists").await;
    for (path, takes) in PAGED {
        // NOTE: a path without a parameter is asked as it is
        let path = &match path.contains('{') {
            true => world.asks(path).unwrap().mine,
            false => (*path).to_owned(),
        };
        let (items, total, limit, offset) = figures(path, &world.page(path).await);
        assert_eq!((limit, offset), (100, 0), "GET {path}");
        assert_eq!(items as u64, total, "GET {path}: the seed fits a page");
        let one = and(path, "limit=1");
        let (items, all, limit, _) = figures(&one, &world.page(&one).await);
        assert_eq!(
            (items as u64, all, limit),
            (total.min(1), total, 1),
            "{one}"
        );
        let past = and(path, "offset=5000");
        let (items, all, _, offset) = figures(&past, &world.page(&past).await);
        assert_eq!((items, all, offset), (0, total, 5000), "{past}");

        let takes = |what: &str| takes.contains(&what);
        let long = format!("q={}", "x".repeat(201));
        let mut refused = vec![
            "limit=0",
            "limit=1001",
            "limit=ten",
            "offset=-1",
            "order_by=nope",
            "order_dir=up",
            long.as_str(),
        ];
        if takes("range") {
            refused.extend([
                "datetime_from=yesterday",
                "datetime_to=now%2B1d",
                "tz=Nope/Zone",
            ]);
        }
        if !takes("q") {
            refused.push("q=x");
        }
        for param in refused {
            let asked = and(path, param);
            let (status, body) = world.get(&world.owner, &asked).await;
            let error: Value = serde_json::from_str(&body).unwrap_or_default();
            assert!(
                status == 400 && error["error"].is_string(),
                "GET {asked}: {status} {body}"
            );
        }
        if takes("q") {
            let none = and(path, "q=nothingholdsthisword");
            assert_eq!(figures(&none, &world.page(&none).await).1, 0, "{none}");
        }
        if takes("range") {
            let ever = and(
                path,
                "datetime_from=now-90y/y&datetime_to=now&tz=Asia/Kolkata",
            );
            assert_eq!(figures(&ever, &world.page(&ever).await).1, total, "{ever}");
            let never = and(path, "datetime_to=now-90y");
            assert_eq!(figures(&never, &world.page(&never).await).1, 0, "{never}");
        }
        if takes("order") {
            let turned = and(path, "order_dir=asc");
            assert_eq!(figures(&turned, &world.page(&turned).await).1, total);
        }
    }
}

#[tokio::test]
async fn a_limited_key_s_totals_count_what_it_sees() {
    let world = world("totals").await;
    for (path, takes) in PAGED {
        if path.contains('{') {
            // NOTE: one session's or one unit's: refused whole (leak_tests)
            continue;
        }
        let searched = takes
            .contains(&"q")
            .then(|| and(path, &format!("q={MINE}")));
        for path in [Some((*path).to_owned()), searched].into_iter().flatten() {
            // NOTE: one row a page: the counts must not say what the pages do not show
            let path = and(&path, "limit=1");
            let read = async |key: &str, path: &str| -> Value {
                let (status, body) = world.get(key, path).await;
                assert_eq!(status, 200, "GET {path}: {body}");
                let mut page: Value = serde_json::from_str(&body).unwrap();
                // NOTE: of everything the caller sees, whatever the filter: held in leak_tests
                for whole in ["indexed", "workspaces"] {
                    page.as_object_mut().unwrap().remove(whole);
                }
                page
            };
            let limited = read(&world.limited, &path).await;
            let scoped = read(&world.owner, &and(&path, &format!("workspace={MINE}"))).await;
            assert_eq!(limited, scoped, "GET {path}");
            assert!(limited["total"].as_u64() > Some(0), "GET {path}: {limited}");
        }
        let count = |page: Value| page["total"].as_u64().unwrap();
        let (_, mine) = world.get(&world.limited, path).await;
        let all = count(world.page(path).await);
        assert!(
            count(serde_json::from_str(&mine).unwrap()) < all,
            "GET {path}: the owner's total holds more than the first workspace's"
        );
    }
    // the choices of the workspace filter are the workspaces the key sees
    let choices = async |key: &str| -> Value {
        let (_, body) = world.get(key, "/reports").await;
        serde_json::from_str::<Value>(&body).unwrap()["workspaces"].clone()
    };
    let own = json!([{ "value": MINE, "count": 1 }]);
    assert_eq!(choices(&world.limited).await, own);
    assert_eq!(choices(&world.owner).await.as_array().unwrap().len(), 2);
}

/// The head of the answer to `path` for a client that takes gzip, and the
/// body as it came when the answer ends.
async fn raw(world: &World, path: &str, more: &str) -> (String, Vec<u8>) {
    let (addr, key) = (world.addr, world.owner.clone());
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: hub\r\nAuthorization: Bearer {key}\r\n\
        Accept-Encoding: gzip, br\r\n{more}Connection: close\r\n\r\n"
    );
    tokio::task::spawn_blocking(move || {
        let mut socket = TcpStream::connect(addr).unwrap();
        // NOTE: the stream never ends: its head is all there is to wait for
        socket
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        socket.write_all(request.as_bytes()).unwrap();
        let mut answer = Vec::new();
        let mut chunk = [0; 4096];
        while let Ok(read @ 1..) = socket.read(&mut chunk) {
            answer.extend_from_slice(&chunk[..read]);
            if answer.len() > 1 << 20 {
                break;
            }
        }
        let head = answer
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("a head");
        (
            String::from_utf8_lossy(&answer[..head]).to_lowercase(),
            answer[head + 4..].to_vec(),
        )
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn json_is_compressed_and_nothing_else() {
    let world = world("gzip").await;
    let gzipped = |head: &str| head.contains("content-encoding: gzip");
    let (head, _) = raw(&world, "/api/v1/projects", "").await;
    assert!(gzipped(&head), "{head}");
    assert!(
        head.contains("vary: ") && head.contains("accept-encoding"),
        "{head}"
    );
    // the live stream, whose first event a phone waits for
    let (head, body) = raw(&world, "/api/v1/stream", "").await;
    assert!(
        head.contains("text/event-stream") && !gzipped(&head),
        "{head}"
    );
    assert!(!body.is_empty(), "the first event came through");
    // a report's file, which a range may be asked of
    let report = format!("/api/v1/reports/{MINE}/{MINE}-report/file");
    let (head, _) = raw(&world, &report, "").await;
    assert!(
        head.starts_with("http/1.1 200") && !gzipped(&head),
        "{head}"
    );
}
