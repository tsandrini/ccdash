use rusqlite::Connection;

use super::*;

const BEST: Order = Order::desc("relevance", "0");
const SPEC: Spec = Spec {
    orders: &[Order::desc("made", "made"), Order::asc("name", "name")],
    best: Some(&BEST),
    id: "id",
    search: true,
    turns: true,
};
const PLAIN: Spec = Spec {
    orders: &[Order::desc("made", "made")],
    best: None,
    id: "id",
    search: false,
    turns: false,
};
static SPECS: [Spec; 2] = [SPEC, PLAIN];

fn checked(pairs: &[(&str, &str)]) -> List {
    List::asked(&SPECS[0], pairs)
}

#[test]
fn without_parameters_a_list_is_its_first_page_in_its_first_order() {
    let list = checked(&[]);
    assert_eq!((list.limit, list.offset, list.q.as_deref()), (100, 0, None));
    assert_eq!((list.order.name, list.dir), ("made", Dir::Desc));
    // a parameter left empty is one not given
    let empty = [
        ("limit", ""),
        ("offset", ""),
        ("q", " "),
        ("order_by", ""),
        ("order_dir", ""),
    ];
    assert_eq!(checked(&empty), list);
}

#[test]
fn an_order_has_its_own_direction_until_one_is_asked_for() {
    assert_eq!(checked(&[("order_by", "name")]).dir, Dir::Asc);
    let turned = checked(&[("order_by", "name"), ("order_dir", "desc")]);
    assert_eq!(turned.order_sql(&SPEC), "name DESC NULLS LAST, id DESC");
}

#[test]
fn a_search_is_ranked_and_no_search_has_no_rank() {
    assert_eq!(
        checked(&[("q", " two words ")]).q.as_deref(),
        Some("two words")
    );
    assert_eq!(checked(&[("q", "a")]).order.name, "relevance");
    assert_eq!(
        checked(&[("q", "a"), ("order_by", "name")]).order.name,
        "name"
    );
    assert_eq!(checked(&[("order_by", "relevance")]).order.name, "made");
}

#[test]
fn what_a_list_does_not_take_is_refused_and_never_put_right() {
    let long = "x".repeat(201);
    for (pairs, says) in [
        (vec![("limit", "0")], "limit is 1 to 1000, not 0"),
        (vec![("limit", "1001")], "limit is 1 to 1000, not 1001"),
        (vec![("limit", "-1")], "limit is a whole number"),
        (vec![("limit", "ten")], "limit is a whole number"),
        (vec![("offset", "-1")], "offset is a whole number"),
        (vec![("offset", "18446744073709551615")], "past every list"),
        (
            vec![("q", long.as_str())],
            "q is at most 200 characters, not 201",
        ),
        (
            vec![("order_by", "nope")],
            "order_by is relevance, made, name, not \"nope\"",
        ),
        (vec![("order_dir", "up")], "order_dir is asc or desc"),
    ] {
        let refused = ListParams::of(&pairs).check(&SPECS[0]).unwrap_err();
        assert!(refused.0.contains(says), "{pairs:?}: {refused}");
    }
    // 200 characters are 200, however many bytes
    assert!(
        ListParams::of(&[("q", &"ž".repeat(200))])
            .check(&SPECS[0])
            .is_ok()
    );
    for (pairs, says) in [
        ([("q", "a")], "no search"),
        ([("order_dir", "asc")], "one direction"),
    ] {
        let refused = ListParams::of(&pairs).check(&SPECS[1]).unwrap_err();
        assert!(refused.0.contains(says), "{refused}");
    }
    assert!(
        ListParams::of(&[("order_dir", "desc")])
            .check(&SPECS[1])
            .is_ok()
    );
}

/// Seven rows; `made` is the same for several and unknown for one.
fn rows() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT, made INTEGER, kind TEXT);
        INSERT INTO t (name, made, kind) VALUES ('a', 5, 'x'), ('b', 5, 'x'), ('c', NULL, 'x'),
            ('d', 5, 'y'), ('e', 9, 'y'), ('f', 5, 'z'), ('g', 1, 'x');",
    )
    .unwrap();
    conn
}

fn names(conn: &Connection, rows: &Where, pairs: &[(&str, &str)]) -> Page<String> {
    page(conn, "name", "t", rows, &SPEC, &checked(pairs), |r| {
        r.get(0)
    })
    .unwrap()
}

#[test]
fn pages_hold_every_row_once_and_the_ones_without_a_value_last() {
    let conn = rows();
    for (dir, whole) in [("desc", "efdbagc"), ("asc", "gabdfec")] {
        let mut seen = String::new();
        for offset in ["0", "2", "4", "6"] {
            let page = names(
                &conn,
                &Where::default(),
                &[("limit", "2"), ("offset", offset), ("order_dir", dir)],
            );
            assert_eq!((page.total, page.limit), (7, 2));
            seen.push_str(&page.items.concat());
        }
        assert_eq!(seen, whole, "{dir}");
    }
    let past = names(&conn, &Where::default(), &[("offset", "50")]);
    assert_eq!((past.items.len(), past.total, past.offset), (0, 7, 50));
}

#[test]
fn a_filters_choices_are_counted_without_it_and_under_the_others() {
    let conn = rows();
    let rows = Where::default()
        .one_of("kind", "kind", ":kinds", &["x", "z"])
        .when("made", "made >= :from")
        .bind(":from", 5)
        .one_of("name", "name", ":names", &[] as &[&str])
        // NOTE: what no statement names is not bound
        .bind(":unused", 1);
    let page = names(&conn, &rows, &[("order_by", "name")]);
    assert_eq!((page.items.concat().as_str(), page.total), ("abf", 3));
    let kinds = facet(&conn, "t", &rows, "kind", "kind").unwrap();
    let counts: Vec<_> = kinds.iter().map(|c| (c.value.as_str(), c.count)).collect();
    assert_eq!(counts, [("x", 2), ("y", 2), ("z", 1)]);
}

#[test]
fn a_list_in_memory_is_cut_the_same_way() {
    let list = checked(&[("limit", "2"), ("offset", "2")]);
    let page = slice([1, 2, 3, 4, 5].into_iter(), &list);
    assert_eq!((page.items.as_slice(), page.total), ([3, 4].as_slice(), 5));
    let past = slice([1].into_iter(), &list);
    assert_eq!((past.items.len(), past.total), (0, 1));
    assert_eq!(page.map(|n| n * 2).items, [6, 8]);
}

#[test]
fn a_searchs_words_are_all_wanted_and_mean_only_themselves() {
    assert_eq!(like_words("50% a_b\\"), ["%50\\%%", "%a\\_b\\\\%"]);
    assert_eq!(
        fts_words("dark-mode: \"x\" OR").as_deref(),
        Some("\"dark\"* AND \"mode\"* AND \"x\"* AND \"OR\"*")
    );
    assert_eq!(fts_words("-- !"), None);
    assert_eq!(
        fts_words("foo _ bar_baz").as_deref(),
        Some("\"foo\"* AND \"bar_baz\"*"),
        "the index has no word for a sign, so none may be asked for"
    );
    let decomposed = "pr\u{30c}i\u{301}loha";
    assert_eq!(
        fts_words(decomposed),
        Some(format!("\"{decomposed}\"*")),
        "a file name as macOS writes it is one word"
    );
    assert_eq!(values(Some("a, b,,c")), ["a", "b", "c"]);
}
