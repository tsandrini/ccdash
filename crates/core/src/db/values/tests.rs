use super::*;
use rusqlite::Connection;

crate::record! {
    struct Shelf in "shelves" [id] {
        id: Id<Shelf>,
    }
}

crate::text_enum! {
    /// How a book is.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum State {
        Lent = "lent",
        /// On its shelf.
        There = "there",
    }
}

fn read<T: FromSql>(sql: &str) -> rusqlite::Result<T> {
    Connection::open_in_memory()
        .unwrap()
        .query_row(sql, [], |r| r.get(0))
}

#[test]
fn a_word_the_enum_has_not_is_an_error() {
    assert_eq!(read::<State>("SELECT 'there'").unwrap(), State::There);
    let error = read::<State>("SELECT 'burnt'").unwrap_err().to_string();
    assert!(error.contains("\"burnt\" is no State"), "{error}");
    assert_eq!(State::ALL, [State::Lent, State::There]);
}

#[test]
fn json_is_read_and_written_as_its_value() {
    let conn = Connection::open_in_memory().unwrap();
    let names = Json(vec!["a \"b\"".to_owned(), "c".to_owned()]);
    let back: Json<Vec<String>> = conn.query_row("SELECT ?1", [&names], |r| r.get(0)).unwrap();
    assert_eq!(back, names);
    assert_eq!(back.len(), 2, "it reads as the value");
    assert!(read::<Json<Vec<String>>>("SELECT 'no json'").is_err());
}

#[test]
fn an_id_not_given_yet_is_left_to_sqlite() {
    let conn = Connection::open_in_memory().unwrap();
    let kind = |id: Id<Shelf>| -> String {
        conn.query_row("SELECT typeof(?1)", [id], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(
        (kind(Id::NEW), kind(Id::new(7))),
        ("null".into(), "integer".into())
    );
    assert_eq!(
        format!("{:?} {}", Id::<Shelf>::new(7), Id::<Shelf>::new(7)),
        "#7 7"
    );
}
