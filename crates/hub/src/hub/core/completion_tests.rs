//! What becomes of a machine's directory once it was asked for: the answer
//! of that machine alone, or the reason there is none.

use serde_json::json;
use tokio::sync::mpsc;

use super::{
    tests::{hub_on_navi, next},
    *,
};
use crate::completion::{Listed, PathEntry};

const DIR: &str = "/w/p/src";

/// Asks `navi` for the directory: what is awaited, and the id it was asked with.
async fn ask(
    hub: &Hub,
    navi: &mut mpsc::Receiver<ToCollector>,
) -> (tokio::task::JoinHandle<PathAnswer>, String) {
    let asker = hub.clone();
    let asking =
        tokio::spawn(async move { asker.path_ask("navi", DIR, "cl").await.expect("the hub") });
    match next(navi, |m| matches!(m, ToCollector::PathAsk { .. })).await {
        ToCollector::PathAsk { id, dir, name } => {
            assert_eq!((dir.as_str(), name.as_str()), (DIR, "cl"));
            (asking, id)
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_directory_is_answered_by_the_machine_asked_or_with_the_reason() {
    let (hub, mut navi, dir) = hub_on_navi("path-ask").await;
    let refused = async |host: &str| hub.path_ask(host, DIR, "").await.unwrap().unwrap_err();
    assert_eq!(refused("nobody").await, "no machine called nobody");
    let listed = |name: &str| {
        Some(Listed {
            real: DIR.into(),
            entries: vec![PathEntry {
                name: name.into(),
                dir: false,
            }],
            more: false,
        })
    };
    let answer = |host: &str, id: &str, listed: Option<Listed>| Cmd::PathAnswer {
        host: host.into(),
        id: id.into(),
        listed,
        error: None,
    };

    // another machine's answer under the same id is none
    let (asking, id) = ask(&hub, &mut navi).await;
    hub.send(answer("flat", &id, listed("theirs.ts")))
        .await
        .unwrap();
    hub.send(answer("navi", &id, listed("client.ts")))
        .await
        .unwrap();
    assert_eq!(asking.await.unwrap(), Ok(listed("client.ts")));

    // no such directory is an answer too
    let (asking, id) = ask(&hub, &mut navi).await;
    hub.send(answer("navi", &id, None)).await.unwrap();
    assert_eq!(asking.await.unwrap(), Ok(None));

    // a collector from before protocol 36 echoes the id of what it did not understand
    let (asking, id) = ask(&hub, &mut navi).await;
    let echo = json!({ "id": id });
    hub.send(Cmd::Unsupported {
        host: "navi".into(),
        kind: "path_ask".into(),
        echo: echo.as_object().unwrap().clone(),
    })
    .await
    .unwrap();
    let why = asking.await.unwrap().unwrap_err();
    assert!(why.contains("not supported"), "{why}");

    // the link ends before the answer: nobody waits for the deadline
    let (asking, _) = ask(&hub, &mut navi).await;
    hub.send(Cmd::CollectorClosed {
        host: "navi".into(),
        conn: 1,
    })
    .await
    .unwrap();
    assert_eq!(asking.await.unwrap(), Err("navi disconnected".into()));
    assert_eq!(refused("navi").await, "navi is not connected");
    let _ = std::fs::remove_dir_all(&dir);
}
