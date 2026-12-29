use super::*;

#[test]
fn a_statement_with_holes_is_found_in_what_ran() {
    let filled = "SELECT {COLUMNS} FROM t WHERE a = '{{}}' {rest}";
    assert!(is(
        "SELECT x, y FROM t WHERE a = '{}' ORDER BY x",
        filled,
        Used::Filled
    ));
    assert!(is(
        "SELECT x FROM t WHERE a = '{}'",
        "SELECT {c} FROM t WHERE a = '{{}}'",
        Used::Filled
    ));
    assert!(!is("SELECT x FROM t WHERE a = 1", filled, Used::Filled));
    assert!(!is(
        "SELECT x FROM t WHERE a = 1 LIMIT 1",
        "SELECT {c} FROM t WHERE a = 1",
        Used::Filled
    ));
    assert!(!is(
        "SELECT x FROM t LIMIT 1",
        "SELECT x FROM t",
        Used::Whole
    ));
    assert!(is(
        "SELECT x FROM t LIMIT 1",
        "SELECT x FROM t",
        Used::Named
    ));
    assert!(is(
        "INSERT INTO t (a) VALUES (1)",
        "INSERT INTO t (",
        Used::Start
    ));
    let ran = "SELECT x FROM t WHERE a = ?1 ORDER BY x LIMIT 1";
    assert!(is(ran, "WHERE a = ?1 ORDER BY x", Used::Rest));
    assert!(is(ran, "WHERE a = {n} ORDER BY", Used::Rest));
    assert!(!is(ran, "WHERE b = ?1", Used::Rest));
    assert_eq!(normal(" SELECT 1\n   FROM t ; "), "SELECT 1 FROM t");
}
