use std::collections::HashMap;

use super::*;
use crate::workspace::{ConflictReport, Ignored, coverage};

/// A database with three machines that report.
fn conn() -> Connection {
    let conn = crate::store::memory();
    conn.execute_batch(
        "INSERT INTO machines (name, created_at, updated_at)
            VALUES ('navi', 1, 1), ('flat', 1, 1), ('krup', 1, 1);",
    )
    .unwrap();
    conn
}

fn seen_unit(unit: &str, size: u64, selected: bool) -> SeenUnit {
    SeenUnit {
        unit: unit.into(),
        kind: UnitKind::Git,
        size,
        selected,
        excluded: BTreeMap::new(),
        unsyncable: None,
    }
}

#[test]
fn config_units_and_setup() {
    let c = conn();
    let (cfg, v) = load_config(&c).unwrap();
    assert_eq!((v, cfg.depth), (0, 2));
    let cfg = WorkspaceConfig {
        include: vec!["ts/*".into()],
        exclude: vec!["ts/nixpkgs".into()],
        auto_include_mb: 1,
        ..WorkspaceConfig::default()
    };
    assert_eq!(save_config(&c, &cfg, 1).unwrap(), 1);
    assert_eq!(load_config(&c).unwrap().1, 1);

    // what a host sees: small selected → included, big → waiting, unselected → nothing
    let changed = seen(
        &c,
        "navi",
        &[
            seen_unit("ts/small", 100, true),
            seen_unit("ts/big", 5 << 20, true),
            seen_unit("ts/nixpkgs", 100, false),
            seen_unit("other/x", 100, false),
        ],
        2,
        Travels::UNITS,
    )
    .unwrap();
    assert!(changed);
    let rows = units(&c).unwrap();
    let states: Vec<(&str, Standing)> = rows.iter().map(|u| (u.unit.as_str(), u.state)).collect();
    assert_eq!(
        states,
        [
            ("ts/big", Standing::Waiting),
            ("ts/small", Standing::Included)
        ]
    );
    let s1 = current(&c).unwrap();
    assert_eq!(s1.units.keys().collect::<Vec<_>>(), ["ts/small"]);
    let new = new_dirs(&c, &s1.config).unwrap();
    let listed: Vec<(&str, &str)> = new
        .iter()
        .map(|n| (n.unit.as_str(), n.state.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            ("other/x", "excluded"),
            ("ts/big", "waiting"),
            ("ts/nixpkgs", "excluded")
        ]
    );
    // the same report again changes nothing
    assert!(
        !seen(
            &c,
            "navi",
            &[seen_unit("ts/small", 100, true)],
            3,
            Travels::UNITS
        )
        .unwrap()
    );

    // the owner includes the big one and ignores the excluded one
    assert_eq!(
        unit_op(
            &c,
            "ts/big",
            &UnitOp {
                op: "include".into(),
                value: None
            },
            4
        )
        .unwrap(),
        Ok(true)
    );
    assert_eq!(
        unit_op(
            &c,
            "other/x",
            &UnitOp {
                op: "include".into(),
                value: None
            },
            4
        )
        .unwrap(),
        Ok(true)
    );
    assert_eq!(
        unit_op(
            &c,
            "ts/nixpkgs",
            &UnitOp {
                op: "ignore".into(),
                value: None
            },
            4
        )
        .unwrap(),
        Ok(true)
    );
    let setup2 = current(&c).unwrap();
    assert!(setup2.version > s1.version);
    assert_eq!(
        setup2.units.keys().collect::<Vec<_>>(),
        ["other/x", "ts/big", "ts/small"],
        "an override wins over the globs"
    );
    assert!(
        unit_op(
            &c,
            "ts/small",
            &UnitOp {
                op: "pause".into(),
                value: None
            },
            5
        )
        .unwrap()
        .is_ok()
    );
    assert!(current(&c).unwrap().config.units["ts/small"].paused);
    let over = UnitOverride {
        sync_ignored: vec![Ignored {
            pattern: "node_modules".into(),
            quiescent: false,
        }],
        ..Default::default()
    };
    assert!(
        unit_op(
            &c,
            "ts/small",
            &UnitOp {
                op: "override".into(),
                value: Some(over.clone())
            },
            6
        )
        .unwrap()
        .is_ok()
    );
    assert_eq!(current(&c).unwrap().config.units["ts/small"], over);
    assert!(
        unit_op(
            &c,
            "../x",
            &UnitOp {
                op: "include".into(),
                value: None
            },
            7
        )
        .unwrap()
        .is_err()
    );

    // refs after pushes: moved hosts, versions, events
    let mut refs1 = BTreeMap::new();
    refs1.insert("navi".to_owned(), "a".repeat(40));
    let now = crate::util::now_ms();
    let (moved, v1) = set_refs(&c, "ts/small", &refs1, "navi", 1000, now).unwrap();
    assert_eq!((moved, v1), (vec!["navi".to_owned()], 1));
    refs1.insert("flat".to_owned(), "b".repeat(40));
    let (moved, v2) = set_refs(&c, "ts/small", &refs1, "flat", 10, now + 1).unwrap();
    assert_eq!((moved, v2), (vec!["flat".to_owned()], 2));
    let (moved, v3) = set_refs(&c, "ts/small", &refs1, "flat", 10, now + 2).unwrap();
    assert!(moved.is_empty() && v3 == 3);
    assert_eq!(refs(&c).unwrap()["ts/small"]["flat"], "b".repeat(40));
    let left = BTreeMap::from([("navi".to_owned(), "a".repeat(40))]);
    let (moved, v4) = set_refs(&c, "ts/small", &left, "navi", 10, now + 3).unwrap();
    assert!(moved.is_empty() && v4 == 4);
    assert_eq!(refs(&c).unwrap()["ts/small"], left, "flat's ref is gone");
    let (_, v5) = set_refs(&c, "ts/small", &refs1, "flat", 10, now + 4).unwrap();
    assert_eq!(v5, 5);
    assert_eq!(traffic::growth(&c, 1, &|_| true).unwrap().len(), 1);
    assert_eq!(hosts(&c).unwrap(), ["flat", "navi"]);
}

#[test]
fn unsyncable_directories_never_travel_and_leave_the_setup() {
    let c = conn();
    save_config(&c, &WorkspaceConfig::default(), 1).unwrap();
    // included first (a plain repository), then found to be a linked worktree
    assert!(
        seen(
            &c,
            "navi",
            &[seen_unit("ts/wt", 100, true)],
            2,
            Travels::UNITS
        )
        .unwrap()
    );
    assert_eq!(
        current(&c).unwrap().units.keys().collect::<Vec<_>>(),
        ["ts/wt"]
    );
    let mut wt = seen_unit("ts/wt", 100, false);
    wt.unsyncable = Some("a linked worktree of /r/ts/main".into());
    assert!(
        seen(&c, "navi", &[wt.clone()], 3, Travels::UNITS).unwrap(),
        "the setup changed"
    );
    assert!(current(&c).unwrap().units.is_empty());
    assert!(!seen(&c, "navi", &[wt.clone()], 4, Travels::UNITS).unwrap());
    let new = new_dirs(&c, &WorkspaceConfig::default()).unwrap();
    assert_eq!(new.len(), 1);
    assert_eq!(new[0].state, "unsyncable");
    assert_eq!(
        new[0].reason.as_deref(),
        Some("a linked worktree of /r/ts/main")
    );
    // a brand-new one on another host is never included
    let mut other = seen_unit("ts/wt2", 100, false);
    other.unsyncable = Some("a linked worktree of /r/ts/main".into());
    assert!(!seen(&c, "flat", &[other], 5, Travels::UNITS).unwrap());
    assert!(
        units(&c)
            .unwrap()
            .iter()
            .all(|u| u.state == Standing::Unsyncable)
    );
    let cov = coverage::coverage(&c, &WorkspaceConfig::default(), &HashMap::new(), 0, &|_| {
        true
    })
    .unwrap();
    assert!(cov.units.iter().all(|u| u.status == "unsyncable"));
}

/// A worktree a machine offers becomes a unit only where the hub lets
/// worktrees travel; a machine that does not sync them leaves it to
/// those that do; rows from before worktrees travelled are decided
/// anew, and the owner's "ignore" stands.
#[test]
fn offered_worktrees_travel_only_where_the_hub_lets_them() {
    let wt = "ts/app/.claude/worktrees/fix";
    let offered = |unit: &str| SeenUnit {
        kind: UnitKind::Worktree,
        ..seen_unit(unit, 100, true)
    };
    let left_out = |unit: &str| SeenUnit {
        unsyncable: Some("worktree sync is off on this machine".into()),
        ..offered(unit)
    };
    let state = |c: &Connection| {
        units(c)
            .unwrap()
            .into_iter()
            .find(|u| u.unit == wt)
            .map(|u| (u.kind, u.state))
    };

    // the hub's switch off: seen, never a unit, with the reason
    let c = conn();
    save_config(&c, &WorkspaceConfig::default(), 1).unwrap();
    assert!(!seen(&c, "navi", &[offered(wt)], 2, Travels::UNITS).unwrap());
    assert_eq!(state(&c), Some((UnitKind::Worktree, Standing::Unsyncable)));
    let new = new_dirs(&c, &WorkspaceConfig::default()).unwrap();
    assert_eq!(
        new[0].reason.as_deref(),
        Some("worktree sync is off on the hub")
    );
    // … on: the next report of a machine that syncs them includes it
    assert!(seen(&c, "navi", &[offered(wt)], 3, Travels::BOTH).unwrap());
    assert_eq!(
        current(&c).unwrap().units,
        BTreeMap::from([(wt.to_owned(), UnitKind::Worktree)])
    );
    assert!(!seen(&c, "navi", &[offered(wt)], 4, Travels::BOTH).unwrap());
    // a machine with a worktree of that name that does not sync them
    assert!(!seen(&c, "flat", &[left_out(wt)], 5, Travels::BOTH).unwrap());
    assert_eq!(state(&c), Some((UnitKind::Worktree, Standing::Included)));
    // the owner's ignore stands against further offers
    let ignore = UnitOp {
        op: "ignore".into(),
        value: None,
    };
    unit_op(&c, wt, &ignore, 6).unwrap().unwrap();
    assert!(!seen(&c, "navi", &[offered(wt)], 7, Travels::BOTH).unwrap());
    assert_eq!(state(&c), Some((UnitKind::Worktree, Standing::Ignored)));
    // an id that is no worktree's place is not taken as one
    assert!(!seen(&c, "navi", &[offered("ts/app")], 8, Travels::BOTH).unwrap());
    assert!(units(&c).unwrap().iter().all(|u| u.unit != "ts/app"));

    // a row from before worktrees travelled: included as a repository
    let c = conn();
    save_config(&c, &WorkspaceConfig::default(), 1).unwrap();
    assert!(seen(&c, "navi", &[seen_unit(wt, 100, true)], 2, Travels::BOTH).unwrap());
    assert_eq!(state(&c), Some((UnitKind::Git, Standing::Included)));
    // a machine that leaves it out takes it from the setup …
    assert!(seen(&c, "flat", &[left_out(wt)], 3, Travels::BOTH).unwrap());
    assert!(current(&c).unwrap().units.is_empty());
    // … and one that offers it brings it back as a worktree
    assert!(seen(&c, "navi", &[offered(wt)], 4, Travels::BOTH).unwrap());
    assert_eq!(state(&c), Some((UnitKind::Worktree, Standing::Included)));
}

/// Where worktrees alone travel, a repository or a plain directory a
/// machine reports is not even recorded, and an offered worktree is a
/// unit.
#[test]
fn worktrees_alone_make_no_other_units() {
    let c = conn();
    save_config(&c, &WorkspaceConfig::default(), 1).unwrap();
    let wt = SeenUnit {
        kind: UnitKind::Worktree,
        ..seen_unit("work/app/.claude/worktrees/fix", 100, true)
    };
    let list = [seen_unit("work/app", 100, true), wt];
    assert!(seen(&c, "navi", &list, 2, Travels::WORKTREES).unwrap());
    assert_eq!(
        current(&c).unwrap().units,
        BTreeMap::from([(
            "work/app/.claude/worktrees/fix".to_owned(),
            UnitKind::Worktree
        )])
    );
    assert_eq!(units(&c).unwrap().len(), 1, "the repository has no row");
    assert!(
        new_dirs(&c, &WorkspaceConfig::default())
            .unwrap()
            .is_empty()
    );
}

fn offered(unit: &str) -> SeenUnit {
    SeenUnit {
        kind: UnitKind::Worktree,
        ..seen_unit(unit, 100, true)
    }
}

/// A worktree included for navi, with a chain of each of `hosts` on
/// the hub.
fn travelling(c: &Connection, wt: &str, hosts: &[&str]) {
    save_config(c, &WorkspaceConfig::default(), 1).unwrap();
    assert!(seen(c, "navi", &[offered(wt)], 2, Travels::BOTH).unwrap());
    let chains: BTreeMap<String, String> = hosts
        .iter()
        .map(|host| ((*host).to_owned(), "a".repeat(40)))
        .collect();
    set_refs(c, wt, &chains, "navi", 10, 3).unwrap();
}

/// A worktree a machine says it removed leaves the setup at once and
/// is listed as removed while another machine holds a copy: each
/// answers "gone" or why its copy stays. Whatever is seen at its
/// place meanwhile changes nothing; once nobody holds it, it is
/// forgotten and a worktree of that name starts anew.
#[test]
fn a_removed_worktree_waits_for_every_copy_then_is_forgotten() {
    let wt = "ts/app/.claude/worktrees/fix";
    let c = conn();
    travelling(&c, wt, &["navi", "flat", "krup"]);
    let said = |c: &Connection, host: &str, what: Leaving| {
        left(c, host, &[(wt.to_owned(), what)], 9).unwrap()
    };
    let kept = || Leaving::Kept("it holds 1 changed file(s)".into());

    // a copy kept of a worktree that travels is no removal
    assert_eq!(said(&c, "flat", kept()), Left::default());
    assert!(current(&c).unwrap().units.contains_key(wt));

    // navi removed it: out of the setup, the two others hold a copy
    let first = said(&c, "navi", Leaving::Gone);
    assert_eq!((first.changed, first.purged.len()), (true, 0));
    let now = current(&c).unwrap();
    assert!(!now.units.contains_key(wt));
    let removal = &now.removed[wt];
    assert_eq!((removal.by.as_str(), removal.at), ("navi", 9));
    assert_eq!(
        removal.holders,
        BTreeMap::from([("flat".to_owned(), None), ("krup".to_owned(), None)])
    );
    assert_eq!(said(&c, "navi", Leaving::Gone), Left::default());

    // flat keeps its copy and says why, once
    assert!(said(&c, "flat", kept()).changed);
    assert_eq!(said(&c, "flat", kept()), Left::default());
    assert_eq!(
        current(&c).unwrap().removed[wt].holders["flat"].as_deref(),
        Some("it holds 1 changed file(s)")
    );

    // what the machines see at its place leaves it removed: the kept
    // copy, and a worktree navi made anew under the name
    let kept_copy = SeenUnit {
        unsyncable: Some("removed on navi, kept here: it holds 1 changed file(s)".into()),
        ..offered(wt)
    };
    assert!(!seen(&c, "flat", &[kept_copy], 10, Travels::BOTH).unwrap());
    assert!(!seen(&c, "navi", &[offered(wt)], 11, Travels::BOTH).unwrap());
    assert!(!current(&c).unwrap().units.contains_key(wt));
    let listed = new_dirs(&c, &WorkspaceConfig::default()).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].state.as_str(), listed[0].hosts.join(",")),
        ("removed", "flat,navi".to_owned())
    );
    assert!(
        listed[0]
            .reason
            .as_deref()
            .is_some_and(|why| why.starts_with("removed on navi, kept here")),
        "{:?}",
        listed[0].reason
    );
    let cov = coverage::coverage(&c, &WorkspaceConfig::default(), &HashMap::new(), 0, &|_| {
        true
    })
    .unwrap();
    assert_eq!(cov.units[0].status, "removed");

    // a conflict open in it goes with it
    let conflict = ConflictReport {
        path: "a.txt".into(),
        kind: "text".into(),
        ours: "1".repeat(40),
        theirs: "2".repeat(40),
        other_host: "navi".into(),
        at: 11,
    };
    conflicts::follow(&c, "flat", wt, &[conflict], 11).unwrap();

    // krup's copy went, then flat's: forgotten
    let third = said(&c, "krup", Leaving::Gone);
    assert_eq!((third.changed, third.purged.len()), (true, 0));
    let last = said(&c, "flat", Leaving::Gone);
    assert_eq!(last.purged, [wt]);
    assert!(current(&c).unwrap().removed.is_empty());
    assert!(units(&c).unwrap().iter().all(|u| u.unit != wt));
    assert!(!refs(&c).unwrap().contains_key(wt));
    assert!(conflicts::open(&c).unwrap().is_empty());

    // the worktree navi made under the name is a unit of its own now
    assert!(seen(&c, "navi", &[offered(wt)], 12, Travels::BOTH).unwrap());
    assert_eq!(current(&c).unwrap().units[wt], UnitKind::Worktree);
    assert!(current(&c).unwrap().removed.is_empty());
}

/// Only the machines that may hold a copy are waited for: those with
/// a chain on the hub and those offering a worktree at its place. A
/// removal nobody else holds is forgotten at once, the owner's
/// "include" brings a removed worktree back, and a machine that was
/// forgotten is not waited for.
#[test]
fn a_removal_waits_only_for_those_that_may_hold_a_copy() {
    let wt = "ts/app/.claude/worktrees/fix";
    let gone =
        |c: &Connection, host: &str| left(c, host, &[(wt.to_owned(), Leaving::Gone)], 9).unwrap();

    // nothing pushed, nobody else sees it
    let c = conn();
    travelling(&c, wt, &[]);
    assert_eq!(gone(&c, "navi").purged, [wt]);
    assert!(units(&c).unwrap().is_empty());

    // a machine that offers a worktree at its place holds one too
    let c = conn();
    travelling(&c, wt, &["navi"]);
    assert!(!seen(&c, "krup", &[offered(wt)], 4, Travels::BOTH).unwrap());
    let off = SeenUnit {
        unsyncable: Some("worktree sync is off on this machine".into()),
        ..offered(wt)
    };
    assert!(!seen(&c, "flat", &[off], 5, Travels::BOTH).unwrap());
    assert!(gone(&c, "navi").purged.is_empty());
    assert_eq!(
        current(&c).unwrap().removed[wt]
            .holders
            .keys()
            .collect::<Vec<_>>(),
        ["krup"]
    );

    // the owner includes it again: the copies that are left travel
    let include = UnitOp {
        op: "include".into(),
        value: None,
    };
    assert_eq!(unit_op(&c, wt, &include, 10).unwrap(), Ok(true));
    let back = current(&c).unwrap();
    assert!(back.units.contains_key(wt) && back.removed.is_empty());
    assert_eq!(gone(&c, "krup").purged.len(), 0, "a removal of its own");
    assert_eq!(current(&c).unwrap().removed[wt].by, "krup");

    // a machine that was forgotten is not waited for
    let c = conn();
    travelling(&c, wt, &["navi", "krup"]);
    assert!(gone(&c, "navi").purged.is_empty());
    assert_eq!(forget_holder(&c, "flat", 10).unwrap(), Left::default());
    let forgotten = forget_holder(&c, "krup", 11).unwrap();
    assert_eq!((forgotten.changed, forgotten.purged.len()), (true, 1));

    // a report of anything that is no travelling worktree changes nothing
    let c = conn();
    travelling(&c, wt, &["navi"]);
    assert!(
        seen(
            &c,
            "navi",
            &[offered(wt), seen_unit("ts/app", 100, true)],
            4,
            Travels::BOTH
        )
        .unwrap()
    );
    for unit in ["ts/app", "ts/none/.claude/worktrees/x", "../x"] {
        let said = left(&c, "navi", &[(unit.to_owned(), Leaving::Gone)], 9).unwrap();
        assert_eq!(said, Left::default(), "{unit}");
    }
    assert_eq!(current(&c).unwrap().units.len(), 2);
}

/// A worktree made and taken away before anything of it reached the
/// hub leaves no row for the other machines to chase; one that was
/// pushed stays until its removal is reported.
#[test]
fn a_worktree_nobody_sees_and_nothing_was_pushed_for_is_dropped() {
    let (never, pushed) = (
        "ts/app/.claude/worktrees/never",
        "ts/app/.claude/worktrees/pushed",
    );
    let c = conn();
    save_config(&c, &WorkspaceConfig::default(), 1).unwrap();
    let both = [offered(never), offered(pushed)];
    assert!(seen(&c, "navi", &both, 2, Travels::BOTH).unwrap());
    let chain = BTreeMap::from([("navi".to_owned(), "a".repeat(40))]);
    set_refs(&c, pushed, &chain, "navi", 10, 3).unwrap();
    assert!(!seen(&c, "flat", &[offered(never)], 4, Travels::BOTH).unwrap());
    // navi no longer has either; flat still has the first
    assert!(!seen(&c, "navi", &[], 5, Travels::BOTH).unwrap());
    assert_eq!(current(&c).unwrap().units.len(), 2);
    assert!(
        seen(&c, "flat", &[], 6, Travels::BOTH).unwrap(),
        "the setup changed"
    );
    assert_eq!(
        current(&c).unwrap().units.keys().collect::<Vec<_>>(),
        [pushed]
    );

    // where the hub's switch is off the rows of worktrees that are gone go too
    let c = conn();
    save_config(&c, &WorkspaceConfig::default(), 1).unwrap();
    assert!(!seen(&c, "navi", &[offered(never)], 2, Travels::UNITS).unwrap());
    assert_eq!(units(&c).unwrap().len(), 1);
    assert!(!seen(&c, "navi", &[], 3, Travels::UNITS).unwrap());
    assert!(units(&c).unwrap().is_empty());
}

/// A machine that was forgotten is in no list, holds nothing up, and is
/// back with its next report.
#[test]
fn a_forgotten_machine_is_nowhere_until_it_reports_again() {
    let (wt, next) = (
        "ts/app/.claude/worktrees/fix",
        "ts/app/.claude/worktrees/next",
    );
    let c = conn();
    travelling(&c, wt, &["navi", "krup"]);
    seen(
        &c,
        "krup",
        &[seen_unit("ts/app", 9, true)],
        4,
        Travels::BOTH,
    )
    .unwrap();
    let listed = || -> Vec<String> {
        let dirs = coverage::coverage(&c, &WorkspaceConfig::default(), &HashMap::new(), 0, &|_| {
            true
        });
        let hosts = dirs.unwrap().hosts;
        hosts.into_iter().map(|h| h.host).collect()
    };
    assert_eq!(
        (hosts(&c).unwrap(), listed()),
        (vec!["krup".into(), "navi".into()], listed())
    );
    assert_eq!(listed(), ["krup", "navi"]);
    machines::forget(&c, "krup", 5).unwrap();
    assert_eq!(
        (hosts(&c).unwrap(), listed()),
        (vec!["navi".into()], vec!["navi".into()])
    );

    // its chain is on the hub still: a worktree removed now does not wait for it
    let chains = BTreeMap::from(["navi", "krup"].map(|host| (host.to_owned(), "b".repeat(40))));
    seen(&c, "navi", &[offered(wt), offered(next)], 6, Travels::BOTH).unwrap();
    set_refs(&c, next, &chains, "navi", 10, 7).unwrap();
    let gone = left(&c, "navi", &[(next.to_owned(), Leaving::Gone)], 8).unwrap();
    assert_eq!(gone.purged, [next]);

    // back: what it reports counts again
    c.execute(
        "UPDATE machines SET removed_at = NULL, updated_at = 9 WHERE name = 'krup'",
        [],
    )
    .unwrap();
    seen(&c, "krup", &[offered(wt)], 9, Travels::BOTH).unwrap();
    assert_eq!(listed(), ["krup", "navi"]);
}

/// A project that was removed takes its worktrees' units with it, and
/// nothing of one that is called nearly the same.
#[test]
fn a_removed_projects_units_go_and_no_others() {
    let c = conn();
    save_config(&c, &WorkspaceConfig::default(), 1).unwrap();
    let (mine, other) = (
        "ts/my_app/.claude/worktrees/fix",
        "ts/my-app/.claude/worktrees/fix",
    );
    let list = [
        seen_unit("ts/my_app", 1, true),
        seen_unit("ts/my-app", 1, true),
        offered(mine),
        offered(other),
    ];
    seen(&c, "navi", &list, 2, Travels::BOTH).unwrap();
    let chain = BTreeMap::from([("navi".to_owned(), "a".repeat(40))]);
    for unit in [mine, other] {
        set_refs(&c, unit, &chain, "navi", 10, 3).unwrap();
        let conflict = ConflictReport {
            path: "a.txt".into(),
            kind: "text".into(),
            ours: "1".repeat(40),
            theirs: "2".repeat(40),
            other_host: "flat".into(),
            at: 4,
        };
        conflicts::follow(&c, "navi", unit, &[conflict], 4).unwrap();
    }
    // one of its worktrees is on its way out, with a machine that holds it
    seen(&c, "flat", &[offered(mine)], 5, Travels::BOTH).unwrap();
    left(&c, "navi", &[(mine.to_owned(), Leaving::Gone)], 6).unwrap();
    assert_eq!(removed(&c).unwrap()[mine].holders.len(), 1);

    forget_unit(&c, "ts/my_app", 7).unwrap();
    let units: Vec<String> = units(&c).unwrap().into_iter().map(|u| u.unit).collect();
    assert_eq!(units, ["ts/my-app", other]);
    assert!(removed(&c).unwrap().is_empty());
    assert_eq!(refs(&c).unwrap().into_keys().collect::<Vec<_>>(), [other]);
    let open = conflicts::open(&c).unwrap();
    assert_eq!(
        open.iter().map(|c| c.unit.as_str()).collect::<Vec<_>>(),
        [other]
    );
    let seen: Vec<String> = c
        .prepare("SELECT DISTINCT unit FROM workspace_seen ORDER BY unit")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(seen, ["ts/my-app", other]);
    for no in [mine, "../x"] {
        assert!(forget_unit(&c, no, 8).is_err(), "{no}");
    }
}
