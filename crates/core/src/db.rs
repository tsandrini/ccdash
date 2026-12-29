//! What every SQLite database of ccdash is kept with, the hub's and a
//! machine's two:
//!
//! - [`migrations`]: numbered files of SQL, each run once, in order; the
//!   only place a table is made or changed;
//! - [`record`]: a table's row as a struct ([`record!`](crate::record)),
//!   read, inserted and saved from the one declaration;
//! - [`Id`], [`Json`] and [`text_enum!`](crate::text_enum): what a column
//!   holds, as a type;
//! - [`copy`]: a whole and checked copy of a database in use;
//! - `guard` (tests alone): the schema written out, the records held
//!   against it, and the source's SQL tried on it.
//!
//! There is no query builder and none is to grow here: SQL is written as
//! SQL. How a table is changed: `docs/database.md`.

pub mod copy;
#[cfg(any(test, feature = "testing"))]
pub mod guard;
pub mod migrations;
pub mod record;
mod values;

pub use copy::copy;
pub use migrations::{Migration, bring_up};
pub use record::{Column, Record};
#[doc(hidden)]
pub use values::of as values_of;
pub use values::{Field, Id, Json, Metadata, NotInEnum};

/// Tells the tests what this connection runs, where they ask for it
/// (`CCDASH_SQL_LOG`): every place that opens a database says so here.
/// Nothing in a build without the tests' helpers.
pub fn opened(conn: &rusqlite::Connection) {
    #[cfg(any(test, feature = "testing"))]
    guard::ran::watch(conn);
    #[cfg(not(any(test, feature = "testing")))]
    let _ = conn;
}
