use super::*;
use crate::workspace::{
    Ignored,
    git::{Opts, Repo},
    snapshot::Meta,
};

fn conn() -> Connection {
    crate::store::memory()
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
    let mut c = conn();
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
        &mut c,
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
    let states: Vec<(&str, &str)> = rows
        .iter()
        .map(|u| (u.unit.as_str(), u.state.as_str()))
        .collect();
    assert_eq!(states, [("ts/big", "waiting"), ("ts/small", "included")]);
    let s1 = setup(&c).unwrap();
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
            &mut c,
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
    let setup2 = setup(&c).unwrap();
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
    assert!(setup(&c).unwrap().config.units["ts/small"].paused);
    let over = super::super::UnitOverride {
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
    assert_eq!(setup(&c).unwrap().config.units["ts/small"], over);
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
    let now = now_ms();
    let (moved, v1) = set_refs(&mut c, "ts/small", &refs1, "navi", 1000, now).unwrap();
    assert_eq!((moved, v1), (vec!["navi".to_owned()], 1));
    refs1.insert("flat".to_owned(), "b".repeat(40));
    let (moved, v2) = set_refs(&mut c, "ts/small", &refs1, "flat", 10, now + 1).unwrap();
    assert_eq!((moved, v2), (vec!["flat".to_owned()], 2));
    let (moved, v3) = set_refs(&mut c, "ts/small", &refs1, "flat", 10, now + 2).unwrap();
    assert!(moved.is_empty() && v3 == 3);
    assert_eq!(refs(&c).unwrap()["ts/small"]["flat"], "b".repeat(40));
    let left = BTreeMap::from([("navi".to_owned(), "a".repeat(40))]);
    let (moved, v4) = set_refs(&mut c, "ts/small", &left, "navi", 10, now + 3).unwrap();
    assert!(moved.is_empty() && v4 == 4);
    assert_eq!(refs(&c).unwrap()["ts/small"], left, "flat's ref is gone");
    let (_, v5) = set_refs(&mut c, "ts/small", &refs1, "flat", 10, now + 4).unwrap();
    assert_eq!(v5, 5);
    assert_eq!(growth(&c, 1, &|_| true).unwrap().len(), 1);
    assert!(hosts(&c).unwrap().contains("flat"));

    // conflicts follow the host's reports and the panel's choices
    let report = ConflictReport {
        path: "a.txt".into(),
        kind: "text".into(),
        ours: "1".repeat(40),
        theirs: "2".repeat(40),
        other_host: "flat".into(),
        at: 11,
    };
    reconcile_conflicts(
        &mut c,
        "navi",
        "ts/small",
        std::slice::from_ref(&report),
        11,
    )
    .unwrap();
    let open = conflicts(&c).unwrap();
    assert_eq!(open.len(), 1);
    let id = open[0].id;
    reconcile_conflicts(
        &mut c,
        "navi",
        "ts/small",
        std::slice::from_ref(&report),
        12,
    )
    .unwrap();
    assert_eq!(conflicts(&c).unwrap().len(), 1, "no duplicate");
    assert!(request_conflict(&c, id, Side::Theirs).unwrap().is_ok());
    assert!(request_conflict(&c, id, Side::Mine).unwrap().is_err());
    conflict_resolved(&c, "navi", id, Some("gone"), 13).unwrap();
    assert_eq!(
        conflict(&c, id).unwrap().unwrap().error.as_deref(),
        Some("gone")
    );
    assert!(request_conflict(&c, id, Side::Theirs).unwrap().is_ok());
    conflict_resolved(&c, "navi", id, None, 14).unwrap();
    assert!(conflict(&c, id).unwrap().is_none());
    reconcile_conflicts(&mut c, "navi", "ts/small", &[report], 15).unwrap();
    let again = conflicts(&c).unwrap();
    assert_eq!(again.len(), 1);
    reconcile_conflicts(&mut c, "navi", "ts/small", &[], 16).unwrap();
    assert!(conflicts(&c).unwrap().is_empty(), "the markers went");
    let dismissed = {
        reconcile_conflicts(
            &mut c,
            "navi",
            "ts/small",
            &[ConflictReport {
                path: "b".into(),
                kind: "binary".into(),
                ours: String::new(),
                theirs: String::new(),
                other_host: "flat".into(),
                at: 17,
            }],
            17,
        )
        .unwrap();
        conflicts(&c).unwrap()[0].id
    };
    assert!(dismiss_conflict(&c, dismissed, 18).unwrap());
    assert!(!dismiss_conflict(&c, dismissed, 19).unwrap());
}

#[test]
fn unsyncable_directories_never_travel_and_leave_the_setup() {
    let mut c = conn();
    save_config(&c, &WorkspaceConfig::default(), 1).unwrap();
    // included first (a plain repository), then found to be a linked worktree
    assert!(
        seen(
            &mut c,
            "navi",
            &[seen_unit("ts/wt", 100, true)],
            2,
            Travels::UNITS
        )
        .unwrap()
    );
    assert_eq!(
        setup(&c).unwrap().units.keys().collect::<Vec<_>>(),
        ["ts/wt"]
    );
    let mut wt = seen_unit("ts/wt", 100, false);
    wt.unsyncable = Some("a linked worktree of /r/ts/main".into());
    assert!(
        seen(&mut c, "navi", &[wt.clone()], 3, Travels::UNITS).unwrap(),
        "the setup changed"
    );
    assert!(setup(&c).unwrap().units.is_empty());
    assert!(!seen(&mut c, "navi", &[wt.clone()], 4, Travels::UNITS).unwrap());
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
    assert!(!seen(&mut c, "flat", &[other], 5, Travels::UNITS).unwrap());
    assert!(units(&c).unwrap().iter().all(|u| u.state == "unsyncable"));
    let cov = coverage(&c, &WorkspaceConfig::default(), &HashMap::new(), 0, &|_| {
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
    let mut c = conn();
    save_config(&c, &WorkspaceConfig::default(), 1).unwrap();
    assert!(!seen(&mut c, "navi", &[offered(wt)], 2, Travels::UNITS).unwrap());
    assert_eq!(state(&c), Some((UnitKind::Worktree, "unsyncable".into())));
    let new = new_dirs(&c, &WorkspaceConfig::default()).unwrap();
    assert_eq!(
        new[0].reason.as_deref(),
        Some("worktree sync is off on the hub")
    );
    // … on: the next report of a machine that syncs them includes it
    assert!(seen(&mut c, "navi", &[offered(wt)], 3, Travels::BOTH).unwrap());
    assert_eq!(
        setup(&c).unwrap().units,
        BTreeMap::from([(wt.to_owned(), UnitKind::Worktree)])
    );
    assert!(!seen(&mut c, "navi", &[offered(wt)], 4, Travels::BOTH).unwrap());
    // a machine with a worktree of that name that does not sync them
    assert!(!seen(&mut c, "flat", &[left_out(wt)], 5, Travels::BOTH).unwrap());
    assert_eq!(state(&c), Some((UnitKind::Worktree, "included".into())));
    // the owner's ignore stands against further offers
    set_unit_state(&c, wt, "ignored", 6).unwrap();
    assert!(!seen(&mut c, "navi", &[offered(wt)], 7, Travels::BOTH).unwrap());
    assert_eq!(state(&c), Some((UnitKind::Worktree, "ignored".into())));
    // an id that is no worktree's place is not taken as one
    assert!(!seen(&mut c, "navi", &[offered("ts/app")], 8, Travels::BOTH).unwrap());
    assert!(units(&c).unwrap().iter().all(|u| u.unit != "ts/app"));

    // a row from before worktrees travelled: included as a repository
    let mut c = conn();
    save_config(&c, &WorkspaceConfig::default(), 1).unwrap();
    assert!(
        seen(
            &mut c,
            "navi",
            &[seen_unit(wt, 100, true)],
            2,
            Travels::BOTH
        )
        .unwrap()
    );
    assert_eq!(state(&c), Some((UnitKind::Git, "included".into())));
    // a machine that leaves it out takes it from the setup …
    assert!(seen(&mut c, "flat", &[left_out(wt)], 3, Travels::BOTH).unwrap());
    assert!(setup(&c).unwrap().units.is_empty());
    // … and one that offers it brings it back as a worktree
    assert!(seen(&mut c, "navi", &[offered(wt)], 4, Travels::BOTH).unwrap());
    assert_eq!(state(&c), Some((UnitKind::Worktree, "included".into())));
}

/// Where worktrees alone travel, a repository or a plain directory a
/// machine reports is not even recorded, and an offered worktree is a
/// unit.
#[test]
fn worktrees_alone_make_no_other_units() {
    let mut c = conn();
    save_config(&c, &WorkspaceConfig::default(), 1).unwrap();
    let wt = SeenUnit {
        kind: UnitKind::Worktree,
        ..seen_unit("work/app/.claude/worktrees/fix", 100, true)
    };
    let list = [seen_unit("work/app", 100, true), wt];
    assert!(seen(&mut c, "navi", &list, 2, Travels::WORKTREES).unwrap());
    assert_eq!(
        setup(&c).unwrap().units,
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
fn travelling(c: &mut Connection, wt: &str, hosts: &[&str]) {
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
    let mut c = conn();
    travelling(&mut c, wt, &["navi", "flat", "krup"]);
    let said = |c: &mut Connection, host: &str, what: Leaving| {
        left(c, host, &[(wt.to_owned(), what)], 9).unwrap()
    };
    let kept = || Leaving::Kept("it holds 1 changed file(s)".into());

    // a copy kept of a worktree that travels is no removal
    assert_eq!(said(&mut c, "flat", kept()), Left::default());
    assert!(setup(&c).unwrap().units.contains_key(wt));

    // navi removed it: out of the setup, the two others hold a copy
    let first = said(&mut c, "navi", Leaving::Gone);
    assert_eq!((first.changed, first.purged.len()), (true, 0));
    let now = setup(&c).unwrap();
    assert!(!now.units.contains_key(wt));
    let removal = &now.removed[wt];
    assert_eq!((removal.by.as_str(), removal.at), ("navi", 9));
    assert_eq!(
        removal.holders,
        BTreeMap::from([("flat".to_owned(), None), ("krup".to_owned(), None)])
    );
    assert_eq!(said(&mut c, "navi", Leaving::Gone), Left::default());

    // flat keeps its copy and says why, once
    assert!(said(&mut c, "flat", kept()).changed);
    assert_eq!(said(&mut c, "flat", kept()), Left::default());
    assert_eq!(
        setup(&c).unwrap().removed[wt].holders["flat"].as_deref(),
        Some("it holds 1 changed file(s)")
    );

    // what the machines see at its place leaves it removed: the kept
    // copy, and a worktree navi made anew under the name
    let kept_copy = SeenUnit {
        unsyncable: Some("removed on navi, kept here: it holds 1 changed file(s)".into()),
        ..offered(wt)
    };
    assert!(!seen(&mut c, "flat", &[kept_copy], 10, Travels::BOTH).unwrap());
    assert!(!seen(&mut c, "navi", &[offered(wt)], 11, Travels::BOTH).unwrap());
    assert!(!setup(&c).unwrap().units.contains_key(wt));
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
    let cov = coverage(&c, &WorkspaceConfig::default(), &HashMap::new(), 0, &|_| {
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
    reconcile_conflicts(&mut c, "flat", wt, &[conflict], 11).unwrap();

    // krup's copy went, then flat's: forgotten
    let third = said(&mut c, "krup", Leaving::Gone);
    assert_eq!((third.changed, third.purged.len()), (true, 0));
    let last = said(&mut c, "flat", Leaving::Gone);
    assert_eq!(last.purged, [wt]);
    assert!(setup(&c).unwrap().removed.is_empty());
    assert!(units(&c).unwrap().iter().all(|u| u.unit != wt));
    assert!(!refs(&c).unwrap().contains_key(wt));
    assert!(conflicts(&c).unwrap().is_empty());

    // the worktree navi made under the name is a unit of its own now
    assert!(seen(&mut c, "navi", &[offered(wt)], 12, Travels::BOTH).unwrap());
    assert_eq!(setup(&c).unwrap().units[wt], UnitKind::Worktree);
    assert!(setup(&c).unwrap().removed.is_empty());
}

/// Only the machines that may hold a copy are waited for: those with
/// a chain on the hub and those offering a worktree at its place. A
/// removal nobody else holds is forgotten at once, the owner's
/// "include" brings a removed worktree back, and a machine that was
/// forgotten is not waited for.
#[test]
fn a_removal_waits_only_for_those_that_may_hold_a_copy() {
    let wt = "ts/app/.claude/worktrees/fix";
    let gone = |c: &mut Connection, host: &str| {
        left(c, host, &[(wt.to_owned(), Leaving::Gone)], 9).unwrap()
    };

    // nothing pushed, nobody else sees it
    let mut c = conn();
    travelling(&mut c, wt, &[]);
    assert_eq!(gone(&mut c, "navi").purged, [wt]);
    assert!(units(&c).unwrap().is_empty());

    // a machine that offers a worktree at its place holds one too
    let mut c = conn();
    travelling(&mut c, wt, &["navi"]);
    assert!(!seen(&mut c, "krup", &[offered(wt)], 4, Travels::BOTH).unwrap());
    let off = SeenUnit {
        unsyncable: Some("worktree sync is off on this machine".into()),
        ..offered(wt)
    };
    assert!(!seen(&mut c, "flat", &[off], 5, Travels::BOTH).unwrap());
    assert!(gone(&mut c, "navi").purged.is_empty());
    assert_eq!(
        setup(&c).unwrap().removed[wt]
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
    let back = setup(&c).unwrap();
    assert!(back.units.contains_key(wt) && back.removed.is_empty());
    assert_eq!(gone(&mut c, "krup").purged.len(), 0, "a removal of its own");
    assert_eq!(setup(&c).unwrap().removed[wt].by, "krup");

    // a machine that was forgotten is not waited for
    let mut c = conn();
    travelling(&mut c, wt, &["navi", "krup"]);
    assert!(gone(&mut c, "navi").purged.is_empty());
    assert_eq!(forget_holder(&mut c, "flat", 10).unwrap(), Left::default());
    let forgotten = forget_holder(&mut c, "krup", 11).unwrap();
    assert_eq!((forgotten.changed, forgotten.purged.len()), (true, 1));

    // a report of anything that is no travelling worktree changes nothing
    let mut c = conn();
    travelling(&mut c, wt, &["navi"]);
    assert!(
        seen(
            &mut c,
            "navi",
            &[offered(wt), seen_unit("ts/app", 100, true)],
            4,
            Travels::BOTH
        )
        .unwrap()
    );
    for unit in ["ts/app", "ts/none/.claude/worktrees/x", "../x"] {
        let said = left(&mut c, "navi", &[(unit.to_owned(), Leaving::Gone)], 9).unwrap();
        assert_eq!(said, Left::default(), "{unit}");
    }
    assert_eq!(setup(&c).unwrap().units.len(), 2);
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
    let mut c = conn();
    save_config(&c, &WorkspaceConfig::default(), 1).unwrap();
    let both = [offered(never), offered(pushed)];
    assert!(seen(&mut c, "navi", &both, 2, Travels::BOTH).unwrap());
    let chain = BTreeMap::from([("navi".to_owned(), "a".repeat(40))]);
    set_refs(&mut c, pushed, &chain, "navi", 10, 3).unwrap();
    assert!(!seen(&mut c, "flat", &[offered(never)], 4, Travels::BOTH).unwrap());
    // navi no longer has either; flat still has the first
    assert!(!seen(&mut c, "navi", &[], 5, Travels::BOTH).unwrap());
    assert_eq!(setup(&c).unwrap().units.len(), 2);
    assert!(
        seen(&mut c, "flat", &[], 6, Travels::BOTH).unwrap(),
        "the setup changed"
    );
    assert_eq!(
        setup(&c).unwrap().units.keys().collect::<Vec<_>>(),
        [pushed]
    );

    // where the hub's switch is off the rows of worktrees that are gone go too
    let mut c = conn();
    save_config(&c, &WorkspaceConfig::default(), 1).unwrap();
    assert!(!seen(&mut c, "navi", &[offered(never)], 2, Travels::UNITS).unwrap());
    assert_eq!(units(&c).unwrap().len(), 1);
    assert!(!seen(&mut c, "navi", &[], 3, Travels::UNITS).unwrap());
    assert!(units(&c).unwrap().is_empty());
}

/// What the hub kept of a removed worktree goes: its repository, the
/// directories that leaves empty, and what each host put into its
/// repository's store for it; the store and other worktrees stay.
#[test]
fn a_removed_worktrees_repository_and_store_refs_are_discarded() {
    let dir = std::env::temp_dir().join(format!("ccdash-wsdiscard-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let repos = Repos::open(&dir.join("workspace"), Travels::WORKTREES).unwrap();
    let store = repos.ensure("work/app").unwrap();
    let fix = repos.ensure("work/app/.claude/worktrees/fix").unwrap();
    let other = repos.ensure("work/app/.claude/worktrees/other").unwrap();
    let alone = repos.ensure("work/lib/.claude/worktrees/fix").unwrap();
    // NOTE: a ref may name any object: no commit is needed here
    let blob = git_ok(&["hash-object", "-w", "--stdin"], Some(&store))
        .unwrap()
        .trim()
        .to_owned();
    let tips = [
        "refs/sync-tips/navi/store/fix",
        "refs/sync-tips/flat/store/fix",
        "refs/sync-tips/navi/store/other",
        "refs/sync-tips/navi/heads/fix",
    ];
    for tip in tips {
        git_ok(&["update-ref", tip, &blob], Some(&store)).unwrap();
    }
    let listed = || -> Vec<String> {
        git_ok(&["for-each-ref", "--format=%(refname)"], Some(&store))
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    };

    repos.discard("work/app/.claude/worktrees/fix").unwrap();
    assert!(!fix.exists() && other.exists() && store.exists());
    assert_eq!(
        listed(),
        [
            "refs/sync-tips/navi/heads/fix",
            "refs/sync-tips/navi/store/other"
        ]
    );
    // a second time, and for one never pushed: nothing to do
    repos.discard("work/app/.claude/worktrees/fix").unwrap();
    repos.discard("work/app/.claude/worktrees/none").unwrap();
    // the last worktree of a repository without a store: its directories go
    repos.discard("work/lib/.claude/worktrees/fix").unwrap();
    assert!(!alone.exists() && !dir.join("workspace/work/lib").exists());
    assert!(dir.join("workspace/work").is_dir());
    // anything that is no worktree is refused
    for no in ["work/app", "work/app/.claude/worktrees", "../x"] {
        assert!(repos.discard(no).is_err(), "{no}");
    }
    assert!(store.exists());
    fs::remove_dir_all(&dir).unwrap();
}

/// A worktree's repository borrows its repository's objects, so a
/// push holds only what is new; and a store that lends is never
/// pruned.
#[test]
fn a_worktrees_repository_borrows_and_its_store_is_not_pruned() {
    let dir = std::env::temp_dir().join(format!("ccdash-wsborrow-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let repos = Repos::open(&dir.join("workspace"), Travels::BOTH).unwrap();
    let store = repos.ensure("ts/app").unwrap();
    let alone = repos.ensure("ts/alone").unwrap();

    // a source repository: a first commit with a file, then two on top
    let src = dir.join("src");
    fs::create_dir_all(&src).unwrap();
    let git = |args: &[&str]| git_ok(args, Some(&src)).unwrap().trim().to_owned();
    git(&["init", "-q", "-b", "main"]);
    fs::write(src.join("big.txt"), "x".repeat(100_000)).unwrap();
    git(&["add", "big.txt"]);
    let tree = git(&["write-tree"]);
    let commit = |parent: Option<&str>, message: &str| {
        let mut args = vec![
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit-tree",
            &tree,
        ];
        if let Some(p) = parent {
            args.extend(["-p", p]);
        }
        args.extend(["-m", message]);
        git_ok(&args, Some(&src)).unwrap().trim().to_owned()
    };
    let first = commit(None, "first");
    let second = commit(Some(&first), "second");
    let third = commit(Some(&second), "third");
    let push = |to: &Path, spec: &str| {
        git_ok(&["push", "-q", &to.to_string_lossy(), spec], Some(&src)).unwrap();
    };
    push(&store, &format!("{second}:refs/sync-tips/navi/heads/fix"));
    push(&alone, &format!("{second}:refs/sync-tips/navi/heads/fix"));

    // the worktree's repository: made with the link, the push stays small
    let wt = repos.ensure("ts/app/.claude/worktrees/fix").unwrap();
    assert_eq!(
        fs::read_to_string(wt.join("objects/info/alternates")).unwrap(),
        "../../../../../app.git/objects\n"
    );
    push(&wt, &format!("{third}:refs/sync/navi"));
    let held = |repo: &Path| -> u64 {
        git_ok(&["count-objects", "-v"], Some(repo))
            .unwrap()
            .lines()
            .filter_map(|l| l.split_once(": "))
            .filter(|(key, _)| matches!(*key, "count" | "in-pack"))
            .filter_map(|(_, n)| n.parse::<u64>().ok())
            .sum()
    };
    assert_eq!(held(&wt), 1, "the new commit; the rest is its repository's");
    assert_eq!(held(&store), 4, "two commits, a tree, a file");
    git_ok(&["cat-file", "-e", &format!("{third}^{{tree}}")], Some(&wt)).unwrap();

    // the store lets go of what the worktree stands on; so does a
    // repository nothing borrows from
    for repo in [&store, &alone] {
        git_ok(
            &["update-ref", "-d", "refs/sync-tips/navi/heads/fix"],
            Some(repo),
        )
        .unwrap();
        git_ok(&["config", "gc.pruneExpire", "now"], Some(repo)).unwrap();
    }
    gc(&dir.join("workspace")).unwrap();
    assert!(
        git_ok(&["cat-file", "-e", &second], Some(&alone)).is_err(),
        "pruned where nothing borrows"
    );
    git_ok(&["cat-file", "-e", &second], Some(&store)).unwrap();
    git_ok(&["rev-list", "--objects", "refs/sync/navi"], Some(&wt)).unwrap();
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn traffic_cost_and_transfers_add_up_into_stats() {
    let c = conn();
    let hour = 1_700_000_000_000 - (1_700_000_000_000 % HOUR_MS);
    let d = TrafficDelta {
        requests: 3,
        bytes_in: 1000,
        bytes_out: 20,
        ms: 90,
        failures: 1,
    };
    add_traffic(&c, "navi", hour, "push", &d).unwrap();
    add_traffic(&c, "navi", hour, "push", &d).unwrap();
    add_traffic(&c, "flat", hour, "fetch", &d).unwrap();
    let cost = Cost {
        cpu_ms: 10,
        git_cpu_ms: 20,
        git_calls: 5,
        passes: 2,
        rss_kb: 30_000,
        watches: 7,
        ..Cost::default()
    };
    add_cost(&c, "navi", hour, &cost).unwrap();
    add_cost(
        &c,
        "navi",
        hour,
        &Cost {
            rss_kb: 25_000,
            watches: 8,
            ..cost.clone()
        },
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
        c.execute(
            "INSERT INTO workspace_events (unit, host, kind, files, bytes, at)
                    VALUES (?1, 'desk', 'push', 1, 10, ?2)",
            params![unit, at],
        )
        .unwrap();
        c.execute(
            "INSERT INTO workspace_conflicts
                    (unit, host, path, kind, ours, theirs, other_host, at)
                    VALUES (?1, 'desk', 'a', 'both', 'x', 'y', 'laptop', ?2)",
            params![unit, at],
        )
        .unwrap();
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
    add_traffic(&c, "navi", hour + STATS_KEEP_MS + HOUR_MS, "push", &d).unwrap();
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

#[test]
fn coverage_and_preview_explain_every_directory() {
    let mut c = conn();
    let cfg = WorkspaceConfig {
        include: vec!["ts/*".into()],
        exclude: vec!["*_bkp".into()],
        auto_include_mb: 1,
        ..WorkspaceConfig::default()
    };
    save_config(&c, &cfg, 1).unwrap();
    let mut small = seen_unit("ts/small", 100, true);
    small.excluded.insert("node_modules".into(), 5000);
    let big = seen_unit("ts/big", 5 << 20, true);
    let bkp = seen_unit("ts/old_bkp", 300, false);
    let other = seen_unit("other/x", 700, false);
    assert!(
        seen(
            &mut c,
            "navi",
            &[small.clone(), big, bkp, other],
            2,
            Travels::UNITS
        )
        .unwrap()
    );
    let mut small_flat = small.clone();
    small_flat.size = 120;
    small_flat.excluded.insert("node_modules".into(), 9000);
    small_flat.excluded.insert("target".into(), 100);
    seen(&mut c, "flat", &[small_flat], 3, Travels::UNITS).unwrap();
    let mut reports: HashMap<String, HashMap<String, UnitStatus>> = HashMap::new();
    reports.entry("navi".into()).or_default().insert(
        "ts/small".into(),
        UnitStatus {
            unit: "ts/small".into(),
            kind: UnitKind::Git,
            state: super::super::UnitState::InStep,
            detail: None,
            snapshot: None,
            files: 3,
            last_pass: None,
            failing_since: None,
            conflicts: Vec::new(),
            held: None,
            diverged: Vec::new(),
            ignored: vec![super::super::IgnoredDir {
                path: "dist".into(),
                files: 2,
                bytes: 400,
                carried: false,
                quiescent: false,
            }],
        },
    );
    let cov = coverage(&c, &cfg, &reports, 77, &|_| true).unwrap();
    assert_eq!(cov.hub_bytes, 77);
    let by: BTreeMap<&str, &CoverageUnit> =
        cov.units.iter().map(|u| (u.unit.as_str(), u)).collect();
    assert_eq!(by["ts/small"].status, "travels");
    assert_eq!(
        (by["ts/small"].size, by["ts/small"].excluded["node_modules"]),
        (120, 9000)
    );
    assert_eq!(by["ts/small"].hosts, ["flat", "navi"]);
    assert_eq!(by["ts/big"].status, "waiting");
    assert_eq!(by["ts/old_bkp"].status, "left_out");
    assert_eq!(
        by["ts/old_bkp"].decision,
        Decision::Excluded {
            rule: "*_bkp".into()
        }
    );
    assert_eq!(by["other/x"].decision, Decision::Unmatched);
    let navi = cov.hosts.iter().find(|h| h.host == "navi").unwrap();
    assert_eq!(
        (navi.units, navi.bytes, navi.travels),
        (4, 100 + 5000 + (5 << 20) + 300 + 700, 100)
    );
    assert_eq!(cov.names.len(), 2);
    assert_eq!(
        (
            cov.names[0].name.as_str(),
            cov.names[0].bytes,
            cov.names[0].units
        ),
        ("node_modules", 9000, 1)
    );
    assert_eq!(cov.home.len(), 1);
    assert_eq!(
        (cov.home[0].path.as_str(), cov.home[0].bytes),
        ("dist", 400)
    );

    // a draft that drops the exclude and includes `other`
    let draft = WorkspaceConfig {
        include: vec!["ts/*".into(), "other/*".into()],
        exclude: Vec::new(),
        ..cfg.clone()
    };
    let p = preview(&c, &draft, &|_| true).unwrap();
    let by: BTreeMap<&str, &CoverageUnit> = p.units.iter().map(|u| (u.unit.as_str(), u)).collect();
    assert_eq!(
        by["ts/old_bkp"].decision,
        Decision::Selected {
            rule: Some("ts/*".into())
        }
    );
    assert_eq!(
        by["other/x"].decision,
        Decision::Selected {
            rule: Some("other/*".into())
        }
    );
    let counts: Vec<(&str, bool, u64)> = p
        .globs
        .iter()
        .map(|g| (g.pattern.as_str(), g.exclude, g.matches))
        .collect();
    assert_eq!(counts, [("ts/*", false, 3), ("other/*", false, 1)]);
    let p2 = preview(&c, &cfg, &|_| true).unwrap();
    assert!(
        p2.globs
            .iter()
            .any(|g| g.pattern == "*_bkp" && g.exclude && g.matches == 1)
    );

    // over the units in sight only: the others are in no row, count or total
    let ts = |unit: &str| unit.starts_with("ts/");
    let cov = coverage(&c, &cfg, &reports, 77, &ts).unwrap();
    assert!(cov.units.iter().all(|u| ts(&u.unit)));
    let navi = cov.hosts.iter().find(|h| h.host == "navi").unwrap();
    assert_eq!((navi.units, navi.bytes), (3, 100 + 5000 + (5 << 20) + 300));
    let p = preview(&c, &draft, &ts).unwrap();
    assert!(p.units.iter().all(|u| ts(&u.unit)));
    let counts: Vec<(&str, u64)> = p
        .globs
        .iter()
        .map(|g| (g.pattern.as_str(), g.matches))
        .collect();
    assert_eq!(counts, [("ts/*", 3), ("other/*", 0)]);
    assert!(
        coverage(&c, &cfg, &reports, 0, &|_| false)
            .unwrap()
            .home
            .is_empty()
    );
}

#[test]
fn a_history_is_read_a_page_at_a_time() {
    let (dir, git, repo) = crate::workspace::git::tests::fixture("history");
    let repos = Repos::open(&dir.join("workspace"), Travels::BOTH).unwrap();
    let store = repos.ensure("ts/u").unwrap();
    let store = Repo {
        git_dir: store.clone(),
        work_tree: store,
    };
    // four snapshots, each with its number of files under work/
    let mut parents: Vec<String> = Vec::new();
    for (n, files) in [1, 2, 3, 3].into_iter().enumerate() {
        for file in 0..files {
            let path = repo.work_tree.join(format!("work/f {file}.txt"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, format!("{n}")).unwrap();
        }
        git.ok(Some(&repo), &["add", "work"], &Opts::default())
            .unwrap();
        let tree = git.write_tree(&repo, &repo.git_dir.join("index")).unwrap();
        let meta = Meta {
            branch: (n > 0).then(|| "refs/heads/fix".to_owned()),
            ..Meta::default()
        };
        let of: Vec<&str> = parents.iter().rev().take(1).map(String::as_str).collect();
        let host = if n % 2 == 0 { "navi" } else { "flat" };
        parents.push(
            git.commit_tree(&repo, &tree, &of, &meta.message(host))
                .unwrap(),
        );
    }
    let last = parents.last().unwrap();
    let to = store.git_dir.to_string_lossy();
    let spec = format!("{last}:refs/sync/navi");
    git.ok(Some(&repo), &["push", "-q", &to, &spec], &Opts::default())
        .unwrap();

    let page = |pairs: &[(&str, &str)]| {
        let page = repos
            .history("ts/u", &List::asked(&HISTORY, pairs))
            .unwrap();
        assert_eq!(page.total, 4);
        page.items
    };
    let all = page(&[]);
    // NOTE: made in the same second: which of them comes first is git's to say
    let commits: BTreeSet<_> = all.iter().map(|e| e.commit.clone()).collect();
    assert_eq!(commits, parents.iter().cloned().collect());
    let of = |commit: &str| all.iter().find(|e| e.commit == commit).unwrap();
    let first = of(&parents[0]);
    assert_eq!((first.host.as_str(), first.files), ("navi", 0));
    assert_eq!(first.branch, None, "a detached head");
    let third = of(&parents[2]);
    assert_eq!((third.host.as_str(), third.files), ("navi", 3));
    assert_eq!(third.branch.as_deref(), Some("fix"));
    assert!(!third.merge && third.at > 1_700_000_000_000);

    let (one, two) = (page(&[("limit", "3")]), page(&[("offset", "3")]));
    assert_eq!((one.len(), two.len()), (3, 1));
    let paged: Vec<_> = one.iter().chain(&two).map(|e| &e.commit).collect();
    assert_eq!(paged, all.iter().map(|e| &e.commit).collect::<Vec<_>>());
    assert!(page(&[("offset", "4")]).is_empty());
    assert!(page(&[("offset", "4294967296")]).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn repositories_are_created_bare_with_the_guard() {
    let dir = std::env::temp_dir().join(format!("ccdash-wsrepos-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let repos = Repos::open(&dir.join("workspace"), Travels::BOTH).unwrap();
    assert!(dir.join("workspace/.hooks/pre-receive").is_file());
    assert!(!repos.exists("ts/u"));
    let path = repos.ensure("ts/u").unwrap();
    assert!(repos.exists("ts/u") && path.ends_with("ts/u.git"));
    assert_eq!(
        git_ok(&["config", "receive.shallowUpdate"], Some(&path))
            .unwrap()
            .trim(),
        "true"
    );
    assert_eq!(
        git_ok(&["config", "core.hooksPath"], Some(&path))
            .unwrap()
            .trim(),
        dir.join("workspace").join(".hooks").to_string_lossy()
    );
    assert!(repos.sync_refs("ts/u").unwrap().is_empty());
    assert_eq!(
        repos
            .history("ts/u", &List::asked(&HISTORY, &[]))
            .unwrap()
            .total,
        0
    );
    assert!(repos.blob("ts/u", "zz").is_err());
    gc(&dir.join("workspace")).unwrap();
    fs::remove_dir_all(&dir).unwrap();
}
