use super::*;
use crate::workspace::{ConflictReport, conflicts};

#[test]
fn traffic_cost_and_transfers_add_up_into_stats() {
    let c = crate::store::memory();
    let hour = 1_700_000_000_000 - (1_700_000_000_000 % HOUR_MS);
    let d = TrafficDelta {
        requests: 3,
        bytes_in: 1000,
        bytes_out: 20,
        ms: 90,
        failures: 1,
    };
    add_traffic(&c, "navi", hour, "push", &d, hour).unwrap();
    add_traffic(&c, "navi", hour, "push", &d, hour).unwrap();
    add_traffic(&c, "flat", hour, "fetch", &d, hour).unwrap();
    let cost = Cost {
        cpu_ms: 10,
        git_cpu_ms: 20,
        git_calls: 5,
        passes: 2,
        rss_kb: 30_000,
        watches: 7,
        ..Cost::default()
    };
    add_cost(&c, "navi", hour, &cost, hour).unwrap();
    add_cost(
        &c,
        "navi",
        hour,
        &Cost {
            rss_kb: 25_000,
            watches: 8,
            ..cost.clone()
        },
        hour + 1,
    )
    .unwrap();
    add_transfer(
        &c,
        &Transfer {
            host: "navi".into(),
            unit: "ts/u".into(),
            kind: "push".into(),
            bytes: 5 << 20,
            ms: 500,
            at: hour + 1,
        },
    )
    .unwrap();
    let now = hour + 2 * HOUR_MS;
    let s = stats(
        &c,
        now - DAY_MS,
        now,
        vec![RepoSize {
            unit: "ts/u".into(),
            bytes: 42,
        }],
        now,
        &|_| true,
    )
    .unwrap();
    assert_eq!((s.bucket_ms, s.hub_bytes, s.repos.len()), (HOUR_MS, 42, 1));
    let navi: Vec<&TrafficRow> = s.traffic.iter().filter(|t| t.host == "navi").collect();
    assert_eq!(navi.len(), 1);
    assert_eq!(
        (
            navi[0].requests,
            navi[0].bytes_in,
            navi[0].ms,
            navi[0].failures,
            navi[0].at
        ),
        (6, 2000, 180, 2, hour)
    );
    assert_eq!(s.cost.len(), 1);
    let cr = &s.cost[0];
    assert_eq!(
        (
            cr.cpu_ms,
            cr.git_cpu_ms,
            cr.git_calls,
            cr.passes,
            cr.rss_kb,
            cr.watches
        ),
        (20, 40, 10, 4, 30_000, 8),
        "counters add, the resident set keeps its peak, the watches their last value"
    );
    assert_eq!(s.transfers.len(), 1);
    assert_eq!((s.transfers[0].bytes, s.transfers[0].ms), (5 << 20, 500));
    // pushes and conflicts are counted over the units in sight
    for (unit, at) in [
        ("ts/u", hour + 2),
        ("ts/u", hour + 3),
        ("other/x", hour + 4),
    ] {
        add_push(&c, unit, "desk", false, 10, at).unwrap();
        let conflict = ConflictReport {
            path: at.to_string(),
            kind: "text".into(),
            ours: "x".into(),
            theirs: "y".into(),
            other_host: "laptop".into(),
            at,
        };
        conflicts::follow(&c, "desk", unit, &[conflict], at).unwrap();
    }
    let repos = || {
        vec![
            RepoSize {
                unit: "ts/u".into(),
                bytes: 42,
            },
            RepoSize {
                unit: "other/x".into(),
                bytes: 7,
            },
        ]
    };
    let counts = |s: &WorkspaceStats| {
        (
            s.pushes
                .iter()
                .map(|p| (p.pushes, p.bytes))
                .collect::<Vec<_>>(),
            s.conflicts.iter().map(|c| c.1).collect::<Vec<_>>(),
            s.transfers.len(),
            s.repos.len(),
        )
    };
    let all = stats(&c, now - DAY_MS, now, repos(), now, &|_| true).unwrap();
    assert_eq!(counts(&all), (vec![(3, 30)], vec![3], 1, 2));
    let some = stats(&c, now - DAY_MS, now, repos(), now, &|u| u == "ts/u").unwrap();
    assert_eq!(counts(&some), (vec![(2, 20)], vec![2], 1, 1));
    let other = stats(&c, now - DAY_MS, now, repos(), now, &|u| u == "other/x").unwrap();
    assert_eq!(counts(&other), (vec![(1, 10)], vec![1], 0, 1));
    assert_eq!(other.traffic.len(), all.traffic.len(), "the machines' own");
    // daily buckets beyond three days land on a local midnight
    let week = stats(&c, now - 7 * DAY_MS, now, Vec::new(), now, &|_| true).unwrap();
    assert_eq!(week.bucket_ms, DAY_MS);
    assert_eq!(week.traffic.len(), 2);
    assert!(
        week.traffic
            .iter()
            .all(|t| t.at <= hour && hour - t.at < DAY_MS)
    );
    // old rows go
    let after = hour + STATS_KEEP_MS + HOUR_MS;
    add_traffic(&c, "navi", after, "push", &d, after).unwrap();
    let later_now = hour + STATS_KEEP_MS + 2 * HOUR_MS;
    let later = stats(
        &c,
        later_now - DAY_MS,
        later_now,
        Vec::new(),
        later_now,
        &|_| true,
    )
    .unwrap();
    assert_eq!(later.traffic.len(), 1);
    let old: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM workspace_traffic WHERE hour = ?1",
            [hour],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(old, 0);
}

/// The hub keeps the pushes of a while and the last large transfers.
#[test]
fn old_pushes_and_transfers_go() {
    let c = crate::store::memory();
    let count = |table: &str| -> i64 {
        let sql = format!("SELECT count(*) FROM {table}");
        c.query_row(&sql, [], |r| r.get(0)).unwrap()
    };
    add_push(&c, "ts/u", "navi", false, 1, 5).unwrap();
    add_push(&c, "ts/u", "navi", true, 1, 5 + PUSHES_KEEP_MS).unwrap();
    assert_eq!(count("workspace_pushes"), 2);
    add_push(&c, "ts/u", "navi", true, 1, 6 + PUSHES_KEEP_MS).unwrap();
    assert_eq!(count("workspace_pushes"), 2);
    let transfer = |at: i64| Transfer {
        host: "navi".into(),
        unit: "ts/u".into(),
        kind: "fetch".into(),
        bytes: 1 << 20,
        ms: 9,
        at,
    };
    for at in 0..TRANSFERS_KEEP + 5 {
        add_transfer(&c, &transfer(at)).unwrap();
    }
    assert_eq!(count("workspace_transfers"), TRANSFERS_KEEP);
}
