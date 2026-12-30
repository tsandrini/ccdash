//! A table's row as a struct. One declaration ([`record!`](crate::record))
//! names the columns; reading, inserting and saving a row follow from it,
//! and a test holds it against the schema
//! ([`guard::record`](super::guard::record)).
//!
//! What a record is not for (a join, a sum, a change of two columns) is
//! SQL as ever. A join takes a record's columns from [`columns`] and reads
//! it with [`Record::read_at`].

use rusqlite::{Connection, OptionalExtension, Params};
#[doc(hidden)]
pub use rusqlite::{Result, Row, ToSql};

use super::Id;

/// A column as the record declares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Column {
    pub name: &'static str,
    /// Its declared type.
    pub kind: &'static str,
    /// Whether it may be empty.
    pub nullable: bool,
    /// The table whose id it holds.
    pub table: Option<&'static str>,
    /// The words it holds one of; none when it may hold any value.
    pub words: &'static [&'static str],
}

/// A row of a table. Made by [`record!`](crate::record).
pub trait Record: Sized {
    const TABLE: &'static str;
    /// Every column of the table, in the order they are read in.
    const COLUMNS: &'static [Column];
    /// The columns a row is told by: what [`save`] replaces on.
    const KEY: &'static [&'static str];

    /// Reads the record whose first column is the row's column `first`.
    ///
    /// # Errors
    ///
    /// A column holds what its type does not take.
    fn read_at(row: &Row<'_>, first: usize) -> Result<Self>;

    /// The values, in the order of `COLUMNS`.
    fn values(&self) -> Vec<&dyn ToSql>;
}

/// Declares a table's row: a struct with a field per column, named as the
/// column. The names in brackets are the table's primary key; none for a
/// table without.
///
/// ```ignore
/// record! {
///     /// A draft as stored.
///     #[derive(Debug, Clone)]
///     pub struct DraftRow in "drafts" [key] {
///         pub key: String,
///         pub text: String,
///         pub updated_at: i64,
///     }
/// }
/// ```
#[macro_export]
macro_rules! record {
    ($(#[$meta:meta])* $vis:vis struct $name:ident in $table:literal [$($key:ident),*] {
        $($(#[$of:meta])* $fvis:vis $field:ident: $type:ty),+ $(,)?
    }) => {
        $(#[$meta])*
        $vis struct $name {
            $($(#[$of])* $fvis $field: $type),+
        }

        impl $crate::db::Record for $name {
            const TABLE: &'static str = $table;
            const COLUMNS: &'static [$crate::db::Column] = &[$($crate::db::Column {
                name: stringify!($field),
                kind: <$type as $crate::db::Field>::KIND,
                nullable: <$type as $crate::db::Field>::NULLABLE,
                table: <$type as $crate::db::Field>::TABLE,
                words: <$type as $crate::db::Field>::WORDS,
            }),+];
            const KEY: &'static [&'static str] = &[$(stringify!($key)),*];

            fn read_at(
                row: &$crate::db::record::Row<'_>,
                first: usize,
            ) -> $crate::db::record::Result<Self> {
                // NOTE: a struct's fields are evaluated as they are written, so in `COLUMNS`' order
                let mut at = first..;
                Ok(Self {
                    $($field: row.get(at.next().unwrap_or(usize::MAX))?),+
                })
            }

            fn values(&self) -> Vec<&dyn $crate::db::record::ToSql> {
                vec![$(&self.$field),+]
            }
        }
    };
}

/// The columns of `T` for a `SELECT`, each as `alias.column`; without an
/// alias as they are.
pub fn columns<T: Record>(alias: &str) -> String {
    let dot = if alias.is_empty() { "" } else { "." };
    let names: Vec<String> = T::COLUMNS
        .iter()
        .map(|c| format!("{alias}{dot}{}", c.name))
        .collect();
    names.join(", ")
}

/// The rows of `T`'s table that `rest` picks: what follows
/// `SELECT … FROM table`, so `WHERE`, `ORDER BY`, `LIMIT`.
pub fn select<T: Record>(conn: &Connection, rest: &str, params: impl Params) -> Result<Vec<T>> {
    conn.prepare_cached(&select_sql::<T>(rest))?
        .query_map(params, |row| T::read_at(row, 0))?
        .collect()
}

/// The first row [`select`] would give; none without one.
pub fn first<T: Record>(conn: &Connection, rest: &str, params: impl Params) -> Result<Option<T>> {
    conn.prepare_cached(&select_sql::<T>(rest))?
        .query_row(params, |row| T::read_at(row, 0))
        .optional()
}

/// Stores a new row; its id is what SQLite gave it when the record's is
/// [`Id::NEW`].
///
/// # Errors
///
/// The table has a row with the same key, or a rule of its own refuses it.
pub fn insert<T: Record>(conn: &Connection, record: &T) -> Result<Id<T>> {
    conn.prepare_cached(&insert_sql::<T>())?
        .execute(&record.values()[..])?;
    Ok(Id::new(conn.last_insert_rowid()))
}

/// Stores the row, over the one with the same key; the table has one.
pub fn save<T: Record>(conn: &Connection, record: &T) -> Result<()> {
    let others: Vec<String> = T::COLUMNS
        .iter()
        .filter(|c| !T::KEY.contains(&c.name))
        .map(|c| format!("{0} = excluded.{0}", c.name))
        .collect();
    let then = if others.is_empty() {
        "NOTHING".to_owned()
    } else {
        format!("UPDATE SET {}", others.join(", "))
    };
    let sql = format!(
        "{} ON CONFLICT ({}) DO {then}",
        insert_sql::<T>(),
        T::KEY.join(", ")
    );
    conn.prepare_cached(&sql)?.execute(&record.values()[..])?;
    Ok(())
}

fn select_sql<T: Record>(rest: &str) -> String {
    format!("SELECT {} FROM {} {rest}", columns::<T>(""), T::TABLE)
}

fn insert_sql<T: Record>() -> String {
    let places: Vec<String> = (1..=T::COLUMNS.len()).map(|n| format!("?{n}")).collect();
    format!(
        "INSERT INTO {} ({}) VALUES ({})",
        T::TABLE,
        columns::<T>(""),
        places.join(", ")
    )
}

#[cfg(test)]
mod tests;
