use super::*;
use crate::workspace::{
    IgnoredDir, SeenUnit, UnitState,
    setup::{Travels, save_config, seen},
};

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
fn coverage_and_preview_explain_every_directory() {
    let c = crate::store::memory();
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
            &c,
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
    seen(&c, "flat", &[small_flat], 3, Travels::UNITS).unwrap();
    let mut reports: HashMap<String, HashMap<String, UnitStatus>> = HashMap::new();
    reports.entry("navi".into()).or_default().insert(
        "ts/small".into(),
        UnitStatus {
            unit: "ts/small".into(),
            kind: UnitKind::Git,
            state: UnitState::InStep,
            detail: None,
            snapshot: None,
            files: 3,
            last_pass: None,
            failing_since: None,
            conflicts: Vec::new(),
            held: None,
            diverged: Vec::new(),
            ignored: vec![IgnoredDir {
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
