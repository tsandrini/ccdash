//! New project over HTTP: what every machine has under the name is seen
//! before anything becomes a project.

use super::*;

/// The machines' parts in a new project of `acme`.
fn project(name: &str, machines: Value) -> Value {
    json!({ "workspace": "acme", "name": name, "machines": machines })
}

impl World {
    /// `acme` in `~/code/acme` of each of `hosts`, all of them there.
    async fn acme(&self, hosts: &[&str]) {
        let parts: serde_json::Map<String, Value> = hosts
            .iter()
            .map(|host| ((*host).to_owned(), json!({ "do": "make" })))
            .collect();
        let body = json!({ "on": hosts[0], "directory": "~/code/acme", "machines": parts });
        let (status, made) = self.post("/manage/workspaces", body).await;
        assert_eq!(status, 201, "{made}");
        for host in hosts {
            self.until("acme", host, "in_use").await;
        }
    }

    fn at(&self, host: &str, name: &str) -> PathBuf {
        self.home(host).join("code/acme").join(name)
    }

    async fn checked(&self, name: &str, on: &str) -> Value {
        let path = format!("/manage/project-check?workspace=acme&name={name}&on={on}");
        let (status, said) = self.get(&path).await;
        assert_eq!(status, 200, "{said}");
        said
    }

    /// What `host` last reported to have under `acme`.
    async fn reports(&self, host: &str, names: &[&str]) {
        let names = names.iter().map(|n| (*n).to_owned()).collect();
        self.hub
            .send(Cmd::Dirs {
                host: host.into(),
                dirs: [("acme".to_owned(), names)].into(),
            })
            .await
            .unwrap();
    }
}

/// The machine `host` of a check, by what the panel goes by.
fn on(said: &Value, host: &str) -> Value {
    let all = said["machines"].as_array().unwrap();
    all.iter().find(|m| m["host"] == host).cloned().unwrap()
}

fn git(at: &std::path::Path, args: &[&str]) {
    let done = std::process::Command::new("git")
        .arg("-C")
        .arg(at)
        .args(args)
        .status()
        .unwrap();
    assert!(done.success(), "git {args:?}");
}

#[tokio::test]
async fn every_machine_is_asked_before_a_project_is_made() {
    let w = World::new("new-project").await;
    let _desk = w.machine("desk").await;
    let _lap = w.machine("lap").await;
    let _off = w.machine("off").await;
    w.acme(&["desk", "lap", "off"]).await;
    // NOTE: no report names it: the machine itself is asked
    fs::create_dir_all(w.at("lap", "shop")).unwrap();
    w.away("off").await;
    let _pi = w.machine("pi").await;

    let said = w.checked("shop", "desk").await;
    let state = |host: &str| on(&said, host)["state"].as_str().unwrap().to_owned();
    assert_eq!(
        (state("desk"), state("lap"), state("off")),
        ("not_there".into(), "there".into(), "waiting".into())
    );
    assert_eq!(
        (&said["standing"], &said["without"]),
        (&json!("none"), &json!(["pi"]))
    );
    assert_eq!(on(&said, "off")["problem"], "not connected");
    let said = w.checked("no%20spaces", "desk").await;
    assert!(said["problem"].is_string() && said["machines"] == json!([]));

    // what the machines are not as the request has them is refused, and nothing is made
    for (machines, status, why) in [
        (json!({}), 422, "needs a machine"),
        (json!({ "desk": "make" }), 409, "lap has a directory shop"),
        (json!({ "desk": "use" }), 409, "desk has no directory shop"),
        (json!({ "lap": "make" }), 409, "already"),
        (json!({ "off": "make", "lap": "use" }), 409, "not connected"),
        (json!({ "pi": "make" }), 409, "acme is not on pi"),
    ] {
        let (got, said) = w
            .refused("/manage/projects", project("shop", machines.clone()))
            .await;
        assert_eq!(got, status, "{machines}: {said}");
        assert!(said.contains(why), "{machines}: {said}");
    }
    assert!(!w.at("desk", "shop").exists());

    // the owner says that lap's is it, and desk gets a repository of its own
    let parts = json!({ "lap": "use", "desk": "make" });
    let (status, made) = w.post("/manage/projects", project("shop", parts)).await;
    assert_eq!(status, 201, "{made}");
    assert!(on(&made, "desk")["done"].is_string(), "{made}");
    assert_eq!(on(&made, "lap")["done"], Value::Null);
    assert!(w.at("desk", "shop/.git").exists());
    assert!(!w.at("lap", "shop/.git").exists(), "taken as it is");
    let (status, said) = w
        .refused("/manage/projects", project("shop", json!({ "lap": "use" })))
        .await;
    assert!(
        status == 409 && said.contains("has a project shop already"),
        "{said}"
    );
    assert_eq!(w.checked("shop", "desk").await["standing"], "listed");
}

#[tokio::test]
async fn a_machine_that_is_off_counts_by_what_it_last_said() {
    let w = World::new("new-project-off").await;
    let _desk = w.machine("desk").await;
    let _lap = w.machine("lap").await;
    w.acme(&["desk", "lap"]).await;
    w.reports("lap", &["shop"]).await;
    w.away("lap").await;
    let said = w.checked("shop", "desk").await;
    assert_eq!(on(&said, "lap")["state"], "there");
    assert_eq!(on(&said, "lap")["connected"], false);
    let make = json!({ "desk": "make" });
    let (status, said) = w
        .refused("/manage/projects", project("shop", make.clone()))
        .await;
    assert!(
        status == 409 && said.contains("lap has a directory shop"),
        "{said}"
    );
    // what it never said is not known: the project is made
    let (status, made) = w.post("/manage/projects", project("cart", make)).await;
    assert_eq!(status, 201, "{made}");
}

#[tokio::test]
async fn two_machines_repositories_are_told_apart() {
    let w = World::new("new-project-alike").await;
    let _desk = w.machine("desk").await;
    let _lap = w.machine("lap").await;
    w.acme(&["desk", "lap"]).await;
    for host in ["desk", "lap"] {
        fs::create_dir_all(w.at(host, "shop")).unwrap();
    }
    let alike = |said: &Value| on(said, "lap")["alike"].clone();
    let unknown = json!({ "host": "desk", "same": null });
    assert_eq!(alike(&w.checked("shop", "desk").await), unknown);
    for (host, url) in [
        ("desk", "git@github.com:me/shop.git"),
        ("lap", "https://github.com/me/shop"),
    ] {
        git(&w.at(host, "shop"), &["init", "-q"]);
        git(&w.at(host, "shop"), &["config", "remote.origin.url", url]);
    }
    let same = |same: bool| json!({ "host": "desk", "same": same });
    assert_eq!(alike(&w.checked("shop", "desk").await), same(true));
    let other = ["config", "remote.origin.url", "https://github.com/you/shop"];
    git(&w.at("lap", "shop"), &other);
    assert_eq!(alike(&w.checked("shop", "desk").await), same(false));
}

#[tokio::test]
async fn the_sync_brings_a_project_to_the_other_machines() {
    let w = World::with("new-project-synced", true).await;
    let _desk = w.synced("desk").await;
    let _lap = w.synced("lap").await;
    let _solo = w.machine("solo").await;
    w.acme(&["desk", "solo"]).await;
    w.until("acme", "lap", "arriving").await;
    fs::create_dir_all(w.home("lap").join("code/acme")).unwrap();
    w.post("/manage/workspaces/acme/look", json!({})).await;
    w.until("acme", "lap", "in_use").await;

    let said = w.checked("shop", "desk").await;
    assert_eq!(on(&said, "desk")["sync"]["unit"], "acme/shop");
    assert_eq!(
        on(&said, "lap")["sync"]["unit"],
        on(&said, "desk")["sync"]["unit"]
    );
    assert!(on(&said, "solo")["sync"]["why"].is_string(), "{said}");
    // two of one directory would be two repositories in it
    let both = json!({ "desk": "make", "lap": "make" });
    let (status, said) = w.refused("/manage/projects", project("shop", both)).await;
    assert!(
        status == 422 && said.contains("workspace sync brings it"),
        "{said}"
    );
    // the same directory by the sync needs no word
    fs::create_dir_all(w.at("lap", "shop")).unwrap();
    fs::create_dir_all(w.at("desk", "shop")).unwrap();
    let said = w.checked("shop", "desk").await;
    assert_eq!(on(&said, "lap")["alike"]["same"], true);
    let body = project("shop", json!({ "desk": "use" }));
    let (status, made) = w.post("/manage/projects", body).await;
    assert_eq!(status, 201, "{made}");
}

#[tokio::test]
async fn the_directories_offered_are_the_ones_there_now() {
    let w = World::new("new-project-directories").await;
    let _desk = w.machine("desk").await;
    w.acme(&["desk"]).await;
    w.reports("desk", &["gone"]).await;
    fs::create_dir_all(w.at("desk", "shop/.git")).unwrap();
    fs::create_dir_all(w.at("desk", "with space")).unwrap();
    let (status, said) = w.get("/manage/directories/acme?host=desk").await;
    assert_eq!(status, 200, "{said}");
    assert_eq!(
        said["directories"],
        json!([{ "name": "shop", "standing": "none", "git": true }])
    );
    assert_eq!(said["unfit"], 1);
}
