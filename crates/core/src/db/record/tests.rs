use super::*;
use crate::db::{Json, guard};

crate::record! {
    #[derive(Debug, Clone, PartialEq)]
    struct Shelf in "shelves" [id] {
        id: Id<Shelf>,
        name: String,
    }
}

crate::record! {
    #[derive(Debug, Clone, PartialEq)]
    struct Book in "books" [title] {
        title: String,
        shelf_id: Id<Shelf>,
        authors: Json<Vec<String>>,
        price: Option<f64>,
        lent: bool,
    }
}

const TABLES: &str = "
    CREATE TABLE shelves (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
    CREATE TABLE books (
        title TEXT PRIMARY KEY,
        shelf_id INTEGER NOT NULL REFERENCES shelves (id),
        authors TEXT NOT NULL,
        price REAL,
        lent INTEGER NOT NULL
    );";

fn db(tables: &str) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(tables).unwrap();
    conn
}

fn shelf(name: &str) -> Shelf {
    Shelf {
        id: Id::NEW,
        name: name.into(),
    }
}

#[test]
fn a_row_is_inserted_saved_and_read() {
    let conn = db(TABLES);
    insert(&conn, &shelf("left")).unwrap();
    let right = insert(&conn, &shelf("right")).unwrap();
    assert_eq!(right, Id::new(2));
    let mut book = Book {
        title: "SQL".into(),
        shelf_id: right,
        authors: Json(vec!["A".into()]),
        price: None,
        lent: false,
    };
    save(&conn, &book).unwrap();
    book.price = Some(9.5);
    book.lent = true;
    save(&conn, &book).unwrap();
    assert!(insert(&conn, &book).is_err(), "its key is taken");
    assert_eq!(select::<Book>(&conn, "", []).unwrap(), [book.clone()]);
    assert_eq!(
        first::<Book>(&conn, "WHERE title = ?1", ["no"]).unwrap(),
        None
    );

    // two records of one row
    let sql = format!(
        "SELECT {}, {} FROM books b JOIN shelves s ON s.id = b.shelf_id",
        columns::<Shelf>("s"),
        columns::<Book>("b")
    );
    let (on, read) = conn
        .query_row(&sql, [], |r| {
            Ok((
                Shelf::read_at(r, 0)?,
                Book::read_at(r, Shelf::COLUMNS.len())?,
            ))
        })
        .unwrap();
    assert_eq!((on.name.as_str(), on.id, read), ("right", right, book));
}

crate::text_enum! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Cover {
        Soft = "soft",
        Hard = "hard",
    }
}

crate::record! {
    #[derive(Debug, Clone, PartialEq)]
    struct Copy in "copies" [id] {
        id: Id<Copy>,
        cover: Option<Cover>,
    }
}

#[test]
fn the_words_of_a_column_are_those_of_its_check() {
    let wrong = |check: &str| {
        let table = format!("CREATE TABLE copies (id INTEGER PRIMARY KEY, cover TEXT {check})");
        guard::record::<Copy>(&db(&table)).join("\n")
    };
    assert_eq!(wrong("CHECK (cover IN ('soft', 'hard'))"), "");
    assert_eq!(wrong("CHECK (cover IN ('hard',\n        'soft'))"), "");
    let says = r#"copies.cover: one of ["hard", "soft"] in the record, "#;
    for (check, has) in [
        ("CHECK (cover IN ('soft'))", r#"of ["soft"]"#),
        (
            "CHECK (cover IN ('soft', 'hard', 'none'))",
            r#"of ["hard", "none", "soft"]"#,
        ),
        ("CHECK (cover <> '')", "nothing"),
        ("", "nothing"),
    ] {
        assert_eq!(wrong(check), format!("{says}{has} in the table's CHECK"));
    }
}

#[test]
fn a_record_that_is_not_its_table_is_told_apart() {
    assert_eq!(guard::record::<Shelf>(&db(TABLES)), [] as [&str; 0]);
    assert_eq!(guard::record::<Book>(&db(TABLES)), [] as [&str; 0]);
    for (from, to, says) in [
        ("price REAL", "cost REAL", "books.price: no such column"),
        (
            "price REAL",
            "price REAL, isbn TEXT",
            "books.isbn: not in the record",
        ),
        (
            "price REAL",
            "price INTEGER",
            "books.price: REAL in the record, INTEGER in the table",
        ),
        (
            "price REAL",
            "price REAL NOT NULL",
            "books.price: may be empty in the record, never in the table",
        ),
        (
            "lent INTEGER NOT NULL",
            "lent INTEGER",
            "books.lent: is never empty in the record, may be in the table",
        ),
        (
            " REFERENCES shelves (id)",
            "",
            "books.shelf_id: an id of shelves in the record, of nothing in the table's foreign keys",
        ),
        (
            "TEXT PRIMARY KEY",
            "TEXT NOT NULL",
            "books: the key is [\"title\"] in the record, [] in the table",
        ),
    ] {
        assert!(TABLES.contains(from), "{from}");
        let wrong = guard::record::<Book>(&db(&TABLES.replace(from, to)));
        assert!(wrong.iter().any(|w| w == says), "{to}: {wrong:?}");
    }
    assert_eq!(guard::record::<Book>(&db("")), ["books: no such table"]);
}
